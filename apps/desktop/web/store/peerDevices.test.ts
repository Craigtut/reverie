import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { DevicesPanel } from '../components/settings/DevicesPanel';
import { type PeerState, usePeerState } from '../hooks/usePeerState';
import { invoke } from '../services/runtime';
import { peerDevices, watchPeerDevices } from './peerDevices';

vi.mock('../hooks/usePeerState', () => ({ usePeerState: vi.fn() }));
vi.mock('../services/runtime', () => ({ appRuntimeMode: () => 'tauri', invoke: vi.fn() }));

const empty: PeerState = { viewerEpoch: 0, localName: 'Studio', devices: [] };

function render(state: Partial<PeerState> = {}) {
  const run = vi.fn();
  vi.mocked(usePeerState).mockReturnValue({
    native: true,
    state: { ...empty, ...state },
    busy: false,
    error: '',
    unavailable: false,
    run,
  });
  const markup = renderToStaticMarkup(createElement(DevicesPanel));
  expect(run).not.toHaveBeenCalled();
  return markup;
}

describe('Devices panel', () => {
  it('offers temporary inbound pairing and SSH setup without collecting credentials', () => {
    const markup = render();
    expect(markup).toContain('Studio');
    expect(markup).toContain('Pair this computer');
    expect(markup).toContain('5 minutes');
    expect(markup).toContain('SSH must already trust');
    expect(markup).toContain('Alias or user@host');
    expect(markup).toMatch(/macOS.*Windows/);
    expect(markup).not.toMatch(/password|invitation|Read only/i);
    expect(markup).toContain('type="submit" disabled');
  });

  it('requires confirmed key loss before offering a separate reset step', () => {
    const locked = render({ loadFailed: true, error: 'Credential store unavailable' });
    expect(locked).toContain('Try again');
    expect(locked).not.toMatch(/Reset pairings|Add a device|No devices paired/);
    const lost = render({ loadFailed: true, error: 'Key missing', resetToken: 'current' });
    expect(lost).toMatch(/Key missing.*Try again.*Reset pairings/);
    expect(lost).not.toMatch(/Remove all pairings|Pair this computer/);
    expect(render({ error: 'Listener unavailable' })).toContain('Pair this computer');
  });

  it('only offers approval for the current six-digit comparison', () => {
    for (const code of [undefined, '12345', '1234567', '12345a']) {
      expect(render({ pairing: { phase: 'confirm', code } })).not.toContain('Codes match');
    }
    const pairing = { phase: 'confirm', name: 'Air', code: '012345' } as const;
    const markup = render({ pairing });
    expect(markup).toContain('Air');
    expect(markup).toContain('012345');
    expect(markup).toContain('Codes match');
    expect(markup).toContain('run agents and change files');
    expect(markup).not.toMatch(/SSH destination|Session access|Read only/);
    const approved = render({ pairing: { ...pairing, phase: 'approved' } });
    expect(approved).toContain('012345');
    expect(approved).toContain('Waiting for confirmation');
    expect(approved).not.toContain('Codes match');
  });

  it('shows only management actions and offers retry only when offline', () => {
    const markup = render({
      devices: [
        {
          id: 'a',
          name: 'Air',
          phase: 'online',
          workspace: {
            machineId: 'a',
            projects: [{ id: 'p', name: 'Remote project' }],
            topics: [],
            sessions: [],
          },
        },
        { id: 'b', name: 'PC', phase: 'offline', error: 'Unreachable' },
        { id: 'c', name: 'Mini', phase: 'blocked' },
      ],
    });
    expect(markup).toMatch(/Air.*Online.*PC.*Offline.*Unreachable.*Mini.*Blocked/);
    expect(markup.match(/aria-label="Remove /g)).toHaveLength(3);
    expect(markup.match(/aria-label="Retry [^"]+"/g)).toEqual(['aria-label="Retry PC"']);
    expect(markup).not.toMatch(/Remove device|Disconnect|Remote project|New remote session/);
  });

  it('shows failed pairing separately from saved devices', () => {
    const markup = render({
      pairing: { phase: 'failed', error: 'Expired' },
      devices: [{ id: 'a', name: 'Air', phase: 'online' }],
    });
    expect(markup).toMatch(/Expired.*Dismiss.*Air.*Online/);
  });
});

describe('shared peer snapshots', () => {
  const ipc = vi.mocked(invoke);
  beforeEach(() => {
    vi.useFakeTimers();
    ipc.mockReset().mockResolvedValue(empty);
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('shares one poll through a StrictMode remount and stops after the last subscriber', async () => {
    watchPeerDevices()?.();
    const sidebar = watchPeerDevices();
    const settings = watchPeerDevices();
    await vi.advanceTimersByTimeAsync(0);
    expect(ipc).toHaveBeenCalledTimes(1);
    settings?.();
    const snapshot = peerDevices.getState();
    ipc.mockResolvedValueOnce({ ...empty, devices: [] });
    await vi.advanceTimersByTimeAsync(1000);
    expect(peerDevices.getState()).toBe(snapshot);
    expect(ipc).toHaveBeenCalledTimes(2);
    sidebar?.();
    await vi.advanceTimersByTimeAsync(2000);
    expect(ipc).toHaveBeenCalledTimes(2);
    expect(peerDevices.getState().state).toBeNull();
  });

  it('refreshes a missing-key confirmation after retry and clears it after reset', async () => {
    const lost = { ...empty, loadFailed: true, error: 'Key missing' };
    ipc.mockResolvedValueOnce({ ...lost, resetToken: 'old' });
    const stop = watchPeerDevices();
    await vi.advanceTimersByTimeAsync(0);
    const { run } = peerDevices.getState();
    ipc.mockResolvedValueOnce(undefined).mockResolvedValueOnce({ ...lost, resetToken: 'new' });
    await run({ command: 'peer_reload' });
    expect(peerDevices.getState().state?.resetToken).toBe('new');
    await run({ command: 'peer_reset_pairings', args: { token: 'new' } });
    expect(ipc).toHaveBeenCalledWith('peer_reset_pairings', { token: 'new' });
    expect(peerDevices.getState().state).toEqual(empty);
    stop?.();
  });

  it('serializes changes and discards snapshots from before a removal', async () => {
    let resolve!: (state: PeerState) => void;
    ipc.mockReturnValueOnce(
      new Promise<PeerState>(done => {
        resolve = done;
      }),
    );
    const stop = watchPeerDevices();
    await vi.advanceTimersByTimeAsync(0);
    const { run } = peerDevices.getState();
    const removed = run({ command: 'peer_remove', args: { id: 'a' } });
    expect(await run({ command: 'peer_retry', args: { id: 'a' } })).toBe(false);
    expect(await removed).toBe(true);
    resolve({ ...empty, devices: [{ id: 'a', name: 'Air', phase: 'online' }] });
    await vi.advanceTimersByTimeAsync(1000);
    expect(peerDevices.getState().state).toEqual(empty);
    expect(ipc.mock.calls.map(([name]) => name)).toEqual([
      'peer_state',
      'peer_remove',
      'peer_state',
      'peer_state',
    ]);
    stop?.();
  });

  it('clears stale data on read failure and recovers on the next poll', async () => {
    const stop = watchPeerDevices();
    await vi.advanceTimersByTimeAsync(0);
    ipc.mockRejectedValueOnce(new Error('read failed'));
    await vi.advanceTimersByTimeAsync(1000);
    expect(peerDevices.getState()).toMatchObject({ state: null, unavailable: true });
    await vi.advanceTimersByTimeAsync(1000);
    expect(peerDevices.getState()).toMatchObject({ state: empty, unavailable: false });
    stop?.();
  });
});
