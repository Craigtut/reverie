import type { TerminalController } from '../terminalController';
import { viewerOwnsLink } from './linkProvider';
import { hitsAgentComposer } from './agentComposer';
import { bufferCellAt, cellRectInWindow } from './geometry';
import { encodeSgrMouseEvent } from './mouseEncoding';
import { normalizeRange, wordRangeAt } from './selectionModel';
import type { BufferCell, SelectionRange } from './types';

type Point = { clientX: number; clientY: number };
export type SelectionAction = 'copy' | 'copyLink' | 'open' | 'dismiss';
export type SelectionEnd = 'start' | 'end';
export type TouchSelection = {
  start: { x: number; y: number } | null;
  end: { x: number; y: number } | null;
  href?: string;
};

interface Options {
  controller: Pick<
    TerminalController,
    | 'getCanvas'
    | 'getSurface'
    | 'getStartRow'
    | 'getCrtCurvature'
    | 'getRowCount'
    | 'getSelection'
    | 'setSelection'
    | 'clearSelection'
    | 'getSelectionText'
    | 'getComposite'
    | 'getLastFrameModes'
    | 'linkAt'
    | 'isLiveFollow'
    | 'focusCanvas'
  >;
  viewport: HTMLDivElement;
  canvas: HTMLCanvasElement;
  signal: AbortSignal;
  agent: string;
  ready: () => boolean;
  onSelection: (selection: TouchSelection | null) => void;
  notice: (message: string) => void;
  open: (href: string) => void;
  sendMouse: (text: string) => void;
  wheel: (dy: number, x: number, y: number) => void;
}

const HOLD_MS = 450;
const PAN_PX = 9;

// A finger is a potential tap until it moves or the hold timer wins. Never
// send a speculative mouse-down: it could activate a TUI action while reading.
export function bindTouchInteraction({
  controller,
  viewport,
  canvas,
  signal,
  agent,
  ready,
  onSelection,
  open,
  notice,
  sendMouse,
  wheel,
}: Options) {
  let gesture: {
    start: Point & { identifier: number };
    cell: BufferCell;
    href?: string;
    tracking: boolean;
    alternate: boolean;
    scrollTop: number;
    lastY: number;
    pan: boolean;
    anchor?: SelectionRange;
  } | null = null;
  let timer = 0;
  let selecting = false;
  let href: string | undefined;

  function cancel() {
    clearTimeout(timer);
    gesture = null;
  }

  function clear() {
    cancel();
    if (!selecting) return;
    selecting = false;
    href = undefined;
    controller.clearSelection();
    onSelection(null);
  }

  function position() {
    if (!selecting) return;
    const selection = controller.getSelection();
    if (!selection) return clear();
    const rect = canvas.getBoundingClientRect();
    const view = viewport.getBoundingClientRect();
    const endpoint = (cell: BufferCell, end: boolean) => {
      const surface = controller.getSurface();
      const box = cellRectInWindow(
        cell,
        controller.getStartRow(),
        Math.ceil(rect.height / surface.cellHeight),
        surface,
      );
      if (!box) return null;
      return {
        x: rect.left - view.left + box.x + (end ? box.width : 0),
        y: rect.top - view.top + box.y + (end ? box.height : 0),
      };
    };
    onSelection({
      start: endpoint(selection.start, false),
      end: endpoint(selection.end, true),
      href,
    });
  }

  function setRange(range: SelectionRange, link?: string) {
    selecting = true;
    href = link;
    controller.setSelection(range);
    position();
  }

  function moveHandle(side: SelectionEnd, point: Point) {
    const range = controller.getSelection();
    const cell = bufferCellAt(controller, point);
    if (!selecting || !range || !cell) return;
    const fixed = side === 'start' ? range.end : range.start;
    const before = cell.row < fixed.row || (cell.row === fixed.row && cell.col < fixed.col);
    const after = cell.row > fixed.row || (cell.row === fixed.row && cell.col > fixed.col);
    if ((side === 'start' && after) || (side === 'end' && before)) return;
    setRange(normalizeRange(fixed, cell));
  }

  function valid(g: NonNullable<typeof gesture>) {
    const modes = controller.getLastFrameModes();
    return (
      ready() &&
      g.tracking === Boolean(modes?.mouseTracking) &&
      g.alternate === Boolean(modes?.alternateScreen) &&
      Math.abs(viewport.scrollTop - g.scrollTop) < 1 &&
      controller.linkAt(g.cell)?.href === g.href
    );
  }

  function hold() {
    const g = gesture;
    if (!g || g.pan || !valid(g)) return cancel();
    const frame = controller.getComposite();
    if (!frame) return cancel();
    g.anchor = wordRangeAt(frame, g.cell, controller.getSurface().cols);
    setRange(g.anchor, g.href);
  }

  function start(event: TouchEvent) {
    cancel();
    if (event.touches.length !== 1 || event.target !== canvas || !ready()) return;
    const touch = event.touches[0];
    const cell = bufferCellAt(controller, touch);
    if (!cell) return;
    const modes = controller.getLastFrameModes();
    gesture = {
      start: { clientX: touch.clientX, clientY: touch.clientY, identifier: touch.identifier },
      cell,
      href: controller.linkAt(cell)?.href,
      tracking: Boolean(modes?.mouseTracking),
      alternate: Boolean(modes?.alternateScreen),
      scrollTop: viewport.scrollTop,
      lastY: touch.clientY,
      pan: false,
    };
    timer = window.setTimeout(hold, HOLD_MS);
  }

  function move(event: TouchEvent) {
    const g = gesture;
    if (!g || event.touches.length !== 1) return cancel();
    const t = event.touches[0];
    if (g.anchor || g.tracking) event.preventDefault();
    if (!ready() || g.tracking !== Boolean(controller.getLastFrameModes()?.mouseTracking))
      return cancel();
    if (!g.pan && Math.hypot(t.clientX - g.start.clientX, t.clientY - g.start.clientY) < PAN_PX)
      return;
    g.pan = true;
    clearTimeout(timer);
    if (g.anchor) {
      const head = bufferCellAt(controller, t);
      if (!head) return;
      const { start, end } = g.anchor;
      const before = head.row < start.row || (head.row === start.row && head.col < start.col);
      setRange(before ? { start: head, end } : normalizeRange(start, head));
    } else if (g.tracking) {
      wheel(g.lastY - t.clientY, t.clientX, t.clientY);
      g.lastY = t.clientY;
    }
    // Leave primary scrollback to native momentum scrolling.
  }

  function finish(event: TouchEvent) {
    // Suppress the compatibility mousedown, including after a cancelled hold.
    if (event.target === canvas) event.preventDefault();
    const g = gesture;
    cancel();
    if (!g || g.pan || g.anchor || !valid(g) || event.touches.length) return;
    const t = event.changedTouches[0];
    if (
      !t ||
      t.identifier !== g.start.identifier ||
      Math.hypot(t.clientX - g.start.clientX, t.clientY - g.start.clientY) >= PAN_PX
    )
      return;
    if (selecting) return clear();
    const link = controller.linkAt(g.cell);
    // A TUI can own an OSC 8 label. As on desktop, visible URLs belong to
    // the viewer. A hold always exposes the destination locally.
    if (link && viewerOwnsLink(link, g.tracking)) {
      if (controller.linkAt(bufferCellAt(controller, t) ?? g.cell)?.href === link.href)
        open(link.href);
      return;
    }
    if (!controller.isLiveFollow()) return;
    const frame = controller.getComposite();
    if (!frame) return;
    if (g.tracking) {
      const cell = { row: g.cell.row - (frame.scrollback?.viewportOffset ?? 0), col: g.cell.col };
      if (cell.row < 0 || cell.row >= controller.getSurface().rows) return;
      sendMouse(
        encodeSgrMouseEvent({ cell, button: 0, action: 'press' }) +
          encodeSgrMouseEvent({ cell, button: 0, action: 'release' }),
      );
    }
    // Send both mouse reports on the grid that was touched, before the
    // software keyboard can resize it. Focus inside this same user gesture.
    if (hitsAgentComposer(agent, frame, g.cell)) controller.focusCanvas();
  }

  viewport.addEventListener('touchstart', start, { signal, passive: true });
  viewport.addEventListener('touchmove', move, { signal, passive: false });
  viewport.addEventListener('touchend', finish, { signal, passive: false });
  viewport.addEventListener('touchcancel', cancel, { signal });
  viewport.addEventListener('scroll', position, { signal });
  canvas.addEventListener('contextmenu', e => e.preventDefault(), { signal });
  canvas.addEventListener(
    'pointerdown',
    e => {
      if (e.pointerType !== 'touch') clear();
    },
    { signal, capture: true },
  );
  window.addEventListener('blur', cancel, { signal });
  signal.addEventListener('abort', cancel, { once: true });
  async function action(kind: SelectionAction) {
    if (!selecting) return;
    if (kind === 'copy' || kind === 'copyLink') {
      const range = controller.getSelection();
      const text = kind === 'copyLink' ? href : controller.getSelectionText();
      if (!text) {
        notice('Select some text to copy.');
        return;
      }
      try {
        await navigator.clipboard.writeText(text);
      } catch {
        notice('Could not copy the selection.');
        return;
      }
      if (signal.aborted || range !== controller.getSelection()) return;
      notice('');
    } else if (kind === 'open' && href) open(href);
    clear();
  }
  return { clear, moveHandle, action };
}
