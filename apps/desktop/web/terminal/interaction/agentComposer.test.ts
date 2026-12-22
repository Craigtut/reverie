import { describe, expect, it } from 'vitest';
import type { TerminalRow } from '../../terminalTypes';
import { hitsAgentComposer } from './agentComposer';

const cols = 32;
function layout(lines: string[], shaded = false): TerminalRow[] {
  return lines.map((line, index) => ({
    index: 50 + index,
    cells: Array.from(
      shaded && index > 0 && index < lines.length - 1 ? line.padEnd(cols) : line,
      (ch, col) => ({
        col,
        text: ch === '▏' ? ' ' : ch,
        style: { inverse: ch === '▏' },
        bg: shaded && index > 0 && index < lines.length - 1 ? '#181818' : undefined,
      }),
    ),
  }));
}

function targets(agent: string, rows: TerminalRow[], caret?: number) {
  const cursor = { visible: caret !== undefined, row: caret, col: 2 };
  return rows.map(({ index }) =>
    hitsAgentComposer(agent, { cols, rows, cursor }, { row: index, col: cols - 1 }),
  );
}

describe('mobile agent composers', () => {
  const line = '─'.repeat(cols);
  it.each([
    ['Claude Code', '❯ '],
    ['Cortex Code', ''],
  ])('recognizes the full %s draft and excludes controls', (agent, prefix) => {
    const rows = layout(['output', line, `${prefix}some text`, 'wrapped▏', line, 'status']);
    expect(targets(agent, rows)).toEqual([false, true, true, true, true, false]);
    expect(targets(agent, layout([line, `${prefix}▏`, line]))).toEqual([true, true, true]);
    expect(targets(agent, layout([line, `${prefix}choice`, line]))).not.toContain(true);
    expect(
      targets(agent, layout([line, `${prefix}▏`, line, ...Array(8).fill('output')])),
    ).not.toContain(true);
    expect(targets(agent, rows, 55)).not.toContain(true);
  });
  it('requires the Claude marker and ignores arbitrary TUIs', () => {
    const rows = layout([line, 'Save? ▏', line]);
    expect(targets('Claude Code', rows)).not.toContain(true);
    expect(targets('Other', rows)).not.toContain(true);
  });
  it('includes Codex padding and wrapped rows only around a live prompt', () => {
    const rows = layout(['output', '', '› Ask Codex', 'wrapped', '', 'status'], true);
    expect(targets('Codex CLI', rows, 53)).toEqual([false, true, true, true, true, false]);
    expect(targets('Codex CLI', rows)).not.toContain(true);
    expect(targets('Codex CLI', rows, 55)).not.toContain(true);
    expect(targets('Codex CLI', layout(['output', '› menu', 'status']), 51)).not.toContain(true);
    expect(targets('Codex CLI', layout(['output', 'choice', 'status'], true), 51)).not.toContain(
      true,
    );
  });
});
