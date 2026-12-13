import { describe, it, expect } from 'vitest';
import { asUrl, detectLinks, terminalLinks, isOpenableUrl, normalizeUrl } from './linkProvider';

describe('normalizeUrl', () => {
  it('promotes a bare www host to https', () => {
    expect(normalizeUrl('www.example.com')).toBe('https://www.example.com');
    expect(normalizeUrl('https://example.com')).toBe('https://example.com');
  });
});

describe('isOpenableUrl', () => {
  it('allowlists http/https only', () => {
    expect(isOpenableUrl('https://example.com')).toBe(true);
    expect(isOpenableUrl('http://example.com')).toBe(true);
    expect(isOpenableUrl('file:///etc/passwd')).toBe(false);
    expect(isOpenableUrl('javascript:alert(1)')).toBe(false);
  });
});

describe('asUrl', () => {
  it('returns the href when the whole string is one URL', () => {
    expect(asUrl('  https://example.com/path  ')).toBe('https://example.com/path');
    expect(asUrl('www.example.com')).toBe('https://www.example.com');
  });

  it('strips trailing sentence punctuation (matching detectLinks)', () => {
    expect(asUrl('https://example.com.')).toBe('https://example.com');
    expect(asUrl('https://example.com/path,')).toBe('https://example.com/path');
  });

  it('returns null for prose or multi-token text', () => {
    expect(asUrl('see https://example.com here')).toBeNull();
    expect(asUrl('hello')).toBeNull();
    expect(asUrl('')).toBeNull();
  });
});

describe('detectLinks', () => {
  it('finds a URL span with correct column bounds', () => {
    const text = 'go to https://example.com now';
    expect(detectLinks(text)).toEqual([{ start: 6, end: 25, href: 'https://example.com' }]);
  });

  it('strips trailing sentence punctuation', () => {
    expect(detectLinks('see https://example.com.')).toEqual([
      { start: 4, end: 23, href: 'https://example.com' },
    ]);
  });

  it('finds multiple links on a line', () => {
    const links = detectLinks('http://a.com and www.b.com');
    expect(links.map(l => l.href)).toEqual(['http://a.com', 'https://www.b.com']);
  });

  it('ignores non-url text', () => {
    expect(detectLinks('just some words')).toEqual([]);
  });
});

describe('terminalLinks', () => {
  function row(index: number, value: string) {
    return { index, cells: Array.from(value, (text, col) => ({ text, col })) };
  }

  it('opens the whole wrapped URL from any row, including a clipped viewport', () => {
    const href =
      'https://example.test/login?redirect=https%3A%2F%2Fexample.test%2Fcallback&state=ab-123_X';
    const parts = ('go ' + href + '.').match(/.{1,24}/g) ?? [];
    const rows = new Map(parts.map((part, i) => [i, row(i, part)]));
    const spans = terminalLinks(rows, 24, 0, parts.length);
    expect(spans.map(span => span.href)).toEqual(parts.map(() => href));
    expect(spans[0]).toMatchObject({ startCol: 3, endCol: 24 });
    expect(spans.at(-1)?.endCol).toBe((href.length + 3) % 24);
    expect(terminalLinks(rows, 24, 2, 3)).toEqual([spans[2]]);
  });

  it('respects blank columns, new addresses, and gaps in the history cache', () => {
    const full = 'https://example.test/a';
    const lines = [full, full, ' next', full.slice(0, -1), 'text', full];
    const rows = new Map(lines.map((line, i) => [i, row(i, line)]));
    rows.set(7, row(7, 'text'));
    expect(terminalLinks(rows, full.length, 0, 8).map(span => span.href)).toEqual([
      full,
      full,
      full.slice(0, -1),
      full,
    ]);
  });
});

it('uses OSC 8 web targets and never guesses a URL inside an explicit file link', () => {
  const cells = Array.from('Link https://example.com', (text, col) => ({ text, col }));
  const hyperlinks = [
    { startCol: 0, endCol: 4, href: 'https://example.org' },
    { startCol: 5, endCol: 24, href: 'file:///a.md' },
  ];
  expect(terminalLinks(new Map([[3, { index: 3, cells, hyperlinks }]]), 30, 3, 4)).toEqual([
    { row: 3, ...hyperlinks[0], text: 'Link', explicit: true },
  ]);
});
