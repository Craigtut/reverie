import { retainPeerViews } from './peerViews';
import type { LaunchPolicy } from '../domain';
import { createStore } from 'zustand/vanilla';
import { appRuntimeMode, invoke } from '../services/runtime';
import { viewerFixtureEnabled } from '../services/viewerFixture';

export interface PeerTarget {
  topicId: string;
  agent: string;
  policyRevision: string;
  supportsInitialPrompt: boolean;
}

export interface PeerControl {
  connection: string;
  targets: PeerTarget[];
  runs: { sessionId: string; terminalId: string }[];
  resumes: { sessionId: string; revision: string }[];
  unavailable?: { topicId?: string; sessionId?: string; reason: string }[];
  approvals: {
    sessionId: string;
    terminalId: string;
    requestId: string;
    toolName: string;
    displaySummary: string;
  }[];
}

export type SessionEdit =
  | { kind: 'rename'; title: string }
  | { kind: 'followUp'; marked: boolean }
  | { kind: 'setAside' }
  | { kind: 'setLaunchPolicy'; policy: LaunchPolicy }
  | { kind: 'archive'; terminalId: string | null };

export type PeerAction =
  | { kind: 'createTopic'; projectId: string; title: string }
  | { kind: 'edit'; topicId: string; sessionId: string; change: SessionEdit }
  | ({
      kind: 'create';
      projectId: string | null;
      prompt: string;
      launchPolicyOverride?: LaunchPolicy;
    } & Omit<PeerTarget, 'supportsInitialPrompt'>)
  | { kind: 'resume'; sessionId: string; revision: string }
  | ({
      kind: 'decide';
      requestId: string;
      allow: boolean;
    } & PeerControl['runs'][number])
  | ({ kind: 'stop' } & PeerControl['runs'][number]);

export interface PeerOperation {
  operationId: string;
  topicId?: string | null;
  status:
    | 'pending'
    | 'topicCreated'
    | 'started'
    | 'startFailed'
    | 'stopped'
    | 'stopFailed'
    | 'answered'
    | 'edited'
    | 'rejected'
    | 'unknown';
  sessionId?: string | null;
  terminalId?: string | null;
  message?: string | null;
}

export interface PeerWorkspace {
  control?: PeerControl | null;
  machineId: string;
  projects: { id: string; name: string }[];
  topics: { id: string; projectId: string | null; title: string; launchPolicy?: LaunchPolicy }[];
  sessions: {
    id: string;
    topicId: string;
    title: string;
    agent: string;
    status: string;
    activity?: string;
    updatedAt?: string | null;
    launchPolicyOverride?: LaunchPolicy;
    customTitle?: boolean;
    workingSince?: string | null;
    restingSince?: string | null;
    lastViewedAt?: string | null;
    flaggedAt?: string | null;
    setAsideAt?: string | null;
  }[];
}

// A separate display model. No status, launch policy, machine or operation.
export interface WorkspacePreview {
  savedAt: number;
  projects: { id: string; name: string }[];
  topics: { id: string; projectId: string | null; title: string }[];
  sessions: { id: string; topicId: string; title: string; agent: string }[];
}

export interface PeerDevice {
  preview?: WorkspacePreview;
  id: string;
  name: string;
  retryScheduled?: boolean;
  searching?: boolean;
  phase: 'online' | 'offline' | 'connecting' | 'incompatible' | 'blocked';
  error?: string | null;
  workspace?: PeerWorkspace | null;
  operation?: PeerOperation | null;
}

export interface PeerState {
  viewerEpoch: number;
  localName: string;
  linkStopped?: boolean;
  loadFailed?: boolean;
  checking?: boolean;
  discovering?: boolean;
  resetToken?: string;
  devices: PeerDevice[];
  error?: string | null;
}

type PeerRequest =
  | { command: 'peer_reload'; args?: never }
  | { command: 'peer_reset_pairings'; args: { token: string } }
  | { command: 'peer_retry'; args: { id: string } }
  | {
      command: 'peer_command';
      args: {
        viewerEpoch: number;
        request: {
          owner: string;
          connection: string;
          operationId: string;
          action: PeerAction;
        };
      };
    };

const failures = {
  peer_reload: 'Could not reload saved devices. Check access to the system credential store.',
  peer_reset_pairings: 'Could not confirm the reset. Check saved devices again.',
  peer_command: 'Could not confirm the request. Check the remote workspace before trying again.',
  peer_retry: 'Could not retry. Check that Reverie is running on both computers.',
};

const initial = {
  state: null as PeerState | null,
  unavailable: false,
  busy: false,
  error: '',
};

// The desktop runtime owns saved devices. Share only its current snapshot
// between the sidebar and Settings, outside the local workspace stores.
export const peerDevices = createStore(() => ({
  ...initial,
  // The viewer harness preview stands in for the native runtime's devices.
  native: appRuntimeMode() === 'tauri' || viewerFixtureEnabled(),
  run,
}));

let subscribers = 0;
let revision = 0;
let timer: ReturnType<typeof setTimeout> | undefined;
// Only one command can run. Once it completes, any current snapshot can
// finish its refresh, including a replacement read after suspension.
let finishRefresh: (() => void) | undefined;

function refreshed() {
  finishRefresh?.();
  finishRefresh = undefined;
}

// A suspended WebView can lose the reply that would schedule the next
// poll. Start a new read on return and discard any late pre-sleep reply.
// Commands keep their own completion path and are never reissued.
function onVisibilityChange() {
  if (document.visibilityState !== 'visible' || !subscribers) return;
  revision++;
  clearTimeout(timer);
  void read();
}

export function watchPeerDevices() {
  if (!peerDevices.getState().native) return;
  // Defer the initial read through StrictMode's mount/cleanup cycle.
  if (++subscribers === 1) {
    globalThis.document?.addEventListener('visibilitychange', onVisibilityChange);
    timer = setTimeout(read, 0);
  }
  return () => {
    if (--subscribers) return;
    globalThis.document?.removeEventListener('visibilitychange', onVisibilityChange);
    clearTimeout(timer);
    revision++;
    refreshed();
    peerDevices.setState({ ...initial, busy: peerDevices.getState().busy });
  };
}

// Invalidate reads that were already in flight when the native roster changed.
export function viewerRemoved(pairing: string, committed: boolean) {
  revision++;
  clearTimeout(timer);
  const { state } = peerDevices.getState();
  if (state) {
    const devices = state.devices.flatMap((device): PeerDevice[] => {
      if (device.id !== pairing) return [device];
      return committed ? [] : [{ id: device.id, name: device.name, phase: 'blocked' }];
    });
    retainPeerViews(devices.filter(d => d.phase !== 'blocked').map(d => d.id));
    peerDevices.setState({ state: { ...state, devices } });
  }
  if (subscribers) void read();
}

async function read() {
  const current = revision;
  let delay = 1000;
  try {
    const { previews, ...snapshot } = await invoke<
      PeerState & {
        previews?: Record<string, WorkspacePreview>;
      }
    >('peer_state');
    let state = snapshot;
    if (state.checking) delay = 250;
    if (current !== revision) return;
    if (!Array.isArray(state.devices)) throw new Error('Unsupported device snapshot');
    if (previews && !state.loadFailed && !state.checking) {
      state.devices = state.devices.map(device =>
        (device.phase === 'connecting' || device.phase === 'offline') && previews[device.id]
          ? { ...device, preview: previews[device.id] }
          : device,
      );
    }
    // Most installations have no peers. Avoid re-rendering the sidebar on
    // every poll when nothing is paired and setup is idle.
    const previous = peerDevices.getState().state;
    // The first poll on launch or wake can beat the saved routes. While
    // discovery is running, allow one poll for those hints to arrive before
    // reporting offline. Never hide an error, retry, or usable workspace.
    if (state.discovering && previous?.viewerEpoch !== state.viewerEpoch) {
      state = {
        ...state,
        devices: state.devices.map(device =>
          device.phase === 'offline' && !device.retryScheduled && !device.error
            ? { ...device, searching: true }
            : device,
        ),
      };
    }
    const idle =
      previous &&
      !previous.devices.length &&
      !state.devices.length &&
      previous.localName === state.localName &&
      previous.viewerEpoch === state.viewerEpoch &&
      previous.linkStopped === state.linkStopped &&
      previous.loadFailed === state.loadFailed &&
      previous.resetToken === state.resetToken &&
      previous.error === state.error;
    // An installation check has no roster yet. Keep the initial loader or
    // the current pairing flow mounted until the native read finishes.
    if (subscribers && !idle && !state.checking) {
      const unchangedRoster =
        previous &&
        !previous.loadFailed &&
        !previous.linkStopped &&
        previous.devices.length === state.devices.length &&
        state.devices.every((device, i) => {
          const prior = previous.devices[i];
          return (
            prior.id === device.id && (prior.phase === 'blocked') === (device.phase === 'blocked')
          );
        });
      if (!unchangedRoster && !state.loadFailed && !state.linkStopped)
        retainPeerViews(state.devices.filter(d => d.phase !== 'blocked').map(d => d.id));
      peerDevices.setState({ state, unavailable: false });
    }
  } catch {
    if (current !== revision) return;
    if (subscribers) peerDevices.setState({ state: null, unavailable: true });
  }
  if (subscribers && current === revision) {
    clearTimeout(timer);
    timer = setTimeout(read, delay);
    refreshed();
  }
}

async function run({ command, args }: PeerRequest): Promise<boolean> {
  const { native, busy } = peerDevices.getState();
  if (!native || busy || !subscribers) return false;
  clearTimeout(timer);
  revision++;
  peerDevices.setState({ busy: true, error: '' });
  try {
    await invoke<void>(command, args);
    return true;
  } catch {
    if (subscribers) peerDevices.setState({ error: failures[command] });
    return false;
  } finally {
    if (subscribers) {
      revision++;
      clearTimeout(timer);
      await new Promise<void>(resolve => {
        finishRefresh = resolve;
        void read();
      });
    }
    peerDevices.setState({ busy: false });
  }
}
