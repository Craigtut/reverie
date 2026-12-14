import { createStore } from 'zustand/vanilla';
import type { PeerState } from './peerDevices';
import { remoteCompletion, viewKey } from './peerNavigation';

const storageKey = 'reverie:peer-views:v1';
const limit = 2000;

// Keep only scoped IDs and the owner's turn timestamp. A viewer clock ahead
// of the owner must never acknowledge a future completion.
function load() {
  const marks = new Map<string, number>();
  try {
    const rows = JSON.parse(window.localStorage.getItem(storageKey) ?? '[]');
    if (Array.isArray(rows)) {
      for (const row of rows.slice(-limit)) {
        if (Array.isArray(row) && typeof row[0] === 'string' && Number.isFinite(row[1]))
          marks.set(row[0], row[1]);
      }
    }
  } catch {
    // Storage may be disabled in this WebView.
  }
  return marks;
}

export const peerViews = createStore(load);

export function markPeerViewed(owner: string, sessionId: string, completed: number) {
  const key = viewKey(owner, sessionId);
  const prior = peerViews.getState();
  if (completed <= (prior.get(key) ?? 0)) return;
  const marks = new Map(prior);
  marks.delete(key);
  marks.set(key, completed);
  const oldest = marks.keys().next().value;
  if (marks.size > limit && oldest) marks.delete(oldest);
  save(marks);
}

export function retainPeerViews(roster: readonly string[]) {
  const current = peerViews.getState();
  const allowed = new Set(roster);
  const marks = new Map<string, number>();
  for (const [key, stamp] of current) {
    try {
      const [owner] = JSON.parse(key);
      if (allowed.has(owner)) marks.set(key, stamp);
    } catch {
      // Discard malformed entries from local storage.
    }
  }
  if (current.size !== marks.size) save(marks);
}

function save(marks: Map<string, number>) {
  peerViews.setState(marks, true);
  try {
    window.localStorage.setItem(storageKey, JSON.stringify([...marks]));
  } catch {
    // The in-memory marker remains usable for this launch.
  }
}

export function visibleCompletion(
  state: PeerState | null,
  target: {
    pairing: string;
    owner: string;
    connection: string;
    sessionId: string;
    terminalId: string;
  },
) {
  const workspace = state?.devices.find(
    d =>
      d.id === target.pairing &&
      d.phase === 'online' &&
      d.workspace?.machineId === target.owner &&
      d.workspace.control?.connection === target.connection,
  )?.workspace;
  if (
    !workspace?.control?.runs.some(
      r => r.sessionId === target.sessionId && r.terminalId === target.terminalId,
    )
  )
    return 0;
  const session = workspace.sessions.find(s => s.id === target.sessionId);
  return session?.status === 'Running' ? remoteCompletion(session) : 0;
}
