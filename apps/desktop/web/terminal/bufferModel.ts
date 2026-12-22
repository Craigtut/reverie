import { cloneTerminalRow } from '../terminalScrollback';
import type {
  TerminalCursor,
  TerminalFrame,
  TerminalModes,
  TerminalRow,
  TerminalScrollback,
} from '../terminalTypes';
import {
  terminalCellAtColumn,
  terminalCellEndCol,
  terminalCellHasVisiblePaint,
  terminalCellWidth,
  terminalRowTextLayout,
  terminalRowTextSlice,
} from './cellGeometry';

// The frontend is a viewport cache, not the terminal's history store. A few
// thousand rows keeps several aligned prefetch bands warm while putting a hard
// ceiling on the Map copied during immutable frame application. libghostty owns
// the full 100 MB scrollback and serves deeper bands on demand.
export const DEFAULT_TERMINAL_BUFFER_ROW_LIMIT = 4_096;

export interface TerminalBufferState {
  cols: number;
  viewportRows: number;
  viewportOffset: number;
  totalRows: number;
  atBottom: boolean;
  rowLimit: number;
  generation: number;
  // The backend's stable-id floor: rows evicted off the top so far (the frame's
  // scrollback.oldestId; see decisions.md D8). A buffered row's stable id is
  // `oldestId + position`. The mirror is keyed by current buffer POSITION, not by
  // id; when `oldestId` advances (the backend evicted rows), the carried-over
  // rows + coverage are realigned by the delta so each line keeps its place, and
  // history fetches convert position <-> id through this value. 0 until the
  // scrollback budget first evicts.
  oldestId: number;
  rowsById: ReadonlyMap<number, TerminalRow>;
  cachedRanges: readonly TerminalBufferRowRange[];
  cursor?: TerminalCursor;
  modes?: TerminalModes;
  colors?: TerminalFrame['colors'];
}

export interface TerminalBufferRowRange {
  start: number;
  end: number;
}

export interface TerminalBufferRange {
  start: { row: number; col: number };
  end: { row: number; col: number };
}

export function createTerminalBuffer(
  surface: { cols: number; rows: number },
  options: { rowLimit?: number } = {},
): TerminalBufferState {
  return {
    cols: surface.cols,
    viewportRows: surface.rows,
    viewportOffset: 0,
    totalRows: surface.rows,
    atBottom: true,
    rowLimit: options.rowLimit ?? DEFAULT_TERMINAL_BUFFER_ROW_LIMIT,
    generation: 0,
    oldestId: 0,
    rowsById: new Map(),
    cachedRanges: [],
  };
}

// Realign a carried-over buffer when the backend evicts rows off the top
// (`oldestId` advances by `shift`). Every retained line's position dropped by
// `shift`, so shift the mirror keys + coverage down and drop anything that fell
// below 0 (evicted). This keeps the position-keyed mirror aligned with the
// backend's current buffer across trim, without re-fetching (decisions.md D8).
// Folded into `applyViewportFrameToBuffer`'s per-frame rebuild, so it is not an
// extra pass; it only runs on the rare frame where eviction actually advanced.
function realignBufferForEviction(
  previous: TerminalBufferState,
  shift: number,
  newOldestId: number,
): TerminalBufferState {
  const rowsById = new Map<number, TerminalRow>();
  for (const [rowId, row] of previous.rowsById) {
    const shifted = rowId - shift;
    if (shifted >= 0) rowsById.set(shifted, row);
  }
  const cachedRanges: TerminalBufferRowRange[] = [];
  for (const range of previous.cachedRanges) {
    const start = Math.max(0, range.start - shift);
    const end = range.end - shift;
    if (end > start) cachedRanges.push({ start, end });
  }
  return {
    ...previous,
    oldestId: newOldestId,
    viewportOffset: Math.max(0, previous.viewportOffset - shift),
    rowsById,
    cachedRanges,
  };
}

export function applyViewportFrameToBuffer(
  previous: TerminalBufferState,
  frame: TerminalFrame,
  surface: { cols: number; rows: number },
  options: {
    preserveBlankRows?: boolean;
    preserveShapeRows?: boolean;
    anchorPreservedRowsToViewport?: boolean;
  } = {},
): TerminalBufferState {
  const scrollback = frame.scrollback ?? {};
  const explicitTotalRows = finiteNumber(scrollback.totalRows);
  const hasScrollbackMetadata = frame.scrollback !== undefined;
  const viewportOffset = finiteNumber(scrollback.viewportOffset) ?? 0;
  const viewportRows = finiteNumber(scrollback.viewportRows) ?? surface.rows;
  // If the backend evicted rows off the top since the last frame (the stable-id
  // floor advanced), realign the carried-over mirror + coverage by that many
  // rows before merging this frame, so each retained line keeps its position
  // (the trim-survival fix, decisions.md D8). A no-op until the buffer evicts.
  const oldestId = finiteNumber(scrollback.oldestId) ?? previous.oldestId;
  const evictionShift = Math.max(0, oldestId - previous.oldestId);
  if (evictionShift > 0) {
    previous = realignBufferForEviction(previous, evictionShift, oldestId);
  }
  const fallbackTotalRows =
    hasScrollbackMetadata || frame.dirty === 'partial'
      ? Math.max(previous.totalRows, viewportOffset + viewportRows, surface.rows)
      : Math.max(viewportOffset + viewportRows, surface.rows);
  const totalRows = explicitTotalRows ?? fallbackTotalRows;
  const resetForShapeChange = previous.cols !== surface.cols;
  const preserveRowsForShapeChange =
    resetForShapeChange &&
    (options.preserveBlankRows === true || options.preserveShapeRows === true);
  // A frame reporting fewer rows resets the mirror ONLY when the buffer has
  // genuinely collapsed to (at most) a single screen (no scroll-back left, i.e. a
  // clear / fresh viewport), or for a metadata-less full frame. A real backend
  // frame that dips total_rows while scroll-back still exists is a redraw of the
  // live area, NOT a loss of history: Ink/Claude clear and redraw their bottom
  // region every frame, which makes libghostty's total_rows oscillate. The live
  // frame overwrites the active rows and the scroll-back above is immutable, so we
  // KEEP the whole mirror. Wiping (or trimming) on those dips caused an
  // Ink-specific re-fetch flap: fetched scroll-back rows were dropped and
  // re-requested as total_rows bounced, which read as blank / looping scroll-back.
  const collapsedToSingleScreen =
    explicitTotalRows !== undefined &&
    explicitTotalRows < previous.totalRows &&
    explicitTotalRows <= viewportRows;
  const resetForTimelineReset =
    (!preserveRowsForShapeChange && collapsedToSingleScreen) ||
    (!hasScrollbackMetadata && frame.dirty !== 'partial' && totalRows < previous.totalRows);
  const normalizedRows = normalizeViewportRows(frame, surface);
  const skipResizeBlankRows =
    !resetForTimelineReset && options.preserveBlankRows === true && previous.rowsById.size > 0;
  const preserveRowsThroughBlankFrame =
    !resetForTimelineReset &&
    (resetForShapeChange || options.preserveBlankRows === true) &&
    previous.rowsById.size > 0 &&
    normalizedRows.length > 0 &&
    normalizedRows.every(rowIsBlank);
  const preserveRowsDuringResizeReflow = !resetForTimelineReset && preserveRowsForShapeChange;
  const preserveRowsAsFallbackOnly =
    preserveRowsDuringResizeReflow &&
    options.preserveShapeRows === true &&
    options.anchorPreservedRowsToViewport !== true;
  const cacheOnlyRowsWithCells =
    hasScrollbackMetadata && totalRows > viewportRows && !preserveRowsDuringResizeReflow;
  const resetCache =
    (resetForShapeChange && !preserveRowsThroughBlankFrame && !preserveRowsDuringResizeReflow) ||
    resetForTimelineReset;
  let rowsById = new Map(resetCache ? [] : previous.rowsById);
  let cachedRanges = resetCache || preserveRowsAsFallbackOnly ? [] : [...previous.cachedRanges];
  if (resetForShapeChange && !resetCache) {
    // Width change: libghostty reflows scrollback, so every cached scrollback row is
    // stale (old width, shifted position). Keep ONLY the previous viewport rows as an
    // anti-flicker bridge through reflow churn (re-keyed to the new offset, clipped to
    // the new width) and drop the scrolled-back history plus its coverage, so scrolling
    // back re-fetches reflowed rows from the backend instead of painting stale geometry
    // (the Ink resize jumble). This is WezTerm's make_all_stale-on-resize discipline;
    // see scrollback-coverage-design.md and decisions.md D8.
    rowsById = anchorPreviousViewportRows(previous, surface, viewportOffset);
    cachedRanges =
      rowsById.size > 0
        ? addCachedRange([], viewportOffset, viewportOffset + previous.viewportRows)
        : [];
  }
  const cachedRowIds: number[] = [];
  const uncachedRowIds: number[] = [];
  // A metadata-less first seed treats its one-screen rows as settled. If the
  // next frame reveals real scrollback, clear blank provenance from that small
  // prior viewport once so those blanks can be fetched after they drift away.
  // This replaces the old scan over every cached range on every live frame.
  if (cacheOnlyRowsWithCells && previous.totalRows <= previous.viewportRows) {
    const previousEnd = previous.viewportOffset + previous.viewportRows;
    for (let rowId = previous.viewportOffset; rowId < previousEnd; rowId += 1) {
      const row = rowsById.get(rowId);
      if (row && !rowHasCells(row)) uncachedRowIds.push(rowId);
    }
  }

  for (const row of normalizedRows) {
    const rowId = viewportOffset + row.index;
    if (preserveRowsThroughBlankFrame && rowIsBlank(row)) continue;
    if (skipResizeBlankRows && rowIsBlank(row)) {
      if (!resetForShapeChange && rowsById.delete(rowId)) uncachedRowIds.push(rowId);
      continue;
    }
    const existing = rowsById.get(rowId);
    if (shouldStoreRow(frame, row, existing)) {
      rowsById.set(rowId, rowWithId(row, rowId));
      if (!cacheOnlyRowsWithCells || rowHasCells(row)) {
        cachedRowIds.push(rowId);
      } else {
        // A live row that was overwritten with a blank remains covered through
        // `coverageRanges` while it is in the viewport, but must not retain old
        // cached provenance after it drifts into scrollback. Fetched blank rows
        // are untouched and remain valid cached history.
        uncachedRowIds.push(rowId);
      }
    }
  }

  cachedRanges = addCachedRows(cachedRanges, cachedRowIds);
  cachedRanges = removeCachedRows(cachedRanges, uncachedRowIds);
  const prunedRowIds = pruneRows(rowsById, previous.rowLimit, [
    { start: viewportOffset, end: viewportOffset + viewportRows },
  ]);
  cachedRanges = removeCachedRows(cachedRanges, prunedRowIds);

  return {
    cols: surface.cols,
    viewportRows,
    viewportOffset,
    totalRows,
    atBottom: scrollback.atBottom ?? viewportOffset + viewportRows >= totalRows,
    rowLimit: previous.rowLimit,
    generation: previous.generation + 1,
    oldestId,
    rowsById,
    cachedRanges,
    cursor: cursorWithAbsoluteRow(frame.cursor, viewportOffset, viewportRows, surface.cols),
    modes: frame.modes,
    colors: frame.colors,
  };
}

export function mergeHistoryWindowIntoBuffer(
  previous: TerminalBufferState,
  frame: TerminalFrame,
  surface: { cols: number; rows: number },
  startRow: number,
  totalRows = Math.max(surface.rows, startRow + frame.rows.length),
  replace = false,
): TerminalBufferState {
  const nextTotalRows = Math.max(surface.rows, totalRows);
  const resetForShapeChange = previous.cols !== surface.cols;
  const resetForTimelineReset = nextTotalRows < previous.totalRows;
  const preservePrevious = !replace && !resetForShapeChange && !resetForTimelineReset;
  const rowsById = new Map<number, TerminalRow>();
  let cachedRanges: TerminalBufferRowRange[] = [];
  if (preservePrevious) {
    for (const [rowId, row] of previous.rowsById) rowsById.set(rowId, row);
    cachedRanges = [...previous.cachedRanges];
  }

  const cachedRowIds: number[] = [];
  for (const row of frame.rows) {
    const rowId = startRow + row.index;
    rowsById.set(rowId, rowWithId(filterRowToCols(row, surface.cols), rowId));
    cachedRowIds.push(rowId);
  }
  cachedRanges = addCachedRows(cachedRanges, cachedRowIds);

  const viewportRows = surface.rows;
  const viewportOffset = Math.max(0, nextTotalRows - viewportRows);
  const prunedRowIds = pruneRows(rowsById, previous.rowLimit, [
    { start: startRow, end: startRow + frame.rows.length },
    { start: viewportOffset, end: viewportOffset + viewportRows },
  ]);
  cachedRanges = removeCachedRows(cachedRanges, prunedRowIds);

  return {
    cols: surface.cols,
    viewportRows,
    viewportOffset,
    totalRows: nextTotalRows,
    atBottom: preservePrevious ? previous.atBottom : (frame.scrollback?.atBottom ?? false),
    rowLimit: previous.rowLimit,
    generation: previous.generation + 1,
    oldestId: previous.oldestId,
    rowsById,
    cachedRanges,
    // History bands supply cells only. Live input state belongs to the
    // viewport, even if an older request finishes after a new frame.
    cursor: preservePrevious ? previous.cursor : cursorWithAbsoluteRow(frame.cursor, startRow),
    modes: preservePrevious ? previous.modes : frame.modes,
    colors: preservePrevious ? previous.colors : frame.colors,
  };
}

export function frameFromBufferWindow(
  state: TerminalBufferState,
  startRow: number,
  rowCount: number,
): TerminalFrame {
  const clampedStart = Math.max(0, Math.min(startRow, Math.max(0, state.totalRows - 1)));
  const count = Math.max(1, rowCount);
  const rows: TerminalRow[] = [];

  for (let index = 0; index < count; index += 1) {
    const rowId = clampedStart + index;
    const cached = state.rowsById.get(rowId);
    rows.push(
      cached
        ? { ...cloneTerminalRow(cached), index, dirty: true }
        : { index, dirty: true, cells: [] },
    );
  }

  const cursor = cursorForWindow(state.cursor, clampedStart, count);

  return {
    dirty: 'full',
    cols: state.cols,
    colors: state.colors,
    modes: state.modes,
    scrollback: scrollbackForState(state),
    cursor,
    rows,
  };
}

export function frameFromBufferSnapshot(state: TerminalBufferState): TerminalFrame {
  const rows = [...state.rowsById.entries()]
    .sort(([left], [right]) => left - right)
    .map(([rowId, row]) => ({ ...cloneTerminalRow(row), index: rowId, dirty: true }));

  return {
    dirty: 'full',
    cols: state.cols,
    colors: state.colors,
    modes: state.modes,
    scrollback: scrollbackForState(state),
    cursor: state.cursor,
    rows,
  };
}

export function frameFromBufferAbsoluteWindow(
  state: TerminalBufferState,
  startRow: number,
  rowCount: number,
): TerminalFrame {
  const maxStart = Math.max(0, state.totalRows - 1);
  const clampedStart = Math.max(0, Math.min(Math.floor(startRow), maxStart));
  const remainingRows = Math.max(1, state.totalRows - clampedStart);
  const count = Math.max(1, Math.min(Math.floor(rowCount), remainingRows));
  const rows: TerminalRow[] = [];

  for (let index = 0; index < count; index += 1) {
    const rowId = clampedStart + index;
    const cached = state.rowsById.get(rowId);
    rows.push(
      cached ? { ...cloneTerminalRow(cached), index: rowId, dirty: true } : blankRow(rowId),
    );
  }

  return {
    dirty: 'full',
    cols: state.cols,
    colors: state.colors,
    modes: state.modes,
    scrollback: scrollbackForState(state),
    cursor: state.cursor,
    rows,
  };
}

export function terminalBufferHasRows(
  state: TerminalBufferState,
  startRow: number,
  rowCount: number,
): boolean {
  return terminalBufferCachedRangeForRows(state, startRow, rowCount) !== null;
}

// Physical row-map presence check, regardless of trusted coverage. This is useful
// for diagnostics, but it does NOT mean the rows are safe to render without a
// fetch: a stale blank row from an earlier live viewport may still be present in
// the mirror after drifting into scrollback. Fetch decisions must use
// `terminalBufferHasRows`, which applies the provenance coverage model.
export function terminalBufferRowsPresent(
  state: TerminalBufferState,
  startRow: number,
  rowCount: number,
): boolean {
  const start = Math.max(0, Math.floor(startRow));
  const end = Math.min(state.totalRows, start + Math.max(0, Math.floor(rowCount)));
  if (end <= start) return false;
  for (let rowId = start; rowId < end; rowId += 1) {
    if (!state.rowsById.has(rowId)) return false;
  }
  return true;
}

export function terminalBufferCachedRangeForRows(
  state: TerminalBufferState,
  startRow: number,
  rowCount: number,
): TerminalBufferRowRange | null {
  const start = Math.max(0, startRow);
  const requestedEnd = start + Math.max(0, rowCount);
  if (requestedEnd > state.totalRows) return null;
  const end = Math.min(state.totalRows, requestedEnd);
  if (end <= start) return { start, end };

  for (const range of coverageRanges(state)) {
    if (range.end <= start) continue;
    if (range.start > start) return null;
    if (range.end >= end) return range;
  }
  return null;
}

export function terminalBufferFullyCached(state: TerminalBufferState): boolean {
  return terminalBufferHasRows(state, 0, state.totalRows);
}

export function terminalBufferRowText(
  state: TerminalBufferState,
  rowId: number,
  trimRight = false,
): string {
  const row = state.rowsById.get(rowId);
  const text = terminalRowTextLayout(row, state.cols).text;
  return trimRight ? text.replace(/\s+$/u, '') : text;
}

export function terminalBufferSelectionText(
  state: TerminalBufferState,
  range: TerminalBufferRange,
  cols = state.cols,
): string {
  const lines: string[] = [];
  for (let rowId = range.start.row; rowId <= range.end.row; rowId += 1) {
    const from = rowId === range.start.row ? range.start.col : 0;
    const toInclusive = rowId === range.end.row ? range.end.col : cols - 1;
    lines.push(terminalRowTextSlice(state.rowsById.get(rowId), from, toInclusive, cols, true));
  }
  return lines.join('\n');
}

export function expandTerminalBufferRangeToCellBounds(
  state: TerminalBufferState,
  range: TerminalBufferRange,
  cols = state.cols,
): TerminalBufferRange {
  if (cols <= 0) return normalizeBufferRange(range.start, range.end);
  const normalized = normalizeBufferRange(range.start, range.end);
  const maxCol = Math.max(0, Math.floor(cols) - 1);

  const start = expandBufferRangeStart(state, normalized.start, maxCol, cols);
  const end = expandBufferRangeEnd(state, normalized.end, maxCol, cols);
  return normalizeBufferRange(start, end);
}

export function selectAllTerminalBufferRange(
  state: TerminalBufferState,
  cols = state.cols,
): TerminalBufferRange | null {
  if (state.rowsById.size === 0 || cols <= 0) return null;
  let firstRow: number | null = null;
  let lastRow: number | null = null;
  for (const [rowId, row] of [...state.rowsById.entries()].sort(
    ([left], [right]) => left - right,
  )) {
    if (firstRow === null) firstRow = rowId;
    if (row.cells.some(cell => cell.text.trim().length > 0)) lastRow = rowId;
  }
  if (firstRow === null) return null;
  return {
    start: { row: firstRow, col: 0 },
    end: { row: lastRow ?? firstRow, col: Math.max(0, cols - 1) },
  };
}

function normalizeViewportRows(
  frame: TerminalFrame,
  surface: { cols: number; rows: number },
): TerminalRow[] {
  if (frame.dirty === 'clean') return [];
  if (frame.dirty === 'partial') {
    return frame.rows
      .filter(row => row.index >= 0 && row.index < surface.rows)
      .map(row => ({ ...filterRowToCols(row, surface.cols), index: row.index }));
  }

  const byIndex = new Map(frame.rows.map(row => [row.index, row]));
  return Array.from({ length: surface.rows }, (_, index) => {
    const source = byIndex.get(index);
    return source
      ? { ...filterRowToCols(source, surface.cols), index }
      : { index, dirty: true, cells: [] };
  });
}

function filterRowToCols(row: TerminalRow, cols: number): TerminalRow {
  return {
    ...cloneTerminalRow(row),
    cells: row.cells
      .filter(cell => cell.col < cols)
      .map(cell => ({ ...cell, width: terminalCellWidth(cell, cols) })),
  };
}

function rowWithId(row: TerminalRow, rowId: number): TerminalRow {
  return { ...cloneTerminalRow(row), index: rowId };
}

function anchorPreviousViewportRows(
  previous: TerminalBufferState,
  surface: { cols: number; rows: number },
  nextViewportOffset: number,
) {
  // Keep ONLY the previous viewport rows, re-keyed to the new viewport offset and
  // clipped to the new width, as an anti-flicker bridge. Scrolled-back history is
  // intentionally dropped: after a width change libghostty has reflowed it, so the
  // cached copy is stale (old width, shifted) and must re-fetch reflowed (D8).
  const rowsById = new Map<number, TerminalRow>();
  const previousStart = previous.viewportOffset;
  const previousEnd = previous.viewportOffset + previous.viewportRows;
  for (const [rowId, row] of previous.rowsById) {
    if (rowId >= previousStart && rowId < previousEnd) {
      const nextRowId = nextViewportOffset + (rowId - previousStart);
      rowsById.set(nextRowId, rowWithId(filterRowToCols(row, surface.cols), nextRowId));
    }
  }
  return rowsById;
}

function shouldStoreRow(
  frame: TerminalFrame,
  row: TerminalRow,
  existing: TerminalRow | undefined,
): boolean {
  if (frame.dirty === 'partial' && row.dirty === false) return false;
  if (!existing) return true;
  if (frame.dirty !== 'partial') return true;
  return true;
}

function rowIsBlank(row: TerminalRow): boolean {
  return !row.cells.some(terminalCellHasVisiblePaint);
}

function rowHasCells(row: TerminalRow): boolean {
  return row.cells.length > 0;
}

function cursorWithAbsoluteRow(
  cursor: TerminalCursor | undefined,
  rowOffset: number,
  rowCount?: number,
  colCount?: number,
): TerminalCursor | undefined {
  const row = cursor?.position?.row ?? cursor?.row;
  const col = cursor?.position?.col ?? cursor?.col;
  if (!Number.isFinite(row) || !Number.isFinite(col)) return cursor;
  const localRow = clampCursorCoordinate(row as number, rowCount);
  const localCol = clampCursorCoordinate(col as number, colCount);
  const absoluteRow = rowOffset + localRow;
  return {
    ...cursor,
    row: absoluteRow,
    col: localCol,
    position: { row: absoluteRow, col: localCol },
  };
}

function clampCursorCoordinate(value: number, limit?: number): number {
  if (limit === undefined || !Number.isFinite(limit) || limit <= 0) return value;
  return Math.min(Math.max(0, limit - 1), Math.max(0, value));
}

function cursorForWindow(
  cursor: TerminalCursor | undefined,
  startRow: number,
  rowCount: number,
): TerminalCursor | undefined {
  const row = cursor?.position?.row ?? cursor?.row;
  const col = cursor?.position?.col ?? cursor?.col;
  if (!Number.isFinite(row) || !Number.isFinite(col)) return cursor;
  const windowRow = (row as number) - startRow;
  if (windowRow < 0 || windowRow >= rowCount) {
    return { ...cursor, visible: false };
  }
  return {
    ...cursor,
    row: windowRow,
    col: col as number,
    position: { row: windowRow, col: col as number },
  };
}

function blankRow(index: number): TerminalRow {
  return {
    index,
    dirty: true,
    cells: [],
  };
}

function normalizeBufferRange(
  a: TerminalBufferRange['start'],
  b: TerminalBufferRange['end'],
): TerminalBufferRange {
  if (a.row < b.row || (a.row === b.row && a.col <= b.col)) {
    return { start: { ...a }, end: { ...b } };
  }
  return { start: { ...b }, end: { ...a } };
}

function expandBufferRangeStart(
  state: TerminalBufferState,
  cell: TerminalBufferRange['start'],
  maxCol: number,
  cols: number,
): TerminalBufferRange['start'] {
  const col = clampCol(cell.col, maxCol);
  const renderedCell = terminalCellAtColumn(state.rowsById.get(cell.row), col, cols);
  return { row: cell.row, col: renderedCell ? clampCol(renderedCell.col, maxCol) : col };
}

function expandBufferRangeEnd(
  state: TerminalBufferState,
  cell: TerminalBufferRange['end'],
  maxCol: number,
  cols: number,
): TerminalBufferRange['end'] {
  const col = clampCol(cell.col, maxCol);
  const renderedCell = terminalCellAtColumn(state.rowsById.get(cell.row), col, cols);
  return {
    row: cell.row,
    col: renderedCell ? clampCol(terminalCellEndCol(renderedCell, cols) - 1, maxCol) : col,
  };
}

function clampCol(col: number, maxCol: number) {
  return Math.max(0, Math.min(maxCol, Math.floor(Number.isFinite(col) ? col : 0)));
}

function scrollbackForState(state: TerminalBufferState): TerminalScrollback {
  return {
    totalRows: state.totalRows,
    scrollbackRows: Math.max(0, state.totalRows - state.viewportRows),
    viewportOffset: state.viewportOffset,
    viewportRows: state.viewportRows,
    atBottom: state.atBottom,
    oldestId: state.oldestId,
  };
}

function finiteNumber(value: unknown): number | undefined {
  return typeof value === 'number' && Number.isFinite(value) ? value : undefined;
}

function pruneRows(
  rowsById: Map<number, TerminalRow>,
  rowLimit: number,
  keepRanges: readonly TerminalBufferRowRange[],
): number[] {
  if (rowsById.size <= rowLimit) return [];
  const pruned: number[] = [];
  // Pruning is cold-path work, only when a live or fetched band crosses the
  // hard cache bound. Evict rows farthest from both the requested history band
  // and live tail, so a deep-scroll fetch is not immediately discarded merely
  // because its ids are older than the tail.
  const ids = [...rowsById.keys()].sort((left, right) => {
    const distance = distanceFromRanges(right, keepRanges) - distanceFromRanges(left, keepRanges);
    return distance || left - right;
  });
  for (const id of ids) {
    if (rowsById.size <= rowLimit) return pruned;
    if (distanceFromRanges(id, keepRanges) === 0) continue;
    rowsById.delete(id);
    pruned.push(id);
  }
  return pruned;
}

function distanceFromRanges(rowId: number, ranges: readonly TerminalBufferRowRange[]): number {
  let distance = Number.POSITIVE_INFINITY;
  for (const range of ranges) {
    if (rowId >= range.start && rowId < range.end) return 0;
    distance = Math.min(
      distance,
      rowId < range.start ? range.start - rowId : rowId - range.end + 1,
    );
  }
  return distance;
}

// The rows the buffer can render without a fetch: coverage by provenance, never
// by content (scrollback-coverage-design.md sec 1/4). It is the settled cached
// ranges (rows-with-cells from live frames, plus fetched bands) UNION the rows
// currently present in the live viewport. A row in the current viewport is
// covered whether or not it has characters: a blank row in the live screen is
// real content, not a miss (this is the Ink-tail fix). A blank row that has
// DRIFTED out of the viewport is in neither set, so a scroll-back to it
// re-fetches and gets the real content (the stale-blank guard). Fetched blank
// rows are covered because they are recorded in `cachedRanges`.
function coverageRanges(state: TerminalBufferState): TerminalBufferRowRange[] {
  let ranges: TerminalBufferRowRange[] = [...state.cachedRanges];
  const viewportEnd = state.viewportOffset + state.viewportRows;
  const present: number[] = [];
  for (let rowId = state.viewportOffset; rowId < viewportEnd; rowId += 1) {
    if (state.rowsById.has(rowId)) present.push(rowId);
  }
  for (const range of rangesFromRowIds(present)) {
    ranges = addCachedRange(ranges, range.start, range.end);
  }
  return ranges;
}

function addCachedRange(
  ranges: readonly TerminalBufferRowRange[],
  startRow: number,
  endRow: number,
): TerminalBufferRowRange[] {
  const start = Math.max(0, Math.floor(startRow));
  const end = Math.max(start, Math.floor(endRow));
  if (end <= start) return [...ranges];

  const next: TerminalBufferRowRange[] = [];
  let pending: TerminalBufferRowRange = { start, end };
  let inserted = false;

  for (const range of ranges) {
    if (range.end < pending.start) {
      next.push(range);
      continue;
    }
    if (range.start > pending.end) {
      if (!inserted) {
        next.push(pending);
        inserted = true;
      }
      next.push(range);
      continue;
    }
    pending = {
      start: Math.min(pending.start, range.start),
      end: Math.max(pending.end, range.end),
    };
  }

  if (!inserted) next.push(pending);
  return next;
}

function addCachedRows(
  ranges: readonly TerminalBufferRowRange[],
  rowIds: readonly number[],
): TerminalBufferRowRange[] {
  let next = [...ranges];
  for (const rowId of rowIds) {
    next = addCachedRange(next, rowId, rowId + 1);
  }
  return next;
}

function removeCachedRows(
  ranges: readonly TerminalBufferRowRange[],
  rowIds: readonly number[],
): TerminalBufferRowRange[] {
  if (rowIds.length === 0 || ranges.length === 0) return [...ranges];
  const removals = [...new Set(rowIds)]
    .filter(Number.isFinite)
    .map(rowId => Math.max(0, Math.floor(rowId)))
    .sort((left, right) => left - right);
  const next: TerminalBufferRowRange[] = [];

  for (const range of ranges) {
    let start = range.start;
    for (const rowId of removals) {
      if (rowId < start) continue;
      if (rowId >= range.end) break;
      if (rowId > start) next.push({ start, end: rowId });
      start = rowId + 1;
    }
    if (start < range.end) next.push({ start, end: range.end });
  }
  return next;
}

function rangesFromRowIds(rowIds: Iterable<number>): TerminalBufferRowRange[] {
  const ids = [...rowIds].sort((left, right) => left - right);
  const ranges: TerminalBufferRowRange[] = [];
  for (const id of ids) {
    if (!Number.isFinite(id)) continue;
    const rowId = Math.max(0, Math.floor(id));
    const last = ranges.at(-1);
    if (last && last.end >= rowId) {
      last.end = Math.max(last.end, rowId + 1);
    } else {
      ranges.push({ start: rowId, end: rowId + 1 });
    }
  }
  return ranges;
}
