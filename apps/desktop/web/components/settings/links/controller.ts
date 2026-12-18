import { createStore } from 'zustand/vanilla';

type Kind = 'phone' | 'desktop';

export interface Grant {
  pairing: string;
  name: string;
  kind: Kind;
  connected: boolean;
  versionMismatch: boolean;
  suspended: boolean;
  peerConfirmed: boolean;
}

type Phase =
  | 'idle'
  | 'open'
  | 'claimed'
  | 'reviewing'
  | 'approved'
  | 'saving'
  | 'writing'
  | 'saved'
  | 'done'
  | 'uncertain'
  | 'expired'
  | 'cancelled'
  | 'failed';
type Progress = { phase: Phase; saved: string | null; peerConfirmed: boolean };
export type Snapshot = {
  result: 'status';
  revision: string;
  grants: Grant[];
  uncertain: boolean;
  cleanupPending: boolean;
  operation: string | null;
  attempt: Progress;
};
type Invitation = {
  result: 'invitation';
  operation: string;
  text: string;
  qr: string[];
  expires: number;
};
type Review = {
  result: 'review';
  decision: string;
  kind: Kind;
  name: string;
  number: string;
  access: string;
  expires: number;
};
type Reply =
  | { result: 'checking' }
  | Snapshot
  | Invitation
  | Review
  | { result: 'started'; operation: string }
  | { result: 'refreshed' }
  | { result: 'progress'; attempt: Progress }
  | {
      result: 'removed';
      durable: 'committed' | 'failed' | 'unknown';
      cleanupComplete: boolean;
    };

export function removalWarning(result: Extract<Reply, { result: 'removed' }>) {
  if (result.durable === 'failed')
    return 'Access is suspended. Retry removal before restarting or the device may regain access.';
  if (result.durable === 'unknown')
    return 'Access is suspended. Removal is unconfirmed and the device may return after restart.';
  if (!result.cleanupComplete) return 'Access revoked. Local cleanup is still pending.';
}

export type Request =
  | { action: 'status' }
  | { action: 'host' }
  | { action: 'join'; invitation: string }
  | { action: 'review' | 'cancel'; operation: string }
  | { action: 'approve' | 'decline'; decision: string }
  | { action: 'remove'; pairing: string };

export type Send = (request: Request) => Promise<Reply>;

type Pending = {
  operation: string;
  phase: Phase;
  invitation?: Invitation;
  review?: Review;
};

export interface Display {
  snapshot?: Snapshot;
  pending?: Pending;
  busy: boolean;
  unavailable: boolean;
  message?: string;
  /** Counts route refreshes: a join that updated a paired device's addresses
   * instead of starting an attempt. */
  refreshed: number;
}

type PanelRole = 'owner' | 'viewer';

function outcome(progress: Progress, role: PanelRole) {
  if (progress.phase === 'uncertain')
    return 'The save could not be confirmed. Check saved devices before trying again.';
  if (progress.saved)
    return progress.peerConfirmed
      ? 'Device paired.'
      : 'Saved here. Pairing on the other device is unconfirmed.';
  if (progress.phase === 'expired')
    return 'The invitation expired. Start again with a new invitation.';
  if (progress.phase === 'failed') {
    if (role === 'viewer')
      return 'Pairing stopped. If you reset this device, remove its old entry in Settings → Devices on the computer. Then show a new invitation on the computer and try again.';
    return 'Pairing stopped. Check saved devices on both screens. After a reset, remove the old entry on the other computer. If neither saved the pairing and both are computers, try showing a new invitation on the other device.';
  }
  return undefined;
}

function finished(phase: Phase) {
  return ['done', 'cancelled', 'expired', 'failed', 'uncertain', 'idle'].includes(phase);
}

// One instance per open Settings panel. No persistence, event bus or global
// store. Never save pasted text, raw Tauri errors or a previous decision.
export function createPanel(send: Send, role: PanelRole = 'owner') {
  const state = createStore<Display>(() => ({
    busy: false,
    unavailable: false,
    refreshed: 0,
  }));
  const { getState: read, setState: update } = state;
  let generation = 0;
  let reading = false;

  async function refresh() {
    if (read().busy || reading) return;
    const current = generation;
    reading = true;
    try {
      const result = await send({ action: 'status' });
      if (current !== generation || result.result !== 'status') return;
      const { snapshot, pending: previous, unavailable } = read();
      // A poll can still see the revision from before a host command.
      // The invitation exists only in the explicit command reply.
      if (snapshot?.revision === result.revision) {
        if (unavailable) update({ unavailable: false });
        return;
      }
      const { attempt, operation } = result;
      const same = operation === previous?.operation;
      const active = operation && !finished(attempt.phase);
      const pending = active
        ? {
            operation,
            phase: attempt.phase,
            invitation: same && attempt.phase === 'open' ? previous?.invitation : undefined,
            review: same && attempt.phase === 'reviewing' ? previous?.review : undefined,
          }
        : undefined;
      update({
        pending,
        snapshot: result,
        unavailable: false,
        message: previous && same && !active ? outcome(attempt, role) : read().message,
      });
    } catch {
      if (current === generation) {
        const pending = read().pending;
        update({ unavailable: true, pending: pending && { ...pending, review: undefined } });
      }
    } finally {
      reading = false;
    }
  }

  function cancelAbandoned(operation: string) {
    void send({ action: 'cancel', operation }).catch(() => {});
  }

  async function run(request: Exclude<Request, { action: 'status' }>) {
    const { pending, busy } = read();
    if (busy) return;
    if (
      'decision' in request &&
      (pending?.review?.decision !== request.decision ||
        pending.review.expires * 1000 <= Date.now())
    )
      return;
    if ('operation' in request && pending?.operation !== request.operation) return;
    if (pending && (request.action === 'host' || request.action === 'join')) return;
    const current = ++generation;
    update({ busy: true, message: undefined });
    try {
      const result = await send(request);
      if (current !== generation) {
        if (result.result === 'invitation' || result.result === 'started')
          cancelAbandoned(result.operation);
        return;
      }
      switch (result.result) {
        case 'invitation':
        case 'started':
          update({
            pending: {
              operation: result.operation,
              phase: 'open',
              invitation: result.result === 'invitation' ? result : undefined,
            },
          });
          break;
        case 'review':
          if (pending && /^\d{6}$/.test(result.number) && result.expires * 1000 > Date.now()) {
            update({
              pending: {
                operation: pending.operation,
                phase: 'reviewing',
                review: result,
              },
            });
          } else
            update({
              message: 'This comparison is no longer available. Cancel and start again.',
            });
          break;
        case 'progress':
          update({
            pending:
              pending && !finished(result.attempt.phase)
                ? { operation: pending.operation, phase: result.attempt.phase }
                : undefined,
            message: outcome(result.attempt, role),
          });
          break;
        case 'refreshed':
          update({
            message: 'Connection details refreshed for a paired device.',
            refreshed: read().refreshed + 1,
          });
          break;
        case 'removed':
          update({ message: removalWarning(result) ?? 'Device removed.' });
          break;
      }
      return true;
    } catch {
      if (current === generation)
        update({
          message: 'Could not confirm the result. Check device status before trying again.',
          pending: pending && {
            operation: pending.operation,
            phase: pending.phase,
          },
        });
      return false;
    } finally {
      if (current !== generation && request.action === 'review') cancelAbandoned(request.operation);
      if (current === generation) {
        update({ busy: false });
        void refresh();
      }
    }
  }

  function watch() {
    const timer = setInterval(() => {
      const pending = read().pending;
      const display = pending?.invitation ?? pending?.review;
      if (pending && display && display.expires * 1000 <= Date.now()) {
        update({
          pending: { operation: pending.operation, phase: pending.phase },
          message: 'This invitation expired.',
        });
      }
      void refresh();
    }, 500);
    void refresh();
    return () => {
      clearInterval(timer);
      generation++;
      const { pending, busy } = read();
      if (pending && !busy && ['open', 'claimed', 'reviewing'].includes(pending.phase)) {
        cancelAbandoned(pending.operation);
      }
      update({ busy: false, unavailable: false, refreshed: read().refreshed }, true);
    };
  }

  // Clears a finished action's message, such as when the pairing dialog opens.
  function dismiss() {
    update({ message: undefined });
  }

  return { state, watch, run, dismiss };
}

export type Panel = ReturnType<typeof createPanel>;
