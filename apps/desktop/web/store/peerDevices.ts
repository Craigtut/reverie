import type { LaunchPolicy } from '../domain';
import { createStore } from 'zustand/vanilla';
import { appRuntimeMode, invoke } from '../services/runtime';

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

export interface PeerDevice {
  id: string;
  name: string;
  phase: 'online' | 'offline' | 'connecting' | 'incompatible' | 'blocked';
  error?: string | null;
  workspace?: PeerWorkspace | null;
  operation?: PeerOperation | null;
}

export interface PeerState {
  viewerEpoch: number;
  localName: string;
  loadFailed?: boolean;
  resetToken?: string;
  devices: PeerDevice[];
  pairing?: {
    incoming?: boolean;
    phase: 'connecting' | 'confirm' | 'approved' | 'failed';
    name?: string;
    code?: string;
    error?: string;
  } | null;
  error?: string | null;
}

type PeerRequest =
  | { command: 'peer_cancel' | 'peer_reload'; args?: never }
  | { command: 'peer_reset_pairings'; args: { token: string } }
  | { command: 'peer_approve'; args: { code: string } }
  | { command: 'peer_remove' | 'peer_retry'; args: { id: string } }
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
    }
  | { command: 'peer_connect'; args: { destination: string } };

const failures = {
  peer_reload: 'Could not reload saved devices. Check access to the system credential store.',
  peer_reset_pairings: 'Could not confirm the reset. Check saved devices again.',
  peer_cancel: 'Could not cancel pairing. Try again.',
  peer_approve: 'Could not confirm pairing. Check the current code on both computers.',
  peer_command: 'Could not confirm the request. Check the remote workspace before trying again.',
  peer_connect: 'Could not pair. Check the SSH destination and key access.',
  peer_remove: 'Could not remove this device. Try again.',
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
  native: appRuntimeMode() === 'tauri',
  run,
}));

let subscribers = 0;
let revision = 0;
let timer: ReturnType<typeof setTimeout> | undefined;

export function watchPeerDevices() {
  if (!peerDevices.getState().native) return;
  // Defer the initial read through StrictMode's mount/cleanup cycle.
  if (++subscribers === 1 && !peerDevices.getState().busy) timer = setTimeout(read, 0);
  return () => {
    if (--subscribers) return;
    clearTimeout(timer);
    if (!peerDevices.getState().busy) revision++;
    peerDevices.setState({ ...initial, busy: peerDevices.getState().busy });
  };
}

async function read() {
  const current = revision;
  try {
    const state = await invoke<PeerState>('peer_state');
    if (current !== revision) return;
    if (!Array.isArray(state.devices)) throw new Error('Unsupported device snapshot');
    // Most installations have no peers. Avoid re-rendering the sidebar on
    // every poll when nothing is paired and setup is idle.
    const previous = peerDevices.getState().state;
    const idle =
      previous &&
      !previous.devices.length &&
      !state.devices.length &&
      !previous.pairing &&
      !state.pairing &&
      previous.localName === state.localName &&
      previous.viewerEpoch === state.viewerEpoch &&
      previous.loadFailed === state.loadFailed &&
      previous.resetToken === state.resetToken &&
      previous.error === state.error;
    if (subscribers && !idle) peerDevices.setState({ state, unavailable: false });
  } catch {
    if (current !== revision) return;
    if (subscribers) peerDevices.setState({ state: null, unavailable: true });
  }
  if (subscribers && current === revision) timer = setTimeout(read, 1000);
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
    if (subscribers) await read();
    peerDevices.setState({ busy: false });
  }
}
