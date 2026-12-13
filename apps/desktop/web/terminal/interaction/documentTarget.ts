import type { TerminalRow } from '../../terminalTypes';
import {
  terminalCellEndCol,
  terminalRowTextLayout,
  terminalTextRangeToCellSpan,
} from '../cellGeometry';
import type { BufferCell, BufferLinkSpan } from './types';

export type DocumentTarget =
  | { kind: 'uri' | 'path'; text: string }
  | { kind: 'label'; text: string; fallback?: string };

export interface DocumentHit extends BufferLinkSpan {
  sessionId: string;
  target: DocumentTarget;
}

type ReadRow = (id: number) => TerminalRow | undefined;

// Scan only the pointed token and bounded continuations, never on frame paint.
// A quoted path can include spaces. The backend checks actual file identity.
const tokens = /"[^"]+"|'[^']+'|`[^`]+`|[^\s"'`<>|]+/gu;
const pathLike =
  /^(?:file:\/|(?:~|\.{1,2})?\/|[A-Za-z]:[\\/])|[\\/][^\\/]+|\.[\p{L}\d]+(?:[:#].*)?$|^(?:README|LICENSE|CHANGELOG|Makefile|Dockerfile)$/iu;

function visiblePath(cell: BufferCell, row: TerminalRow, cols: number, read: ReadRow) {
  const layout = terminalRowTextLayout(row, cols);
  let text = layout.text;
  let prefix = 0;
  for (let i = 1; i <= 8 && /^\S/u.test(text); i++) {
    const prev = read(cell.row - i);
    if (!prev) break;
    const tail = terminalRowTextLayout(prev, cols).text.match(/\S+$/u)?.[0];
    if (!tail) break;
    prefix += tail.length;
    text = tail + text;
    if (tail.length < cols) break;
  }
  for (let i = 1; i <= 8 && /\S$/u.test(text); i++) {
    const next = read(cell.row + i);
    if (!next) break;
    const head = terminalRowTextLayout(next, cols).text.match(/^\S+/u)?.[0];
    if (!head) break;
    text += head;
    if (head.length < cols) break;
  }
  for (const match of text.matchAll(tokens)) {
    const raw = match[0];
    const quoted = /^["'`]/.test(raw);
    const token = quoted
      ? raw.slice(1, -1)
      : raw
          .slice(raw.lastIndexOf('](') < 0 ? 0 : raw.lastIndexOf('](') + 2)
          .replace(/^[([{]+/u, '')
          .replace(/[.,;!?:)\]}]+$/u, '');
    if (!pathLike.test(token) || /^(?!file:)[a-z][\w+.-]*:\/\//i.test(token)) continue;
    const from = match.index + raw.lastIndexOf(token) - prefix;
    const span = terminalTextRangeToCellSpan(layout, from, from + token.length);
    if (cell.col >= span.startCol && cell.col < span.endCol) return { ...span, text: token };
  }
  return null;
}

function underlinedLabel(cell: BufferCell, row: TerminalRow) {
  let startCol = -1;
  let endCol = -1;
  let text = '';
  for (const c of row.cells) {
    const underline = c.underline || (c.style?.underline && c.style.underline !== 'none');
    if (!underline || c.col !== endCol) {
      if (startCol >= 0 && cell.col >= startCol && cell.col < endCol) break;
      startCol = -1;
      text = '';
      if (!underline) continue;
    }
    if (startCol < 0) startCol = c.col;
    endCol = terminalCellEndCol(c);
    text += c.text;
  }
  return startCol >= 0 && cell.col >= startCol && cell.col < endCol && text.trim()
    ? { startCol, endCol, text: text.trim() }
    : null;
}

export function documentAt(
  cell: BufferCell,
  cols: number,
  read: ReadRow,
  sessionId: string,
  codex: boolean,
): DocumentHit | null {
  const row = read(cell.row);
  if (!row) return null;
  const base = { row: cell.row, sessionId };
  const explicit = row.hyperlinks?.find(h => cell.col >= h.startCol && cell.col < h.endCol);
  if (explicit) {
    if (/^(?!file:)[a-z][\w+.-]*:/i.test(explicit.href)) return null;
    return { ...base, ...explicit, target: { kind: 'uri', text: explicit.href } };
  }
  const path = visiblePath(cell, row, cols, read);
  const label = codex && underlinedLabel(cell, row);
  if (label) {
    return {
      ...base,
      ...label,
      href: label.text,
      target: { kind: 'label', text: label.text, fallback: path?.text },
    };
  }
  if (!path) return null;
  return { ...base, ...path, href: path.text, target: { kind: 'path', text: path.text } };
}
