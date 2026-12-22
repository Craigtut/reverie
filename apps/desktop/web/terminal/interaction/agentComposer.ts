import type { TerminalFrame, TerminalRow } from '../../terminalTypes';
import type { BufferCell } from './types';

// The peer projection uses the adapters' display names. Scope recognition to
// the live footer. A prompt quoted in output must never become a keyboard target.
export function hitsAgentComposer(agent: string, frame: TerminalFrame, hit: BufferCell): boolean {
  const { rows, cursor, cols } = frame;
  if (!cols || !rows.length || hit.col < 0 || hit.col >= cols) return false;
  const end = rows.length - 1;
  // Leave room for the status and shortcut lines below the current draft.
  const footer = Math.max(0, end - 6);
  const index = hit.row - rows[0].index;
  if (rows[index]?.index !== hit.row) return false;
  const caret = cursor?.position?.row ?? cursor?.row;
  const liveCaret = cursor?.visible && caret !== undefined ? caret - rows[0].index : -1;

  if (agent === 'Codex CLI') {
    // Codex shades the entire composer, including the blank padding above
    // and below the draft. The cursor may be on any wrapped line.
    if (!rows[liveCaret] || !shaded(rows[liveCaret], cols)) return false;
    let top = liveCaret;
    let bottom = liveCaret;
    while (top > 0 && shaded(rows[top - 1], cols)) top--;
    while (bottom < end && shaded(rows[bottom + 1], cols)) bottom++;
    if (bottom < footer || index < top || index > bottom) return false;
    return rows.slice(top, liveCaret + 1).some(row => prompt(row, '›'));
  }

  if (agent !== 'Claude Code' && agent !== 'Cortex Code') return false;
  // Claude and Cortex draw their own caret with inverse video between
  // two horizontal rules. Cortex has no leading prompt glyph.
  let bottom = end;
  while (bottom >= footer && !rule(rows[bottom], cols)) bottom--;
  // Include the two rules themselves. A one-line input is otherwise only
  // one text row tall. Adjacent output and status controls stay outside.
  if (bottom < footer || bottom < 2 || index > bottom) return false;
  let top = bottom - 1;
  while (top >= 0 && !rule(rows[top], cols)) top--;
  if (top < 0 || index < top) return false;
  if (agent === 'Claude Code' && !prompt(rows[top + 1], '❯')) return false;
  if (liveCaret >= 0) return liveCaret > top && liveCaret < bottom;
  let inverse = 0;
  for (let i = top + 1; i < bottom; i++) {
    for (const cell of rows[i].cells) {
      if (cell.style?.inverse && !cell.style.invisible) inverse++;
    }
  }
  return inverse === 1;
}

function prompt(row: TerminalRow, glyph: string) {
  return row.cells.some(cell => cell.col <= 1 && cell.text === glyph);
}

function shaded(row: TerminalRow, cols: number) {
  return (
    row.cells[0]?.col === 0 &&
    row.cells[0].bg != null &&
    row.cells.at(-1)?.col === cols - 1 &&
    row.cells.at(-1)?.bg != null
  );
}

function rule(row: TerminalRow, cols: number) {
  return row.cells.length >= cols - 2 && row.cells.every(cell => cell.text === '─');
}
