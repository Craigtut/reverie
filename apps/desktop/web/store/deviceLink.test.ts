import { RemoveDevice } from '../components/settings/links/RemoveDevice';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createPanel, type Send, type Snapshot } from '../components/settings/links/controller';
import { PairDialog } from '../components/settings/links/PairDialog';
import { DevicesPanel } from '../components/settings/DevicesPanel';
import { DeviceContext } from '../services/device';
import { DeviceList } from '../components/settings/links/LinkedDevices';

vi.mock('../hooks/usePeerState', () => ({
  usePeerState: () => ({ native: true, state: { linkStopped: true } }),
}));

vi.mock('../services/runtime', () => ({
  invoke: vi.fn(),
  appRuntimeMode: () => 'browser-fixture',
}));

const attempt = { phase: 'idle', saved: null, peerConfirmed: false } as const;
function status(
  phase: Snapshot['attempt']['phase'] = 'idle',
  operation: string | null = null,
): Snapshot {
  return {
    result: 'status',
    revision: [phase, operation].join('/'),
    grants: [],
    cleanupPending: false,
    uncertain: false,
    operation,
    attempt: { ...attempt, phase },
  };
}

const invitation = {
  result: 'invitation',
  operation: 'one',
  text: 'display-marker',
  qr: ['0'],
  expires: 1800000120,
} as const;
const review = {
  result: 'review',
  name: 'Studio',
  kind: 'desktop',
  decision: 'decision-marker',
  number: '000029',
  expires: 1800000120,
  access: 'Access description',
} as const;

function delayReply() {
  type Response = Awaited<ReturnType<Send>>;
  let resolve!: (result: Response) => void;
  const promise = new Promise<Response>(done => {
    resolve = done;
  });
  return { resolve, promise };
}

describe('Device link settings', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(1800000000000);
  });
  afterEach(() => vi.useRealTimers());

  it('I14 shows a stopped service instead of offering an ineffective retry', () => {
    const screen = renderToStaticMarkup(createElement(DevicesPanel));
    expect(screen).toContain('Restart Reverie');
    expect(screen).not.toContain('Try again');
  });

  it('waits for the installed device list before enabling pairing', async () => {
    const send = vi
      .fn<Send>()
      .mockResolvedValueOnce({ result: 'checking' })
      .mockResolvedValue(status());
    const panel = createPanel(send);
    const markup = () =>
      renderToStaticMarkup(createElement(DeviceList, { panel, view: panel.state.getState() }));
    const stop = panel.watch();
    await vi.advanceTimersByTimeAsync(1);
    expect(markup()).toContain('Checking devices');
    expect(markup()).not.toContain('Add a device');
    await vi.advanceTimersByTimeAsync(1000);
    expect(markup()).toContain('Add a device');
    stop();
  });

  it.each([
    ['macos', 'allow Reverie to use the local network'],
    ['windows', 'Leave public networks unchecked'],
  ])('shows %s network guidance before opening an invitation', (platform, wording) => {
    const send = vi.fn<Send>();
    const panel = createPanel(send);
    const screen = renderToStaticMarkup(
      createElement(
        DeviceContext.Provider,
        {
          value: {
            platform,
            role: 'owner',
            touch: false,
            voice: false,
            keepAwake: false,
            powerStatus: false,
            modifierTap: false,
            macWindowControls: false,
          },
        },
        createElement(PairDialog, {
          panel,
          view: panel.state.getState(),
          close: vi.fn(),
        }),
      ),
    );
    expect(screen).toContain(wording);
    expect(send).not.toHaveBeenCalled();
  });

  it('I3 I4 I7 drops the invitation on claim, keeps leading zeros and approves once', async () => {
    let snapshot = status();
    const send = vi.fn<Send>(async request => {
      if (request.action === 'host') {
        snapshot = status('open', 'one');
        return { ...invitation, qr: ['0'] };
      }
      if (request.action === 'review') return review;
      if (request.action === 'approve') {
        snapshot = status('approved', 'one');
        return { result: 'progress', attempt: snapshot.attempt };
      }
      return snapshot;
    });
    const panel = createPanel(send);
    const markup = () =>
      renderToStaticMarkup(createElement(DeviceList, { panel, view: panel.state.getState() }));
    const stop = panel.watch();
    await vi.advanceTimersByTimeAsync(1);
    await panel.run({ action: 'host' });
    expect(markup()).toContain('display-marker');
    snapshot = status('reviewing', 'one');
    await vi.advanceTimersByTimeAsync(500);
    expect(markup()).not.toContain('display-marker');
    expect(markup()).not.toContain('Numbers match');
    await panel.run({ action: 'review', operation: 'one' });
    const screen = markup();
    for (const label of ['Studio', '000 029', 'Access description', 'Decline'])
      expect(screen).toContain(label);
    expect(screen).not.toContain('decision-marker');
    const vote = { action: 'approve', decision: 'decision-marker' } as const;
    await panel.run({ ...vote, decision: 'old' });
    await Promise.all([panel.run(vote), panel.run(vote)]);
    await panel.run(vote);
    expect(send.mock.calls.filter(([req]) => req.action === 'approve')).toHaveLength(1);
    expect(markup()).not.toContain('000 029');
    expect(markup()).not.toContain('Device paired.');
    stop();
    expect(panel.state.getState().pending).toBeUndefined();
  });

  it('I7 keeps invitation and review material out of browser storage across panel restarts', async () => {
    const write = vi.fn();
    const openDatabase = vi.fn();
    const storage = { getItem: () => null, setItem: write };
    vi.stubGlobal('localStorage', storage);
    vi.stubGlobal('sessionStorage', storage);
    vi.stubGlobal('indexedDB', { open: openDatabase });
    try {
      let snapshot = status();
      const send: Send = async request => {
        if (request.action === 'host') {
          snapshot = status('open', 'one');
          return { ...invitation, qr: ['0'] };
        }
        if (request.action === 'review') return review;
        if (request.action === 'cancel') snapshot = status();
        return snapshot;
      };
      const panel = createPanel(send);
      const stop = panel.watch();
      await vi.advanceTimersByTimeAsync(1);
      await panel.run({ action: 'host' });
      expect(panel.state.getState().pending?.invitation?.text).toBe(invitation.text);
      snapshot = status('reviewing', 'one');
      await vi.advanceTimersByTimeAsync(500);
      await panel.run({ action: 'review', operation: 'one' });
      expect(panel.state.getState().pending?.review?.decision).toBe(review.decision);
      stop();
      const next = createPanel(send);
      const close = next.watch();
      await vi.advanceTimersByTimeAsync(1);
      expect(next.state.getState().pending).toBeUndefined();
      close();
      expect(write).not.toHaveBeenCalled();
      expect(openDatabase).not.toHaveBeenCalled();
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it('I3 I7 cancels a delayed host reply on unmount and discards the display', async () => {
    const delayed = delayReply();
    const send = vi.fn<Send>(async r => (r.action === 'host' ? delayed.promise : status()));
    const panel = createPanel(send);
    const stop = panel.watch();
    const started = panel.run({ action: 'host' });
    stop();
    delayed.resolve({ ...invitation, qr: ['0'] });
    await started;
    expect(send).toHaveBeenCalledWith({ action: 'cancel', operation: 'one' });
    expect(JSON.stringify(panel.state.getState())).not.toContain('display-marker');
  });

  it('I3 I4 I7 never shows an outdated review or a raw native failure', async () => {
    let snapshot = status('reviewing', 'one');
    const send = vi.fn<Send>(async request => {
      if (request.action === 'review') return review;
      if (request.action === 'cancel') throw new Error('failure-marker');
      return snapshot;
    });
    const panel = createPanel(send);
    const stop = panel.watch();
    await vi.advanceTimersByTimeAsync(1);
    await panel.run({ action: 'review', operation: 'one' });
    snapshot = status('reviewing', 'two');
    await vi.advanceTimersByTimeAsync(500);
    await panel.run({ action: 'approve', decision: 'decision-marker' });
    expect(send.mock.calls.some(([req]) => req.action === 'approve')).toBe(false);
    await panel.run({ action: 'cancel', operation: 'two' });
    expect(JSON.stringify(panel.state.getState())).not.toMatch(
      /failure-marker|decision-marker|000029/,
    );
    stop();
  });

  it('guides a reset viewer to the old computer entry without asking the viewer to host', async () => {
    const send = vi.fn<Send>(async request =>
      request.action === 'join' ? { result: 'started', operation: 'one' } : status('failed', 'one'),
    );
    const panel = createPanel(send, 'viewer');
    await panel.run({ action: 'join', invitation: invitation.text });
    const stop = panel.watch();
    await vi.advanceTimersByTimeAsync(1000);
    expect(panel.state.getState().message).toContain('Settings → Devices');
    expect(panel.state.getState().message).toMatch(/reset.*remove.*computer/i);
    expect(panel.state.getState().message).not.toContain('other device');
    stop();
  });

  it('suggests reversing the invitation only after checking both device lists', async () => {
    const send = vi.fn<Send>(async request =>
      request.action === 'join' ? { result: 'started', operation: 'one' } : status('failed', 'one'),
    );
    const panel = createPanel(send);
    await panel.run({ action: 'join', invitation: invitation.text });
    const stop = panel.watch();
    await vi.advanceTimersByTimeAsync(1000);
    expect(panel.state.getState().message).toMatch(/reset.*remove.*computer/i);
    expect(panel.state.getState().message).toMatch(/both screens.*neither saved.*other device/);
    expect(panel.state.getState().pending).toBeUndefined();
    stop();
  });

  it('I3 I7 preserves a live display across stale and failed polls, then clears it on expiry', async () => {
    const send = vi.fn<Send>(async request => {
      if (request.action === 'host') return { ...invitation, qr: ['0'] };
      return status();
    });
    const panel = createPanel(send);
    const stop = panel.watch();
    await vi.advanceTimersByTimeAsync(1);
    const before = panel.state.getState();
    await vi.advanceTimersByTimeAsync(500);
    expect(panel.state.getState()).toBe(before);
    await panel.run({ action: 'host' });
    expect(panel.state.getState().pending?.invitation?.text).toBe('display-marker');
    send.mockRejectedValueOnce(new Error()).mockResolvedValue(status('open', 'one'));
    await vi.advanceTimersByTimeAsync(1000);
    expect(panel.state.getState().pending?.invitation?.text).toBe('display-marker');
    await vi.advanceTimersByTimeAsync(120000);
    expect(panel.state.getState().pending?.invitation).toBeUndefined();
    stop();
  });

  it('I3 cancels a review even when the panel closes while it is loading', async () => {
    const delayed = delayReply();
    const send = vi.fn<Send>(async r =>
      r.action === 'review' ? delayed.promise : status('reviewing', 'one'),
    );
    const panel = createPanel(send);
    const stop = panel.watch();
    await vi.advanceTimersByTimeAsync(1);
    const request = panel.run({ action: 'review', operation: 'one' });
    stop();
    delayed.resolve(review);
    await request;
    expect(send).toHaveBeenCalledWith({ action: 'cancel', operation: 'one' });
    expect(panel.state.getState().pending).toBeUndefined();
  });

  it('I6 shows saved, incompatible, unfinished and suspended grants independently', () => {
    const panel = createPanel(async () => status());
    const snapshot = status();
    const base = {
      kind: 'desktop',
      connected: false,
      suspended: false,
      peerConfirmed: true,
      versionMismatch: false,
    } as const;
    snapshot.grants = [
      { ...base, name: 'Offline device', pairing: 'a' },
      { ...base, name: 'Other version', pairing: 'b', versionMismatch: true },
      { ...base, name: 'Incomplete', pairing: 'c', peerConfirmed: false },
      { ...base, name: 'Removed', pairing: 'd', suspended: true },
      { ...base, name: 'Active', pairing: 'e', connected: true },
    ];
    panel.state.setState({ snapshot });
    const screen = renderToStaticMarkup(
      createElement(DeviceList, { panel, view: panel.state.getState() }),
    );
    for (const label of [
      'Offline',
      'Online',
      'Different versions',
      'Unfinished pairing',
      'Remove Incomplete',
      'Access suspended',
      'Retry removal of Removed',
    ])
      expect(screen).toContain(label);
    const unknown = renderToStaticMarkup(
      createElement(DeviceList, {
        panel,
        view: { ...panel.state.getState(), snapshot: { ...snapshot, uncertain: true } },
      }),
    );
    expect(unknown).not.toContain('Retry removal of Removed');
    for (const uncertain of [false, true]) {
      const viewer = renderToStaticMarkup(
        createElement(RemoveDevice, { grant: snapshot.grants[3], panel, busy: false, uncertain }),
      );
      expect(viewer.includes('Retry removal of Removed')).toBe(!uncertain);
    }
  });
});
