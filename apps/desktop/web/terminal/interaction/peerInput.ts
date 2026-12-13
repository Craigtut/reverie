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
}: Options) {
  const listeners = new AbortController();
  const { signal } = listeners;
  const wheel = new WheelReportAccumulator();
  let composing = false;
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
  viewport.addEventListener(
    'wheel',
    event => {
      event.preventDefault();
      if (!active()) return;
      const surface = controller.getSurface();
      const deltaPixels = terminalWheelDeltaPixels(event, surface);
      const modes = controller.getLastFrameModes();
      if (modes?.mouseTracking && !event.shiftKey) {
        const cell = terminalMouseCellFromClientPoint(
          event.clientX,
          event.clientY,
          canvas,
          surface,
        );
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
              modifiers: { alt: event.altKey, ctrl: event.ctrlKey },
            }).repeat(Math.abs(count)),
            'mouse',
          );
      } else {
        wheel.reset();
        if (!modes?.alternateScreen) controller.scrollBufferedPixels(deltaPixels);
      }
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
      send(text);
    },
    { signal },
  );
  input.addEventListener(
    'input',
    () => {
      if (composing) return;
      const text = input.value;
      input.value = '';
      send(text);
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
  return () => {
    listeners.abort();
    pointer.detach();
  };
}
