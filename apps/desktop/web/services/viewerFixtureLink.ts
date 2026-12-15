import type { PeerDevice } from '../store/peerDevices';

// The pairing half of the viewer fixture: answers `device_link_action` the way
// the native controller does on the joining side, so the phone's pairing flow
// runs end to end in the browser harness. Any pasted text joins. "expired"
// lets the invitation lapse, and "unreachable" never finds the computer.

type Phase =
  | 'idle'
  | 'open'
  | 'claimed'
  | 'reviewing'
  | 'approved'
  | 'saving'
  | 'done'
  | 'expired'
  | 'cancelled'
  | 'failed';

type Grant = {
  pairing: string;
  name: string;
  kind: 'desktop';
  connected: boolean;
  versionMismatch: boolean;
  suspended: boolean;
  peerConfirmed: boolean;
};

type Request =
  | { action: 'status' | 'host' }
  | { action: 'join'; invitation: string }
  | { action: 'review' | 'cancel'; operation: string }
  | { action: 'approve' | 'decline'; decision: string }
  | { action: 'remove'; pairing: string };

export interface FixtureDevices {
  list(): PeerDevice[];
  add(): PeerDevice | undefined;
  remove(id: string): void;
}

const seconds = () => Math.floor(Date.now() / 1000);

export function createFixtureLink(devices: FixtureDevices) {
  let revision = 0;
  let operation: string | null = null;
  let phase: Phase = 'idle';
  let saved: string | null = null;
  let decision: string | null = null;
  let timers: ReturnType<typeof setTimeout>[] = [];

  const set = (next: Phase) => {
    phase = next;
    revision++;
  };
  const later = (ms: number, step: () => void) => {
    timers.push(setTimeout(step, ms));
  };
  const stop = () => {
    for (const timer of timers) clearTimeout(timer);
    timers = [];
  };
  const grants = (): Grant[] =>
    devices.list().map(device => ({
      pairing: device.id,
      name: device.name,
      kind: 'desktop',
      connected: device.phase === 'online',
      versionMismatch: false,
      suspended: false,
      peerConfirmed: true,
    }));
  const attempt = () => ({ phase, saved, peerConfirmed: phase === 'done' });

  return function deviceLinkAction(request: Request) {
    switch (request.action) {
      case 'status':
        return {
          result: 'status',
          revision: String(revision),
          operation,
          attempt: attempt(),
          grants: grants(),
          uncertain: false,
          cleanupPending: false,
        };
      case 'join': {
        stop();
        operation = crypto.randomUUID();
        saved = null;
        set('open');
        const text = request.invitation.trim().toLowerCase();
        if (text === 'expired') later(2400, () => set('expired'));
        else if (text !== 'unreachable') {
          later(900, () => set('claimed'));
          later(1700, () => set('reviewing'));
        }
        return { result: 'started', operation };
      }
      case 'review':
        decision = crypto.randomUUID();
        return {
          result: 'review',
          decision,
          name: 'Demo laptop',
          kind: 'desktop',
          access:
            'This device can view workspaces, control eligible terminals and run agents that can change files, including in future projects.',
          number: '482913',
          expires: seconds() + 120,
        };
      case 'approve':
        if (request.decision !== decision) throw new Error('Unknown decision');
        set('approved');
        later(1800, () => set('saving'));
        later(2600, () => {
          saved = devices.add()?.id ?? null;
          set('done');
        });
        return { result: 'progress', attempt: attempt() };
      case 'decline':
      case 'cancel':
        stop();
        set('cancelled');
        return { result: 'progress', attempt: attempt() };
      case 'remove':
        devices.remove(request.pairing);
        revision++;
        return { result: 'removed', durable: 'committed', suspended: false, cleanupComplete: true };
      case 'host':
        throw new Error('A phone joins; it does not host invitations.');
    }
  };
}
