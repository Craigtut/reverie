import {
  terminalInputForKey,
  terminalInputForKeyUp,
  terminalWheelDeltaPixels,
  wheelRowsPerReport,
} from '../../domain';
import { openExternalUrl } from '../../services/openApi';
import type { openPeerTerminal } from '../../services/peerTerminal';
import { SCROLL_FOLLOW_EPSILON_PX } from '../../terminalScrollback';
import type { TerminalController } from '../terminalController';
import { createTerminalInteraction } from './interactionController';
import { encodeSgrWheelEvent, terminalMouseCellFromClientPoint } from './mouseEncoding';
import { WheelReportAccumulator } from './wheelReports';

interface Options {
  controller: TerminalController;
  canvas: HTMLCanvasElement;
  viewport: HTMLDivElement;
  input: HTMLTextAreaElement;
  agent: string;
  windows: boolean;
  active: () => ReturnType<typeof openPeerTerminal> | undefined;
  fail: (message: string) => void;
  notice: (message: string) => void;
  // A touchscreen's key bar holds Ctrl for the next key. Reported so the bar
  // can show it held, and cleared once a key uses it.
  onCtrl?: (held: boolean) => void;
}

export interface PeerInput {
  // A key the soft keyboard lacks (Escape, Tab, arrows), from the key bar.
  pressKey(key: string): void;
  holdCtrl(held: boolean): void;
  dispose(): void;
}

// Peer gestures have no local session fallback, path resolver or image paste.
export function bindPeerInput({
  controller,
  canvas,
  viewport,
  input,
  agent,
  windows,
  active,
  fail,
  notice,
  onCtrl,
}: Options): PeerInput {
  const listeners = new AbortController();
  const { signal } = listeners;
  const wheel = new WheelReportAccumulator();
  let composing = false;
  let ctrl = false;
  function holdCtrl(held: boolean) {
    if (ctrl === held) return;
    ctrl = held;
    onCtrl?.(held);
  }
  // A synthetic key through the same encoder as a real one, so cursor-key
  // application mode and the kitty protocol still apply. A held Ctrl joins it.
  function pressKey(name: string) {
    const text = terminalInputForKey(
      { key: name, metaKey: false, ctrlKey: ctrl, altKey: false },
      controller.getLastFrameModes(),
    );
    holdCtrl(false);
    if (text) send(text);
  }
  // Typed text with Ctrl held: the first character becomes its control code.
  function sendTyped(text: string) {
    if (ctrl && text) {
      pressKey(text[0]);
      text = text.slice(1);
    }
    send(text);
  }
  function send(text: string, kind: 'input' | 'paste' | 'mouse' = 'input') {
    const peer = active();
    if (!text) return;
    if (!peer) {
      if (kind !== 'mouse') notice('Input wasn’t sent while the screen was updating.');
      return;
    }
    if (kind !== 'mouse') {
      notice('');
      controller.clearSelection();
      if (!controller.isLiveFollow()) {
        controller.setLiveFollow(true);
        controller.scrollToTail();
      }
    }
    void (kind === 'paste' ? peer.paste(text) : peer.input(text)).catch(() =>
      fail('Input delivery is uncertain. Check the terminal before sending it again.'),
    );
  }
  const pointer = createTerminalInteraction({
    port: controller,
    onActivateLink: href => {
      void openExternalUrl(href).catch(() => notice('Couldn’t open the link in your browser.'));
    },
    sendMouseInput: text => send(text, 'mouse'),
  });
  pointer.attach();
  viewport.addEventListener(
    'mousedown',
    event => {
      event.preventDefault();
      controller.focusCanvas();
    },
    { signal },
  );
  canvas.addEventListener('focus', () => controller.focusCanvas(), { signal });
  viewport.addEventListener('drop', event => event.preventDefault(), { signal });
  viewport.addEventListener(
    'scroll',
    () => {
      controller.schedulePaintWindow();
      if (controller.isAutoScrolling()) return;
      if (controller.getLastFrameModes()?.alternateScreen) {
        const tail = Math.max(0, viewport.scrollHeight - viewport.clientHeight);
        if (Math.abs(viewport.scrollTop - tail) > SCROLL_FOLLOW_EPSILON_PX)
          viewport.scrollTop = tail;
        return;
      }
      controller.setLiveFollow(
        viewport.scrollTop + viewport.clientHeight >=
          viewport.scrollHeight - SCROLL_FOLLOW_EPSILON_PX,
      );
    },
    { signal },
  );
  // One wheel path for the mouse wheel and a finger drag: a mouse-reporting app
  // gets SGR wheel reports, a normal screen scrolls its scrollback.
  function wheelBy(
    deltaPixels: number,
    clientX: number,
    clientY: number,
    modifiers: { alt: boolean; ctrl: boolean; shift: boolean },
  ) {
    if (!active()) return;
    const surface = controller.getSurface();
    const modes = controller.getLastFrameModes();
    if (modes?.mouseTracking && !modifiers.shift) {
      const cell = terminalMouseCellFromClientPoint(clientX, clientY, canvas, surface);
      if (!cell) return;
      const count = wheel.take({
        deltaPixels,
        pixelsPerReport: surface.cellHeight * wheelRowsPerReport(agent),
        maxReports: surface.rows,
        now: performance.now(),
      });
      if (count)
        send(
          encodeSgrWheelEvent({
            cell,
            direction: count < 0 ? 'up' : 'down',
            modifiers: { alt: modifiers.alt, ctrl: modifiers.ctrl },
          }).repeat(Math.abs(count)),
          'mouse',
        );
    } else {
      wheel.reset();
      if (!modes?.alternateScreen) controller.scrollBufferedPixels(deltaPixels);
    }
  }
  viewport.addEventListener(
    'wheel',
    event => {
      event.preventDefault();
      wheelBy(
        terminalWheelDeltaPixels(event, controller.getSurface()),
        event.clientX,
        event.clientY,
        {
          alt: event.altKey,
          ctrl: event.ctrlKey,
          shift: event.shiftKey,
        },
      );
    },
    { signal, passive: false },
  );
  // A finger on a normal screen scrolls the viewport natively. A fullscreen app
  // that reports the mouse can't scroll that way, so the drag becomes wheel
  // reports, finger up meaning scroll down, as on any touchscreen.
  let touchY: number | null = null;
  viewport.addEventListener(
    'touchstart',
    event => {
      touchY = event.touches.length === 1 ? event.touches[0].clientY : null;
    },
    { signal, passive: true },
  );
  viewport.addEventListener(
    'touchmove',
    event => {
      if (touchY == null || event.touches.length !== 1) return;
      if (!controller.getLastFrameModes()?.mouseTracking) return;
      event.preventDefault();
      const touch = event.touches[0];
      const delta = touchY - touch.clientY;
      touchY = touch.clientY;
      wheelBy(delta, touch.clientX, touch.clientY, { alt: false, ctrl: false, shift: false });
    },
    { signal, passive: false },
  );

  function key(event: KeyboardEvent) {
    if (composing || event.isComposing) return;
    const name = event.key.toLowerCase();
    if (event.defaultPrevented) return;
    if (!event.altKey && !event.shiftKey && (event.ctrlKey || event.metaKey) && name === 'k')
      return;
    if (windows && event.ctrlKey && !event.metaKey && !event.altKey && name === 'v') return;
    const down = event.type === 'keydown';
    if (controller.hasSelection()) {
      if (event.key === 'Escape') {
        event.preventDefault();
        controller.clearSelection();
        return;
      }
      if (name === 'c' && (event.metaKey || (event.ctrlKey && event.shiftKey))) {
        event.preventDefault();
        if (down)
          void navigator.clipboard
            .writeText(controller.getSelectionText())
            .catch(() => notice('Could not copy the selection.'));
        return;
      }
    }
    if (down && ctrl && event.key.length === 1 && !event.ctrlKey && !event.metaKey) {
      event.preventDefault();
      pressKey(event.key);
      return;
    }
    const encode = down ? terminalInputForKey : terminalInputForKeyUp;
    const text = encode(event, controller.getLastFrameModes());
    if (text) {
      event.preventDefault();
      send(text);
    }
  }
  input.addEventListener('keydown', key, { signal });
  input.addEventListener('keyup', key, { signal });
  input.addEventListener(
    'compositionstart',
    () => {
      composing = true;
    },
    { signal },
  );
  input.addEventListener(
    'compositionend',
    event => {
      composing = false;
      const text = event.data || input.value;
      input.value = '';
      sendTyped(text);
    },
    { signal },
  );
  input.addEventListener(
    'input',
    () => {
      if (composing) return;
      const text = input.value;
      input.value = '';
      sendTyped(text);
    },
    { signal },
  );
  // Soft keyboards (Android's in particular) often send no usable keydown for
  // Backspace or Enter, only an input event. With the field kept empty there
  // is nothing for them to edit, so translate the intent into the key.
  input.addEventListener(
    'beforeinput',
    event => {
      if (composing || event.isComposing) return;
      const key =
        event.inputType === 'deleteContentBackward'
          ? 'Backspace'
          : event.inputType === 'insertLineBreak' || event.inputType === 'insertParagraph'
            ? 'Enter'
            : null;
      if (!key) return;
      event.preventDefault();
      pressKey(key);
    },
    { signal },
  );
  input.addEventListener(
    'paste',
    event => {
      event.preventDefault();
      const data = event.clipboardData;
      if (
        !data ||
        data.files.length ||
        (data.types.includes('text/uri-list') && !data.types.includes('text/plain'))
      )
        return;
      const text = data.getData('text/plain');
      if (new TextEncoder().encode(text).length > 128 * 1024) {
        notice('Paste up to 128 KiB of text at a time.');
        return;
      }
      send(text, 'paste');
    },
    { signal },
  );
  return {
    pressKey,
    holdCtrl,
    dispose() {
      listeners.abort();
      pointer.detach();
    },
  };
}
