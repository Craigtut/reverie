import type { TerminalFrame, TerminalModes } from '../../terminalTypes';
import type { TerminalSurface } from '../../terminalScrollback';
import { sameDocument, type DocumentGestures } from './documentGestures';
import type { DocumentHit } from './documentTarget';
import { applyCrtWarp, pointToCell } from './geometry';
import {
  encodeSgrMouseEvent,
  terminalMouseButtonFromDom,
  terminalMouseCellFromClientPoint,
  type TerminalMouseButton,
  type TerminalMouseCell,
} from './mouseEncoding';
import { lineRangeAt, normalizeRange, wordRangeAt } from './selectionModel';
import type { BufferCell, BufferLinkSpan, SelectionMode, SelectionRange } from './types';

// The imperative input island for the terminal. It normalizes pointer events,
// hit-tests them to buffer cells, and drives the selection model on the host
// (the terminal controller). It keeps NO paint state of its own: it reads the
// painted window origin + composite frame from the port and writes selection
// ranges back. The renderer overlay and repaints are the port's job.
//
// Right-click menu wiring (Phase 2) hangs off `onContextMenu`, which receives
// the resolved cell + the live selection so the caller can build a menu without
// re-implementing hit-testing.

// The slice of the terminal controller this island needs. Declared structurally
// so it can be faked in tests/harness without a real canvas.
export interface TerminalInteractionPort {
  getCanvas(): HTMLCanvasElement | null;
  getViewport(): HTMLDivElement | null;
  getSurface(): TerminalSurface;
  getStartRow(): number;
  getRowCount(): number;
  // Active CRT barrel curvature, or 0 when the effect is off. Used to unwarp the
  // pointer so hit-testing matches what the warped canvas displays.
  getCrtCurvature(): number;
  getComposite(): TerminalFrame | null;
  getLastFrameModes(): TerminalModes | undefined;
  getSelection(): SelectionRange | null;
  setSelection(range: SelectionRange | null): void;
  clearSelection(): void;
  selectAll(): void;
  setHoverLink(link: BufferLinkSpan | null): void;
  linkAt(cell: BufferCell): BufferLinkSpan | null;
  focusCanvas(): void;
}

export interface ContextMenuContext {
  event: MouseEvent;
  cell: BufferCell | null;
  selection: SelectionRange | null;
}

export interface TerminalInteractionOptions {
  port: TerminalInteractionPort;
  documents?: DocumentGestures;
  onContextMenu?: (context: ContextMenuContext) => void;
  // Activate a link (plain click on a URL). The host opens it externally.
  onActivateLink?: (href: string) => void;
  // Forward terminal mouse tracking sequences to the PTY when an app requests them.
  sendMouseInput?: (input: string) => void;
}

// Two clicks within this window on (about) the same cell escalate the selection
// mode: 1 = char, 2 = word, 3 = line.
const MULTI_CLICK_MS = 450;
// While dragging, scroll the viewport when the pointer is within this many
// pixels of the top/bottom edge so a selection can run past the visible window.
const EDGE_AUTOSCROLL_MARGIN_PX = 24;

function sameCell(a: BufferCell | null, b: BufferCell | null): boolean {
  return Boolean(a && b && a.row === b.row && a.col === b.col);
}

// The widest extent of two ranges (used to grow word/line selections during a
// drag while keeping the original anchor word/line included).
function unionRange(a: SelectionRange, b: SelectionRange): SelectionRange {
  const start =
    a.start.row < b.start.row || (a.start.row === b.start.row && a.start.col <= b.start.col)
      ? a.start
      : b.start;
  const end =
    a.end.row > b.end.row || (a.end.row === b.end.row && a.end.col >= b.end.col) ? a.end : b.end;
  return { start: { ...start }, end: { ...end } };
}

export function createTerminalInteraction(options: TerminalInteractionOptions) {
  const { port, documents, onContextMenu, onActivateLink, sendMouseInput } = options;

  let attachedCanvas: HTMLCanvasElement | null = null;
  let dragging = false;
  let moved = false;
  let mode: SelectionMode = 'char';
  let anchorCell: BufferCell | null = null;
  let anchorRange: SelectionRange | null = null; // for word/line modes
  let downLink: BufferLinkSpan | null = null; // link under the press, for click-to-open
  let downDocument: DocumentHit | null = null;
  let lastPointer: PointerEvent | null = null;
  let activePointerId: number | null = null;
  let lastDownTime = 0;
  let lastDownCell: BufferCell | null = null;
  let clickCount = 0;
  let pendingEvent: PointerEvent | null = null;
  let dragRaf = 0;
  let trackingButton: TerminalMouseButton | null = null;
  let trackingPointerId: number | null = null;
  let lastTrackingCell: TerminalMouseCell | null = null;

  function cellAtEvent(event: { clientX: number; clientY: number }): BufferCell | null {
    const canvas = port.getCanvas();
    if (!canvas) return null;
    const rect = canvas.getBoundingClientRect();
    const rowCount = port.getRowCount();
    const { x, y } = applyCrtWarp(
      event.clientX - rect.left,
      event.clientY - rect.top,
      rect.width,
      rect.height,
      port.getCrtCurvature(),
    );
    return pointToCell(x, y, port.getSurface(), port.getStartRow(), rowCount);
  }

  // Local selection is suppressed while an app has mouse tracking on (vim, htop)
  // unless Shift is held, mirroring the wheel-scroll gate and iTerm/Ghostty.
  function localSelectionAllowed(event: { shiftKey: boolean }): boolean {
    return !port.getLastFrameModes()?.mouseTracking || event.shiftKey;
  }

  function mouseTrackingEnabled(event: { shiftKey: boolean }): boolean {
    return Boolean(sendMouseInput && port.getLastFrameModes()?.mouseTracking && !event.shiftKey);
  }

  function mouseCellAtEvent(event: { clientX: number; clientY: number }): TerminalMouseCell | null {
    const canvas = port.getCanvas();
    if (!canvas) return null;
    return terminalMouseCellFromClientPoint(
      event.clientX,
      event.clientY,
      canvas,
      port.getSurface(),
      port.getCrtCurvature(),
    );
  }

  function capturePointer(pointerId: number) {
    try {
      port.getCanvas()?.setPointerCapture(pointerId);
    } catch {
      // setPointerCapture can throw if the pointer is already gone; ignore.
    }
  }

  function releasePointer(pointerId: number) {
    try {
      port.getCanvas()?.releasePointerCapture(pointerId);
    } catch {
      // already released
    }
  }

  function trackingModifiers(event: { shiftKey: boolean; altKey: boolean; ctrlKey: boolean }) {
    return { shift: event.shiftKey, alt: event.altKey, ctrl: event.ctrlKey };
  }

  function beginMouseTracking(event: PointerEvent): boolean {
    if (!mouseTrackingEnabled(event)) return false;
    const button = terminalMouseButtonFromDom(event.button);
    if (button === null) return false;
    const cell = mouseCellAtEvent(event);
    if (!cell || !sendMouseInput) return false;
    port.focusCanvas();
    sendMouseInput(
      encodeSgrMouseEvent({
        cell,
        button,
        action: 'press',
        modifiers: trackingModifiers(event),
      }),
    );
    trackingButton = button;
    trackingPointerId = event.pointerId;
    lastTrackingCell = cell;
    capturePointer(event.pointerId);
    event.preventDefault();
    return true;
  }

  function moveMouseTracking(event: PointerEvent): boolean {
    if (trackingButton === null) return false;
    if (trackingPointerId !== null && event.pointerId !== trackingPointerId) return false;
    const cell = mouseCellAtEvent(event);
    if (cell && sendMouseInput) {
      lastTrackingCell = cell;
      sendMouseInput(
        encodeSgrMouseEvent({
          cell,
          button: trackingButton,
          action: 'motion',
          modifiers: trackingModifiers(event),
        }),
      );
    }
    event.preventDefault();
    return true;
  }

  function endMouseTracking(event: PointerEvent): boolean {
    if (trackingButton === null) return false;
    if (trackingPointerId !== null && event.pointerId !== trackingPointerId) return false;
    const cell = mouseCellAtEvent(event) ?? lastTrackingCell;
    if (cell && sendMouseInput) {
      sendMouseInput(
        encodeSgrMouseEvent({
          cell,
          button: trackingButton,
          action: 'release',
          modifiers: trackingModifiers(event),
        }),
      );
    }
    if (trackingPointerId !== null) releasePointer(trackingPointerId);
    trackingButton = null;
    trackingPointerId = null;
    lastTrackingCell = null;
    event.preventDefault();
    return true;
  }

  function extendTo(event: { clientX: number; clientY: number }) {
    const cell = cellAtEvent(event);
    if (!cell || !anchorCell) return;
    if (!sameCell(cell, anchorCell)) moved = true;

    const composite = port.getComposite();
    const cols = port.getSurface().cols;

    if (mode === 'char') {
      if (!moved) return; // a click that never moved leaves the selection cleared
      port.setSelection(normalizeRange(anchorCell, cell));
      return;
    }
    if (!composite || !anchorRange) return;
    const headRange =
      mode === 'word' ? wordRangeAt(composite, cell, cols) : lineRangeAt(composite, cell);
    port.setSelection(unionRange(anchorRange, headRange));
  }

  function autoScroll(event: { clientY: number }) {
    const viewport = port.getViewport();
    if (!viewport) return;
    const rect = viewport.getBoundingClientRect();
    const step = port.getSurface().cellHeight;
    if (event.clientY < rect.top + EDGE_AUTOSCROLL_MARGIN_PX) {
      viewport.scrollTop = Math.max(0, viewport.scrollTop - step);
    } else if (event.clientY > rect.bottom - EDGE_AUTOSCROLL_MARGIN_PX) {
      viewport.scrollTop = Math.min(viewport.scrollHeight, viewport.scrollTop + step);
    }
  }

  // One coalesced drag tick per frame: autoscroll at the edges, then re-extend
  // the selection to the latest pointer position (re-hit-tested against the
  // possibly-scrolled window).
  function dragTick() {
    dragRaf = 0;
    if (!dragging) return;
    if (pendingEvent) {
      autoScroll(pendingEvent);
      extendTo(pendingEvent);
    }
    dragRaf = requestAnimationFrame(dragTick);
  }

  function startDragLoop() {
    if (!dragRaf) dragRaf = requestAnimationFrame(dragTick);
  }

  function stopDragLoop() {
    if (dragRaf) cancelAnimationFrame(dragRaf);
    dragRaf = 0;
  }

  function onPointerDown(event: PointerEvent) {
    // A finger scrolls, and a tap focuses the input (the viewport's mousedown).
    // Neither starts a selection nor reports a press to the app.
    if (event.pointerType === 'touch') return;
    // A visible link is a viewer action, even when the CLI reports mouse events.
    const cell = event.button === 0 ? cellAtEvent(event) : null;
    const web = cell && onActivateLink ? port.linkAt(cell) : null;
    // Keep normal mouse reports for TUI-owned labels. A bare URL keeps
    // Reverie's existing one-click behavior.
    const link = web?.explicit && web.text !== web.href && mouseTrackingEnabled(event) ? null : web;
    downDocument = cell && !web && event.shiftKey ? (documents?.hit(cell) ?? null) : null;
    if (!link && beginMouseTracking(event)) return;
    if (event.button !== 0) return; // primary button only; right-click -> contextmenu
    port.focusCanvas();
    if (!cell || (!link && !localSelectionAllowed(event))) return;

    // Use a monotonic clock, not event.timeStamp: synthetic/replayed pointer
    // events (and some WebView event sources) carry a timeStamp whose origin is
    // not performance.now()'s, so the delta could be garbage and double/triple
    // click (word/line select) would silently never escalate.
    const now = performance.now();
    if (now - lastDownTime < MULTI_CLICK_MS && sameCell(lastDownCell, cell)) {
      clickCount += 1;
    } else {
      clickCount = 1;
    }
    lastDownTime = now;
    lastDownCell = cell;

    mode = clickCount >= 3 ? 'line' : clickCount === 2 ? 'word' : 'char';
    anchorCell = cell;
    dragging = true;
    moved = false;
    activePointerId = event.pointerId;
    capturePointer(event.pointerId);

    const composite = port.getComposite();
    const cols = port.getSurface().cols;
    if (mode === 'word' && composite) {
      anchorRange = wordRangeAt(composite, cell, cols);
      moved = true; // a word/line selection exists immediately, even without a drag
      downLink = null;
      port.setSelection(anchorRange);
    } else if (mode === 'line' && composite) {
      anchorRange = lineRangeAt(composite, cell);
      moved = true;
      downLink = null;
      port.setSelection(anchorRange);
    } else {
      anchorRange = null;
      // Remember a link under the press: a click that never drags opens it.
      downLink = link;
      // Fresh char drag: clear any prior selection without yanking the viewport.
      port.setSelection(null);
    }
    startDragLoop();
  }

  // Hover handling for links: outside a drag, track the link under the pointer
  // and swap the cursor to a pointer over it.
  function updateHover(event: PointerEvent, shift = event.shiftKey) {
    const cell = cellAtEvent(event);
    const link = cell ? port.linkAt(cell) : null;
    const doc = shift && cell && !link ? (documents?.hit(cell) ?? null) : null;
    documents?.hover(doc);
    port.setHoverLink(link ?? doc);
    const canvas = port.getCanvas();
    if (canvas) {
      canvas.style.cursor = link || doc ? 'pointer' : '';
      canvas.title = link?.explicit ? link.href : '';
    }
  }

  function shiftChanged(event: KeyboardEvent) {
    if (lastPointer && event.key === 'Shift' && !dragging && trackingButton === null)
      updateHover(lastPointer, event.shiftKey);
  }

  function clearHover() {
    lastPointer = null;
    documents?.hover(null);
    port.setHoverLink(null);
    const canvas = port.getCanvas();
    if (canvas) {
      canvas.style.cursor = '';
      canvas.title = '';
    }
  }

  function onPointerMove(event: PointerEvent) {
    lastPointer = event;
    if (moveMouseTracking(event)) return;
    if (dragging) {
      if (downDocument && !sameCell(anchorCell, cellAtEvent(event))) {
        downDocument = null;
        documents?.hover(null);
      }
      pendingEvent = event;
      return;
    }
    updateHover(event);
  }

  function endDrag(event: PointerEvent) {
    if (endMouseTracking(event)) return;
    if (!dragging || event.pointerId !== activePointerId) return;
    dragging = false;
    stopDragLoop();
    // Settle the selection on the pointer's final position.
    extendTo(event);
    pendingEvent = null;
    if (activePointerId !== null) {
      releasePointer(activePointerId);
      activePointerId = null;
    }
    // A plain click that never moved either opens a link under it or deselects.
    if (mode === 'char' && !moved && event.type !== 'pointercancel') {
      const cell = cellAtEvent(event);
      if (downLink && cell && port.linkAt(cell)?.href === downLink.href)
        onActivateLink?.(downLink.href);
      else if (
        downDocument &&
        cell &&
        documents &&
        sameDocument(downDocument, documents.hit(cell))
      ) {
        void documents.activate(downDocument, event);
      } else port.setSelection(null);
    }
    downLink = null;
    downDocument = null;
    if (!event.shiftKey || moved || event.type === 'pointercancel') clearHover();
  }

  function onContextMenuEvent(event: MouseEvent) {
    if (mouseTrackingEnabled(event)) {
      event.preventDefault();
      return;
    }
    if (!onContextMenu) return;
    const cell = cellAtEvent(event);
    onContextMenu({ event, cell, selection: port.getSelection() });
  }

  function attach() {
    const canvas = port.getCanvas();
    if (!canvas || canvas === attachedCanvas) return;
    detach();
    attachedCanvas = canvas;
    canvas.ownerDocument?.addEventListener('keydown', shiftChanged, true);
    canvas.ownerDocument?.addEventListener('keyup', shiftChanged, true);
    canvas.ownerDocument?.defaultView?.addEventListener('blur', clearHover);
    canvas.addEventListener('wheel', clearHover);
    canvas.addEventListener('pointerdown', onPointerDown);
    canvas.addEventListener('pointermove', onPointerMove);
    canvas.addEventListener('pointerup', endDrag);
    canvas.addEventListener('pointercancel', endDrag);
    canvas.addEventListener('pointerleave', clearHover);
    canvas.addEventListener('contextmenu', onContextMenuEvent);
  }

  function detach() {
    stopDragLoop();
    trackingButton = null;
    trackingPointerId = null;
    lastTrackingCell = null;
    const canvas = attachedCanvas;
    if (!canvas) return;
    documents?.reset();
    dragging = false;
    downLink = null;
    downDocument = null;
    pendingEvent = null;
    canvas.ownerDocument?.removeEventListener('keydown', shiftChanged, true);
    canvas.ownerDocument?.removeEventListener('keyup', shiftChanged, true);
    canvas.ownerDocument?.defaultView?.removeEventListener('blur', clearHover);
    canvas.removeEventListener('wheel', clearHover);
    canvas.removeEventListener('pointerdown', onPointerDown);
    canvas.removeEventListener('pointermove', onPointerMove);
    canvas.removeEventListener('pointerup', endDrag);
    canvas.removeEventListener('pointercancel', endDrag);
    canvas.removeEventListener('pointerleave', clearHover);
    canvas.removeEventListener('contextmenu', onContextMenuEvent);
    clearHover();
    attachedCanvas = null;
  }

  return {
    attach,
    detach,
    resetDocuments() {
      documents?.reset();
      downDocument = null;
      clearHover();
    },
    // Imperative helpers the hook wires to keyboard/menu actions.
    selectAll() {
      port.selectAll();
    },
    clearSelection() {
      port.clearSelection();
    },
  };
}

export type TerminalInteraction = ReturnType<typeof createTerminalInteraction>;
