import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createPanel, removalWarning, type Request, type Send } from './controller';

type Reply = Awaited<ReturnType<Send>>;

function status(revision: string, phase: string): Reply {
  return {
    result: 'status',
    revision,
    grants: [],
    uncertain: false,
    cleanupPending: false,
    operation: 'op',
    attempt: { phase, saved: null, peerConfirmed: false },
  } as Reply;
}

const review: Reply = {
  result: 'review',
  decision: 'd1',
  kind: 'desktop',
  name: 'Studio',
  number: '012345',
  access: 'access',
  expires: Date.now() / 1000 + 60,
};

// A scripted backend: each status poll takes the next scripted status, or an
// error when the script says so; every other action answers from `replies`.
function backend(replies: Partial<Record<Request['action'], Reply>>) {
  const polls: (Reply | Error)[] = [];
  const send = vi.fn(async (request: Request) => {
    if (request.action === 'status') {
      // The last scripted status repeats.
      const next = polls.length > 1 ? polls.shift() : polls[0];
      if (next instanceof Error || !next) throw next ?? new Error('no status');
      return next;
    }
    const reply = replies[request.action];
    if (!reply) throw new Error(`unexpected ${request.action}`);
    return reply;
  });
  return { send, polls };
}

async function settle() {
  await vi.advanceTimersByTimeAsync(0);
}

describe('pairing controller', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('counts a route refresh instead of starting an attempt', async () => {
    const { send, polls } = backend({ join: { result: 'refreshed' } });
    polls.push(status('1', 'idle'));
    const panel = createPanel(send);
    expect(await panel.run({ action: 'join', invitation: 'x' })).toBe(true);
    const view = panel.state.getState();
    expect(view.refreshed).toBe(1);
    expect(view.pending).toBeUndefined();
  });

  it('lets the same attempt ask for its code again after a failed status check', async () => {
    const { send, polls } = backend({
      join: { result: 'started', operation: 'op' },
      review,
    });
    polls.push(status('1', 'reviewing'));
    const panel = createPanel(send);
    await panel.run({ action: 'join', invitation: 'x' });
    await settle();
    await panel.run({ action: 'review', operation: 'op' });
    expect(panel.state.getState().pending?.review?.number).toBe('012345');

    // One failed poll drops the code and marks the status unavailable.
    polls.unshift(new Error('offline'));
    const stop = panel.watch();
    await settle();
    expect(panel.state.getState().unavailable).toBe(true);
    expect(panel.state.getState().pending?.review).toBeUndefined();

    // Recovery at the same revision clears the flag but not the missing code.
    await vi.advanceTimersByTimeAsync(500);
    expect(panel.state.getState().unavailable).toBe(false);
    expect(panel.state.getState().pending?.review).toBeUndefined();

    // Asking again for the same attempt is allowed and restores it.
    await panel.run({ action: 'review', operation: 'op' });
    expect(panel.state.getState().pending?.review?.decision).toBe('d1');
    stop();
  });

  it('keeps the refresh count when the panel stops watching', async () => {
    const { send, polls } = backend({ join: { result: 'refreshed' } });
    polls.push(status('1', 'idle'));
    const panel = createPanel(send);
    const stop = panel.watch();
    await panel.run({ action: 'join', invitation: 'x' });
    stop();
    expect(panel.state.getState().refreshed).toBe(1);
  });
});

describe('viewer removal warnings', () => {
  it('warns about suspended access and unfinished cleanup even when Settings closes', () => {
    const reply = { result: 'removed', durable: 'committed', cleanupComplete: true } as const;
    expect(removalWarning(reply)).toBeUndefined();
    expect(removalWarning({ ...reply, cleanupComplete: false })).toContain('cleanup');
    expect(removalWarning({ ...reply, durable: 'failed' })).toContain('regain access');
    expect(removalWarning({ ...reply, durable: 'unknown' })).toContain('restart');
  });
});
