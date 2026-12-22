import type { TerminalRow } from '../../terminalTypes';
import {
  terminalRowTextLayout,
  terminalRowTextSlice,
  terminalTextRangeToCellSpan,
  type TerminalRowTextLayout,
} from '../cellGeometry';
import type { BufferLinkSpan } from './types';

// Mouse-reporting TUIs can own a label with a different OSC 8 destination.
// The viewer always handles a visible URL itself.
export function viewerOwnsLink(link: BufferLinkSpan, tracking: boolean) {
  return !tracking || !link.explicit || link.href === link.text;
}

export interface DetectedLink {
  start: number; // inclusive text offset
  end: number; // exclusive text offset
  href: string; // normalized, openable
}

// http/https URLs, or a bare www. host that we promote to https. We then trim
// trailing punctuation that is far more likely sentence punctuation than part of
// the URL.
const URL_PATTERN = /(?:https?:\/\/|www\.)[^\s<>"'`]+/gi;
const TRAILING_PUNCTUATION = /[.,;:!?)\]}'"]+$/;

function trimTrailingPunctuation(match: string): string {
  const stripped = match.replace(TRAILING_PUNCTUATION, '');
  // Keep a single closing paren if the URL opened one (balanced parens, e.g.
  // wikipedia URLs); otherwise the stripped form stands.
  if (match.endsWith(')') && match.includes('(') && !stripped.endsWith(')')) {
    return `${stripped})`;
  }
  return stripped;
}

export function normalizeUrl(raw: string): string {
  const trimmed = raw.trim();
  return /^www\./i.test(trimmed) ? `https://${trimmed}` : trimmed;
}

// Whether a scheme is safe to open externally. Outward-facing, so we allowlist.
export function isOpenableUrl(href: string): boolean {
  return /^https?:\/\//i.test(href);
}

// If the entire (trimmed) text is a single URL, return the normalized href, else
// null. Used to decide whether a selection should offer "Open as URL". Trailing
// sentence punctuation is stripped the same way detectLinks does, so selecting
// "https://example.com." opens the clean URL rather than one with a stray dot.
export function asUrl(text: string): string | null {
  const trimmed = text.trim();
  if (trimmed.length === 0 || /\s/.test(trimmed)) return null;
  const candidate = trimTrailingPunctuation(trimmed);
  if (!/^(?:https?:\/\/|www\.)\S+$/i.test(candidate)) return null;
  const href = normalizeUrl(candidate);
  return isOpenableUrl(href) ? href : null;
}

// All URL-like spans on a single row's plain text, as half-open column ranges.
export function detectLinks(rowText: string): DetectedLink[] {
  const links: DetectedLink[] = [];
  URL_PATTERN.lastIndex = 0;
  let match: RegExpExecArray | null = URL_PATTERN.exec(rowText);
  while (match !== null) {
    const raw = match[0];
    const trimmed = trimTrailingPunctuation(raw);
    if (trimmed.length > 0) {
      const href = normalizeUrl(trimmed);
      if (isOpenableUrl(href)) {
        links.push({ start: match.index, end: match.index + trimmed.length, href });
      }
    }
    match = URL_PATTERN.exec(rowText);
  }
  return links;
}

// The wire has no soft-wrap flag. Follow a URL path/query only across a
// filled right edge into a contiguous token at column zero. Never extend a
// host name by guessing. Include nearby cached rows when scrolling clips a
// link, but keep work bounded even on long runs of unbroken output.
const MAX_LINK_ROWS = 128;
const MAX_LINK_LENGTH = 16384;
const URL_TAIL = /(?:https?:\/\/|www\.)[^\s<>"'`/?#]+[/?#][^\s<>"'`]*$/i;
const NEW_URL = /^(?:https?:\/\/|www\.)/i;

export function terminalLinks(
  rows: ReadonlyMap<number, TerminalRow>,
  cols: number,
  start: number,
  end: number,
): BufferLinkSpan[] {
  const spans: BufferLinkSpan[] = [];
  // An explicit OSC 8 destination owns its cells, even when the label
  // resembles a different URL. Local files use the Shift gesture only.
  for (let id = start; id < end; id++) {
    const row = rows.get(id);
    if (!row?.hyperlinks) continue;
    for (const link of row.hyperlinks) {
      if (!isOpenableUrl(link.href)) continue;
      const text = terminalRowTextSlice(row, link.startCol, link.endCol - 1, cols);
      spans.push({ row: id, ...link, text, explicit: true });
    }
  }
  const layouts = new Map<number, TerminalRowTextLayout>();
  function layout(id: number) {
    const row = rows.get(id);
    if (!row) return;
    let cached = layouts.get(id);
    if (!cached) {
      cached = terminalRowTextLayout(row, cols);
      layouts.set(id, cached);
    }
    return cached;
  }

  let first = start;
  while (first > 0 && start - first < MAX_LINK_ROWS) {
    const current = layout(first)?.text;
    if (!current || !/^\S/.test(current) || NEW_URL.test(current)) break;
    const previous = layout(first - 1)?.text;
    if (!previous || !/\S$/.test(previous)) break;
    first--;
    if (/\s/.test(previous) || NEW_URL.test(previous)) break;
  }
  for (let id = first; id < end; id++) {
    const initial = layout(id);
    if (!initial) continue;
    const parts = [{ row: id, layout: initial, offset: 0 }];
    let text = initial.text;
    while (parts.length < MAX_LINK_ROWS && text.length < MAX_LINK_LENGTH && URL_TAIL.test(text)) {
      const next = layout(id + 1);
      if (!next || !/^[^\s<>"'`]/.test(next.text) || NEW_URL.test(next.text)) break;
      id++;
      parts.push({ row: id, layout: next, offset: text.length });
      text += next.text;
    }
    for (const link of detectLinks(text)) {
      if (link.href.length > MAX_LINK_LENGTH) continue;
      const label = text.slice(link.start, link.end);
      for (const part of parts) {
        if (part.row < start || part.row >= end) continue;
        const from = Math.max(0, link.start - part.offset);
        const to = Math.min(part.layout.text.length, link.end - part.offset);
        if (to <= from) continue;
        const span = terminalTextRangeToCellSpan(part.layout, from, to);
        if (
          rows
            .get(part.row)
            ?.hyperlinks?.some(h => h.startCol < span.endCol && span.startCol < h.endCol)
        )
          continue;
        spans.push({ row: part.row, ...span, href: link.href, text: label });
      }
    }
  }
  return spans;
}

export function frameLinks(rows: TerminalRow[], cols: number) {
  if (!rows.length) return [];
  const indexed = new Map(rows.map(row => [row.index, row]));
  return terminalLinks(indexed, cols, rows[0].index, rows[rows.length - 1].index + 1);
}
