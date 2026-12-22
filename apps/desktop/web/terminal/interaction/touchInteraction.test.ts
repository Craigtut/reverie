import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { selectionText } from './selectionModel';
import { bindTouchInteraction } from './touchInteraction';
import type { BufferLinkSpan, SelectionRange } from './types';

function harness() {
  const events = new EventTarget();
  const rect = () => ({ left: 0, top: 0, width: 200, height: 100 });
  const canvas = Object.assign(events, {
    getBoundingClientRect: rect,
  }) as unknown as HTMLCanvasElement;
  const viewport = Object.assign(events, { scrollTop: 0 }) as unknown as HTMLDivElement;
  const lifetime = new AbortController();
  const surface = {
    cols: 20,
    rows: 5,
    cellWidth: 10,
    cellHeight: 20,
    fontSize: 14,
    baseline: 16,
    fontFamily: 'mono',
  };
  const modes = { mouseTracking: true, alternateScreen: true };
  const line = '─'.repeat(20);
  const frame = {
    modes,
    cols: 20,
    scrollback: { viewportOffset: 10 },
    rows: ['hello world', line, 'draft', line, 'footer'].map((text, i) => ({
      index: i + 10,
      cells: Array.from(text, (text, col) => ({ col, text })),
    })),
    cursor: { visible: true, row: 12, col: 5 },
  };
  let selection: SelectionRange | null = null;
  const linkAt = vi.fn((): BufferLinkSpan | null => null);
  const focusCanvas = vi.fn();
  const controller = {
    getCanvas: () => canvas,
    getSurface: () => surface,
    getStartRow: () => 10,
    getRowCount: () => 15,
    getCrtCurvature: () => 0,
    getLastFrameModes: () => modes,
    getComposite: () => frame,
    getSelection: () => selection,
    setSelection: (range: SelectionRange | null) => {
      selection = range;
    },
    clearSelection: () => {
      selection = null;
    },
    getSelectionText: () => (selection ? selectionText(frame, selection, 20) : ''),
    focusCanvas,
    linkAt,
    isLiveFollow: vi.fn(() => true),
  };
  const callbacks = {
    open: vi.fn(),
    sendMouse: vi.fn(),
    onSelection: vi.fn(),
    notice: vi.fn(),
    wheel: vi.fn(),
    ready: vi.fn(() => true),
  };
  const touch = bindTouchInteraction({
    controller,
    canvas,
    viewport,
    agent: 'Cortex Code',
    signal: lifetime.signal,
    ...callbacks,
  });
  function fire(type: string, x = 15, y = 10, count = 1) {
    const point = { clientX: x, clientY: y, identifier: 1 };
    const event = Object.assign(new Event(type, { cancelable: true }), {
      touches: type === 'touchend' ? [] : Array(count).fill(point),
      changedTouches: [point],
    });
    events.dispatchEvent(event);
    return event.defaultPrevented;
  }
  return { fire, touch, viewport, lifetime, controller, modes, ...callbacks };
}
beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal('window', Object.assign(new EventTarget(), { setTimeout }));
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe('terminal finger gestures', () => {
  it('sends a single complete click before keyboard resize, even far from the caret', () => {
    const { fire, controller, sendMouse } = harness();
    fire('touchstart', 185, 50);
    expect(sendMouse).not.toHaveBeenCalled();
    expect(fire('touchend', 185, 50)).toBe(true);
    expect(sendMouse).toHaveBeenCalledExactlyOnceWith('\x1b[<0;19;3M\x1b[<0;19;3m');
    expect(sendMouse).toHaveBeenCalledBefore(controller.focusCanvas);
  });
  it('keeps buttons keyboard-free and never sends history taps to the live app', () => {
    const { fire, controller, sendMouse } = harness();
    fire('touchstart');
    fire('touchend');
    controller.isLiveFollow.mockReturnValue(false);
    fire('touchstart', 185, 50);
    fire('touchend', 185, 50);
    expect(sendMouse).toHaveBeenCalledExactlyOnceWith('\x1b[<0;2;1M\x1b[<0;2;1m');
    expect(controller.focusCanvas).not.toHaveBeenCalled();
  });
  it('opens a stable link locally and ignores a replacement under the finger', () => {
    const { fire, controller, open, sendMouse } = harness();
    const link = { href: 'https://example.org', row: 10, startCol: 0, endCol: 10 };
    controller.linkAt.mockReturnValue(link);
    fire('touchstart');
    fire('touchend');
    fire('touchstart');
    controller.linkAt.mockReturnValue(null);
    fire('touchend');
    expect(open).toHaveBeenCalledExactlyOnceWith(link.href);
    expect(sendMouse).not.toHaveBeenCalled();
    expect(controller.focusCanvas).not.toHaveBeenCalled();
  });
  it('distinguishes native scrollback from TUI wheels without clicking on release', () => {
    const { fire, modes, sendMouse, wheel, onSelection } = harness();
    for (const tracking of [true, false]) {
      modes.mouseTracking = tracking;
      fire('touchstart', 15, 70);
      expect(fire('touchmove', 15, 15)).toBe(tracking);
      vi.advanceTimersByTime(600);
      fire('touchend', 15, 70);
    }
    expect(wheel).toHaveBeenCalledExactlyOnceWith(55, 15, 15);
    expect(sendMouse).not.toHaveBeenCalled();
    expect(onSelection).not.toHaveBeenCalled();
  });
  it('holds to select, extends, adjusts either handle and copies without mouse reports', async () => {
    const { fire, touch, controller, sendMouse, wheel, onSelection } = harness();
    const writeText = vi.fn().mockResolvedValue(undefined);
    vi.stubGlobal('navigator', { clipboard: { writeText } });
    fire('touchstart');
    vi.advanceTimersByTime(500);
    expect(controller.getSelectionText()).toBe('hello');
    expect(fire('touchmove', 75)).toBe(true);
    fire('touchend', 75);
    expect(controller.getSelectionText()).toBe('hello wo');
    touch.moveHandle('end', { clientX: 105, clientY: 10 });
    touch.moveHandle('start', { clientX: 65, clientY: 10 });
    await touch.action('copy');
    expect(writeText).toHaveBeenCalledExactlyOnceWith('world');
    expect(onSelection).toHaveBeenLastCalledWith(null);
    expect(sendMouse).not.toHaveBeenCalled();
    expect(wheel).not.toHaveBeenCalled();
  });
  it('offers link actions on hold even for TUI labels, and consumes the dismissal tap', async () => {
    const { fire, touch, controller, sendMouse, open, onSelection } = harness();
    const href = 'https://example.org';
    controller.linkAt.mockReturnValue({
      href,
      text: 'hello',
      explicit: true,
      row: 10,
      startCol: 0,
      endCol: 5,
    });
    fire('touchstart');
    vi.advanceTimersByTime(500);
    fire('touchend');
    expect(onSelection).toHaveBeenCalledWith(expect.objectContaining({ href }));
    fire('touchstart');
    fire('touchend');
    expect(open).not.toHaveBeenCalled();
    expect(sendMouse).not.toHaveBeenCalled();
    fire('touchstart');
    vi.advanceTimersByTime(500);
    fire('touchend');
    await touch.action('open');
    expect(open).toHaveBeenCalledExactlyOnceWith(href);
  });
  it.each([
    'multitouch',
    'cancel',
    'blur',
    'detach',
    'resize',
    'scroll',
    'screen',
  ])('abandons a pending hold on %s', reason => {
    const { fire, touch, lifetime, viewport, modes, onSelection, sendMouse } = harness();
    fire('touchstart');
    if (reason === 'multitouch') fire('touchstart', 15, 10, 2);
    if (reason === 'cancel') fire('touchcancel');
    if (reason === 'blur') window.dispatchEvent(new Event('blur'));
    if (reason === 'detach') lifetime.abort();
    if (reason === 'resize') touch.clear();
    if (reason === 'scroll') viewport.scrollTop = 30;
    if (reason === 'screen') modes.alternateScreen = false;
    vi.advanceTimersByTime(500);
    fire('touchend');
    expect(sendMouse).not.toHaveBeenCalled();
    expect(onSelection).not.toHaveBeenCalled();
  });
});
