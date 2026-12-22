import type { TerminalSurface } from '../../terminalScrollback';
import { crtCurve } from '../../terminalCrt';
import type { BufferCell } from './types';

// Mouse and touch share bufferCellAt. The pixel-to-cell math below stays
// independent of the DOM so virtualization can be tested in isolation.
//
// The canvas is virtualized: it paints only a window of rows and is positioned
// with `top: startRow * cellHeight`. A pointer's coordinates relative to the
// canvas element (clientXY minus the canvas bounding rect) are therefore
// window-local. We add the painted `startRow` back to land in
// composite-frame ("buffer") coordinates, which survive scrolling.

export function clamp(value: number, min: number, max: number): number {
  if (value < min) return min;
  if (value > max) return max;
  return value;
}

// Map a pointer position on the warped (CRT) canvas back to the content
// coordinate under it. The CRT post-pass samples content at crtCurve(screenUV),
// so the cell shown at a screen point IS crtCurve(that point): running the same
// forward warp on the pointer is the exact inverse, no iteration needed. A
// no-op when curvature <= 0 (the flat terminal). `width`/`height` are the
// canvas CSS size; the returned point is in the same window-local pixel space
// as the input, so callers divide by the cell size exactly as before.
export function applyCrtWarp(
  localX: number,
  localY: number,
  width: number,
  height: number,
  curvature: number,
): { x: number; y: number } {
  if (!(curvature > 0) || width <= 0 || height <= 0) return { x: localX, y: localY };
  const warped = crtCurve(localX / width, localY / height, curvature);
  return { x: warped.u * width, y: warped.v * height };
}

// Map a point relative to the canvas top-left to a cell in buffer coordinates.
// `startRow` is the painted window origin (terminalController.getStartRow()),
// which already includes the overscan clamp. `rowCount` is the number of rows in
// the composite frame. Coordinates are clamped into the grid so a drag that
// leaves the canvas still resolves to the nearest edge cell. Returns null only
// when the surface has no cells to hit.
export function pointToCell(
  localX: number,
  localY: number,
  surface: TerminalSurface,
  startRow: number,
  rowCount: number,
): BufferCell | null {
  if (surface.cols <= 0 || rowCount <= 0) return null;

  const col = clamp(Math.floor(localX / surface.cellWidth), 0, surface.cols - 1);
  const windowRow = Math.floor(localY / surface.cellHeight);
  const row = clamp(startRow + windowRow, 0, rowCount - 1);
  return { row, col };
}

// The window-local pixel rect for a buffer cell, or null if the cell is outside
// the painted window. Used to draw overlay decorations.
export function cellRectInWindow(
  cell: BufferCell,
  startRow: number,
  displayRows: number,
  surface: TerminalSurface,
): { x: number; y: number; width: number; height: number } | null {
  const windowRow = cell.row - startRow;
  if (windowRow < 0 || windowRow >= displayRows) return null;
  return {
    x: cell.col * surface.cellWidth,
    y: windowRow * surface.cellHeight,
    width: surface.cellWidth,
    height: surface.cellHeight,
  };
}

export function bufferCellAt(
  port: {
    getCanvas(): HTMLCanvasElement | null;
    getCrtCurvature(): number;
    getStartRow(): number;
    getRowCount(): number;
    getSurface(): TerminalSurface;
  },
  point: { clientX: number; clientY: number },
): BufferCell | null {
  const rect = port.getCanvas()?.getBoundingClientRect();
  if (!rect) return null;
  const { x, y } = applyCrtWarp(
    point.clientX - rect.left,
    point.clientY - rect.top,
    rect.width,
    rect.height,
    port.getCrtCurvature(),
  );
  return pointToCell(x, y, port.getSurface(), port.getStartRow(), port.getRowCount());
}
