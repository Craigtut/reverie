import { beforeEach, describe, expect, it, vi } from 'vitest';

import type { ShellSession } from '../domain';
import { attachTerminal, listTerminalSessions } from '../services/terminalApi';
import { useNavigationStore, useOverlayStore, useShellStore, useTerminalStore } from '../store';
import { createTerminalRecovery } from '../hooks/useTerminalRecovery';

vi.mock('../services/runtime', () => ({ listen: vi.fn() }));

vi.mock('../services/terminalApi', () => ({
  attachTerminal: vi.fn(),
  listTerminalSessions: vi.fn(),
}));

const active = { id: 'active', title: 'Foreground' } as ShellSession;
const background = { id: 'other', title: 'Background' } as ShellSession;
const run = { sessionId: active.id, terminalId: 't1', status: 'running' } as const;

function setup() {
  const activate = vi.fn(() => true);
  const subscribe = vi.fn(async () => ({ cleanup: vi.fn(), onFrame: 'channel' }));
  const detach = vi.fn((id: string) => {
    useTerminalStore.getState().setSessionTerminalBindings(current => {
      const next = { ...current };
      delete next[id];
      return next;
    });
  });
  const recovery = createTerminalRecovery({
    activate,
    subscribe,
    detach,
    resetView: vi.fn(),
    hasSubscription: () => true,
  });
  return { ...recovery, activate, subscribe, detach };
}

describe('terminal recovery', () => {
  beforeEach(() => {
    vi.resetAllMocks();
    useTerminalStore.setState({ sessionTerminalBindings: {} });
    useOverlayStore.setState({ toasts: [] });
    useNavigationStore.setState({
      selectedSessionId: active.id,
      surfaceMode: 'terminal',
      creationMode: null,
    });
    useShellStore.getState().setShell(shell => ({ ...shell, sessions: [active, background] }));
  });

  it('shares discovery between boot and tab open and reserves background runs without taking focus', async () => {
    vi.mocked(listTerminalSessions).mockResolvedValue([
      run,
      { sessionId: background.id, terminalId: 't2', status: 'starting' },
      { sessionId: null, terminalId: 'proof', status: 'running' },
      { ...run, terminalId: 'previous', status: 'exited' },
    ]);
    const { discover, activate, subscribe } = setup();
    const [live] = await Promise.all([discover(), discover()]);
    expect(listTerminalSessions).toHaveBeenCalledTimes(1);
    expect(live).toEqual(new Set([active.id, background.id]));
    expect(useTerminalStore.getState().sessionTerminalBindings).toEqual({
      active: { terminalId: 't1', inputArmed: false },
      other: { terminalId: 't2', inputArmed: false },
    });
    expect(activate).toHaveBeenCalledExactlyOnceWith(active);
    expect(attachTerminal).toHaveBeenCalledWith('t2', 'channel');
    await discover();
    expect(subscribe).toHaveBeenCalledTimes(2);
  });

  it('never grants a launch on failed attach or unavailable inventory, and allows resume on exit', async () => {
    vi.mocked(listTerminalSessions)
      .mockRejectedValueOnce(new Error('offline'))
      .mockResolvedValueOnce([run])
      .mockResolvedValueOnce([{ ...run, status: 'exited' }]);
    vi.mocked(attachTerminal).mockRejectedValueOnce(new Error('gone'));
    const { discover, detach } = setup();
    await expect(discover()).rejects.toThrow('offline');
    expect((await discover()).has(active.id)).toBe(true);
    expect(detach).toHaveBeenCalledWith(active.id);
    expect((await discover()).has(active.id)).toBe(false);
  });

  it('clears a missed exit only for the corresponding terminal', async () => {
    useTerminalStore.setState({
      sessionTerminalBindings: {
        active: { terminalId: 't1', inputArmed: true },
        other: { terminalId: 'replacement', inputArmed: true },
      },
    });
    vi.mocked(listTerminalSessions).mockResolvedValue([
      { ...run, status: 'exited' },
      { sessionId: background.id, terminalId: 'previous', status: 'failed' },
    ]);
    const { discover, detach } = setup();
    await discover();
    expect(detach).toHaveBeenCalledExactlyOnceWith(active.id);
    expect(useTerminalStore.getState().sessionTerminalBindings.other?.terminalId).toBe(
      'replacement',
    );
  });

  it.each([
    'new',
    't1',
  ])('keeps replacement binding %s on a late attachment rejection', async terminalId => {
    vi.mocked(listTerminalSessions).mockResolvedValue([run]);
    vi.mocked(attachTerminal).mockImplementation(async () => {
      useTerminalStore.setState({
        sessionTerminalBindings: { active: { terminalId, inputArmed: false } },
      });
      throw new Error('superseded');
    });
    const { discover, detach } = setup();
    await discover();
    expect(attachTerminal).toHaveBeenCalledOnce();
    expect(detach).not.toHaveBeenCalled();
  });
});
