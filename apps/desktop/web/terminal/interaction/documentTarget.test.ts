import { describe, expect, it, vi } from 'vitest';
import type { TerminalRow } from '../../terminalTypes';
import { documentAt } from './documentTarget';
import { createDocumentGestures } from './documentGestures';
import type { MenuModel } from './types';

function row(text: string, index = 0): TerminalRow {
  return { index, cells: Array.from(text, (text, col) => ({ text, col })) };
}

describe('local document hit testing', () => {
  it.each([
    ['see ./foo.md:42:3.', 6, './foo.md:42:3'],
    ['see (~/notes/a.md).', 12, '~/notes/a.md'],
    ['"/tmp/my guide.md"', 9, '/tmp/my guide.md'],
    ['[guide](docs/test.md)', 11, 'docs/test.md'],
    ['check AGENTS.md', 7, 'AGENTS.md'],
    ['ordinary prose', 5, undefined],
    ['https://example.com', 7, undefined],
    ['one.md    two.md', 8, undefined],
  ])('resolves %s', (s, col, expected) => {
    const r = row(s);
    expect(
      documentAt({ row: 0, col }, 50, id => (id === 0 ? r : undefined), 's', false)?.href,
    ).toBe(expected);
  });
  it('uses cell widths and matches either half of a wrapped path', () => {
    const rows = [row('test docs/'), row('readme.md', 1)];
    for (const cell of [
      { row: 0, col: 6 },
      { row: 1, col: 3 },
    ]) {
      expect(documentAt(cell, 10, id => rows[id], 's', false)?.href).toBe('docs/readme.md');
    }
    const wide = row('文 a.md');
    wide.cells[0].width = 2;
    for (const c of wide.cells.slice(1)) c.col++;
    expect(documentAt({ row: 0, col: 6 }, 20, () => wide, 's', false)).toMatchObject({
      startCol: 3,
      endCol: 7,
      href: 'a.md',
    });
  });
  it('uses the full underlined label only for Codex, with OSC 8 taking precedence', () => {
    const r = row('   Table guide    Details');
    for (const c of r.cells.slice(3, 14)) c.style = { underline: 'single' };
    const hit = (codex: boolean) => documentAt({ row: 0, col: 9 }, 28, () => r, 's', codex);
    expect(hit(false)).toBeNull();
    expect(hit(true)?.target).toEqual({ kind: 'label', text: 'Table guide' });
    r.hyperlinks = [{ startCol: 3, endCol: 14, href: 'file:///tmp/guide.md' }];
    expect(hit(true)?.target).toEqual({ kind: 'uri', text: 'file:///tmp/guide.md' });
    r.hyperlinks[0].href = 'javascript:alert(1)';
    expect(hit(true)).toBeNull();
  });
});

function gestures(paths: string[]) {
  let sessionId = 'local';
  const menu = vi.fn<(model: MenuModel) => void>();
  const open = vi.fn(async (_path: string) => {});
  const preview = vi.fn();
  const resolve = vi.fn(async () => paths);
  const controller = {
    getDocumentSessionId: () => sessionId,
    getSurface: () => ({
      cols: 40,
      rows: 1,
      cellWidth: 9,
      cellHeight: 18,
      fontFamily: 'mono',
      fontSize: 14,
      baseline: 14,
    }),
    getDocumentRow: (id: number) => (id === 0 ? row('guide.md') : undefined),
  };
  const docs = createDocumentGestures({
    controller,
    session: () => ({ id: sessionId, agentKind: 'codex_cli' }),
    menu,
    open,
    resolve,
    notice: vi.fn(),
    preview,
  });
  const hit = docs.hit({ row: 0, col: 2 });
  if (!hit) throw new Error('missing document');
  return {
    docs,
    hit,
    menu,
    open,
    preview,
    resolve,
    switchSession() {
      sessionId = 'other';
    },
  };
}

describe('file activation', () => {
  it('waits for a choice on duplicate labels', async () => {
    const { docs, hit, menu, open } = gestures(['/a.md', '/b.md']);
    await docs.activate(hit, { clientX: 3, clientY: 5 });
    expect(open).not.toHaveBeenCalled();
    menu.mock.calls[0][0].items[1].onInvoke();
    expect(open).toHaveBeenCalledWith('/b.md');
  });
  it('discards a result after switching sessions', async () => {
    const { docs, hit, open, switchSession } = gestures(['/a.md']);
    const pending = docs.activate(hit, { clientX: 3, clientY: 5 });
    switchSession();
    await pending;
    expect(open).not.toHaveBeenCalled();
  });
  it('debounces hover, previews the path and only opens on click', async () => {
    vi.useFakeTimers();
    try {
      const { docs, hit, open, preview, resolve } = gestures(['/guide.md']);
      docs.hover(hit);
      docs.hover({ ...hit });
      await vi.advanceTimersByTimeAsync(120);
      expect(resolve).toHaveBeenCalledTimes(1);
      expect(preview).toHaveBeenLastCalledWith('/guide.md');
      expect(open).not.toHaveBeenCalled();
      docs.hover(null);
      expect(preview).toHaveBeenLastCalledWith(null);
      await docs.activate(hit, { clientX: 3, clientY: 5 });
      expect(open).toHaveBeenCalledWith('/guide.md');
    } finally {
      vi.useRealTimers();
    }
  });
});
