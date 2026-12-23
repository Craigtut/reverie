import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { DevicesPanel } from '../components/settings/DevicesPanel';
import { type PeerState, usePeerState } from '../hooks/usePeerState';
import { invoke } from '../services/runtime';
import { markPeerViewed, peerViews } from './peerViews';
import { peerDevices, watchPeerDevices, viewerRemoved } from './peerDevices';

vi.mock('../hooks/usePeerState', () => ({ usePeerState: vi.fn() }));
vi.mock('../services/runtime', () => ({
  appRuntimeMode: () => 'tauri',
  invoke: vi.fn(),
}));

const empty: PeerState = { viewerEpoch: 0, localName: 'Studio', devices: [] };

function render(state: Partial<PeerState> = {}, error = '') {
  const run = vi.fn();
  vi.mocked(usePeerState).mockReturnValue({
    native: true,
    state: { ...empty, ...state },
    busy: false,
    error,
    unavailable: false,
    run,
  });
  const markup = renderToStaticMarkup(createElement(DevicesPanel));
  expect(run).not.toHaveBeenCalled();
  return markup;
}

describe('Devices panel', () => {
  it('keeps the direct network error visible after retry', () => {
    const panel = render(
      { loadFailed: true, error: 'Check local network access.' },
      'Check the credential store.',
    );
    expect(panel).toContain('Check local network access.');
    expect(panel).not.toMatch(/credential store|Add a device|Reset pairings/);
  });

  it('requires confirmed key loss before offering a separate reset step', () => {
    const locked = render({
      loadFailed: true,
      error: 'Credential store unavailable',
    });
    expect(locked).toContain('Try again');
    expect(locked).not.toMatch(/Reset pairings|Add a device|No devices paired/);
    const lost = render({
      loadFailed: true,
      error: 'Key missing',
      resetToken: 'current',
    });
    expect(lost).toMatch(/Key missing.*Try again.*Reset pairings/);
    expect(lost).not.toMatch(/Remove all pairings|Pair this computer/);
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

  it('keeps startup distinct from unpaired and shows discovery until the next snapshot', async () => {
    const offline = {
      ...empty,
      discovering: true,
      devices: [{ id: 'a', name: 'A', phase: 'offline' }],
    };
    ipc.mockResolvedValueOnce({ ...empty, checking: true }).mockResolvedValue(offline);
    const stop = watchPeerDevices();
    await vi.advanceTimersByTimeAsync(0);
    expect(peerDevices.getState().state).toBeNull();
    await vi.advanceTimersByTimeAsync(250);
    expect(peerDevices.getState().state?.devices[0].searching).toBe(true);
    await vi.advanceTimersByTimeAsync(1000);
    expect(peerDevices.getState().state?.devices[0].searching).toBeFalsy();
    stop?.();
  });

  it('attaches names only to waiting roster entries and replaces them on reconnect', async () => {
    const preview = { savedAt: 100, projects: [], topics: [], sessions: [] };
    const previews = { a: preview, b: preview, c: preview, d: preview, removed: preview };
    ipc
      .mockResolvedValueOnce({
        ...empty,
        previews,
        devices: [
          { id: 'a', phase: 'connecting' },
          { id: 'b', phase: 'blocked' },
          { id: 'c', phase: 'incompatible' },
          { id: 'd', phase: 'offline' },
        ],
      })
      .mockResolvedValueOnce({
        ...empty,
        previews,
        devices: [{ id: 'a', phase: 'online', workspace: { sessions: [] } }],
      });
    const stop = watchPeerDevices();
    await vi.advanceTimersByTimeAsync(0);
    expect(peerDevices.getState().state?.devices.map(d => d.preview)).toEqual([
      preview,
      undefined,
      undefined,
      preview,
    ]);
    await vi.advanceTimersByTimeAsync(1000);
    expect(peerDevices.getState().state?.devices).toEqual([
      { id: 'a', phase: 'online', workspace: { sessions: [] } },
    ]);
    stop?.();
  });

  it('keeps the last computer blocked without a preview during unconfirmed removal', async () => {
    const blocked = { ...empty, devices: [{ id: 'a', name: 'One', phase: 'blocked' }] };
    ipc
      .mockResolvedValueOnce({
        ...empty,
        devices: [{ id: 'a', name: 'One', phase: 'offline' }],
        previews: { a: { savedAt: 100, projects: [], topics: [], sessions: [] } },
      })
      .mockResolvedValue(blocked);
    const stop = watchPeerDevices();
    await vi.advanceTimersByTimeAsync(0);
    expect(peerDevices.getState().state?.devices[0].preview).toBeDefined();
    viewerRemoved('a', false);
    expect(peerDevices.getState().state).toEqual(blocked);
    await vi.advanceTimersByTimeAsync(0);
    expect(peerDevices.getState().state).toEqual(blocked);
    stop?.();
  });

  it('discards a late preview reply and the removed pairing’s read markers', async () => {
    const first = {
      ...empty,
      devices: [
        { id: 'a', name: 'One', phase: 'offline' },
        { id: 'b', name: 'Two', phase: 'offline' },
      ],
    };
    let finish!: (value: unknown) => void;
    ipc
      .mockResolvedValueOnce(first)
      .mockReturnValueOnce(
        new Promise(done => {
          finish = done;
        }),
      )
      .mockResolvedValue({ ...empty, devices: first.devices.slice(1) });
    const stop = watchPeerDevices();
    await vi.advanceTimersByTimeAsync(0);
    markPeerViewed('a', 's', 100);
    markPeerViewed('b', 's', 200);
    await vi.advanceTimersByTimeAsync(1000);
    viewerRemoved('a', true);
    finish(first);
    await vi.advanceTimersByTimeAsync(0);
    expect(peerDevices.getState().state?.devices).toEqual(first.devices.slice(1));
    expect([...peerViews.getState().values()]).toEqual([200]);
    peerViews.setState(new Map(), true);
    stop?.();
  });

  it('restarts a stalled poll on return and ignores a late pre-sleep snapshot', async () => {
    const page = Object.assign(new EventTarget(), { visibilityState: 'hidden' });
    vi.stubGlobal('document', page);
    let finish!: (state: PeerState) => void;
    ipc.mockReturnValueOnce(
      new Promise<PeerState>(done => {
        finish = done;
      }),
    );
    const stop = watchPeerDevices();
    try {
      await vi.advanceTimersByTimeAsync(0);
      page.dispatchEvent(new Event('visibilitychange'));
      expect(ipc).toHaveBeenCalledTimes(1);
      page.visibilityState = 'visible';
      page.dispatchEvent(new Event('visibilitychange'));
      await vi.advanceTimersByTimeAsync(0);
      expect(peerDevices.getState().state).toEqual(empty);
      finish({ ...empty, viewerEpoch: 99 });
      await vi.advanceTimersByTimeAsync(1000);
      expect(peerDevices.getState().state).toEqual(empty);
      expect(ipc).toHaveBeenCalledTimes(3);
    } finally {
      stop?.();
      vi.unstubAllGlobals();
    }
  });

  it('finishes a completed retry on the replacement read without replaying it', async () => {
    const page = Object.assign(new EventTarget(), { visibilityState: 'visible' });
    vi.stubGlobal('document', page);
    const stop = watchPeerDevices();
    try {
      await vi.advanceTimersByTimeAsync(0);
      ipc.mockResolvedValueOnce(undefined).mockReturnValueOnce(new Promise(() => {}));
      const retry = { command: 'peer_retry', args: { id: 'a' } } as const;
      const first = peerDevices.getState().run(retry);
      await vi.advanceTimersByTimeAsync(0);
      expect(peerDevices.getState().busy).toBe(true);
      page.dispatchEvent(new Event('visibilitychange'));
      await vi.advanceTimersByTimeAsync(0);
      expect(peerDevices.getState().busy).toBe(false);
      expect(await first).toBe(true);
      expect(ipc.mock.calls.map(([name]) => name)).toEqual([
        'peer_state',
        'peer_retry',
        'peer_state',
        'peer_state',
      ]);
      expect(await peerDevices.getState().run(retry)).toBe(true);
    } finally {
      stop?.();
      vi.unstubAllGlobals();
    }
  });

  it('keeps polling after a synchronous remount during a command refresh', async () => {
    const stop = watchPeerDevices();
    await vi.advanceTimersByTimeAsync(0);
    ipc.mockResolvedValueOnce(undefined).mockReturnValueOnce(new Promise(() => {}));
    const retry = peerDevices.getState().run({ command: 'peer_retry', args: { id: 'a' } });
    await vi.advanceTimersByTimeAsync(0);
    stop?.();
    const remounted = watchPeerDevices();
    await vi.advanceTimersByTimeAsync(0);
    expect(await retry).toBe(true);
    expect(peerDevices.getState()).toMatchObject({ state: empty, busy: false });
    remounted?.();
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

  it('serializes changes and discards snapshots from before a retry', async () => {
    let resolve!: (state: PeerState) => void;
    ipc.mockReturnValueOnce(
      new Promise<PeerState>(done => {
        resolve = done;
      }),
    );
    const stop = watchPeerDevices();
    await vi.advanceTimersByTimeAsync(0);
    const { run } = peerDevices.getState();
    const retried = run({ command: 'peer_retry', args: { id: 'a' } });
    expect(await run({ command: 'peer_retry', args: { id: 'a' } })).toBe(false);
    expect(await retried).toBe(true);
    resolve({ ...empty, devices: [{ id: 'a', name: 'Air', phase: 'online' }] });
    await vi.advanceTimersByTimeAsync(1000);
    expect(peerDevices.getState().state).toEqual(empty);
    expect(ipc.mock.calls.map(([name]) => name)).toEqual([
      'peer_state',
      'peer_retry',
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
    expect(peerDevices.getState()).toMatchObject({
      state: null,
      unavailable: true,
    });
    await vi.advanceTimersByTimeAsync(1000);
    expect(peerDevices.getState()).toMatchObject({
      state: empty,
      unavailable: false,
    });
    stop?.();
  });
});
