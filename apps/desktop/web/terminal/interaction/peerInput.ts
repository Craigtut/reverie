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
import { bindTouchInteraction, type TouchSelection } from './touchInteraction';
import { WheelReportAccumulator } from './wheelReports';

// Sent by the Android app (MainActivity.kt) when the soft keyboard goes away.
export const KEYBOARD_HIDDEN_EVENT = 'reverie:keyboard-hidden';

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
  onTouchSelection?: (selection: TouchSelection | null) => void;
  // A touchscreen's key bar holds Ctrl for the next key. Reported so the bar
  // can show it held, and cleared once a key uses it.
  onCtrl?: (held: boolean) => void;
}

export interface PeerInput {
  // A key the soft keyboard lacks (Escape, Tab, arrows), from the key bar.
  pressKey(key: string): void;
  holdCtrl(held: boolean): void;
  touch: ReturnType<typeof bindTouchInteraction> | undefined;
  focus(): void;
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
  onTouchSelection,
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
      touch?.clear();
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
  function open(href: string) {
    void openExternalUrl(href).catch(() => notice('Couldn’t open the link in your browser.'));
  }
  function focus() {
    if (!onTouchSelection) controller.focusCanvas();
    else if (document.activeElement !== input) canvas.focus({ preventScroll: true });
  }
  const pointer = createTerminalInteraction({
    port: controller,
    onActivateLink: open,
    focusPointer: focus,
    sendMouseInput: text => send(text, 'mouse'),
  });
  pointer.attach();
  viewport.addEventListener(
    'mousedown',
    event => {
      event.preventDefault();
      focus();
    },
    { signal },
  );
  if (!onTouchSelection) canvas.addEventListener('focus', focus, { signal });
  // Android's Back hides the keyboard without blurring the field. While the
  // field keeps focus, the WebView reopens the keyboard on any touch, even a
  // drag whose events we cancel. Return focus to the canvas, which still takes
  // hardware keys, so only the composer or the keyboard button reopens it.
  window.addEventListener(
    KEYBOARD_HIDDEN_EVENT,
    () => {
      if (document.activeElement === input) canvas.focus({ preventScroll: true });
    },
    { signal },
  );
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
  const touch = onTouchSelection
    ? bindTouchInteraction({
        controller,
        canvas,
        viewport,
        agent,
        signal,
        open,
        notice,
        ready: () => Boolean(active()),
        onSelection: onTouchSelection,
        sendMouse: text => send(text, 'mouse'),
        wheel: (dy, x, y) => wheelBy(dy, x, y, { alt: false, ctrl: false, shift: false }),
      })
    : undefined;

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
        touch?.clear();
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
  // The canvas accepts hardware keys even while the software keyboard is closed.
  viewport.addEventListener('keydown', key, { signal });
  viewport.addEventListener('keyup', key, { signal });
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
  viewport.addEventListener(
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
    touch,
    focus,
    dispose() {
      listeners.abort();
      pointer.detach();
    },
  };
}
