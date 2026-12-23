import { createFixtureLink } from './viewerFixtureLink';
import { fakeTerminal } from './viewerFixtureTerminal';
import type {
  PeerAction,
  PeerDevice,
  PeerOperation,
  PeerState,
  WorkspacePreview,
} from '../store/peerDevices';

// The same paired devices for any window in the browser harness. Phone and
// tablet start paired by default. Use ?paired=saved on desktop for a saved
// workspace or ?paired=none for first launch without any pairings.

const MINUTE = 60_000;

function ago(minutes: number) {
  return new Date(Date.now() - minutes * MINUTE).toISOString();
}

export function viewerFixtureEnabled() {
  if (typeof window === 'undefined') return false;
  const params = new URLSearchParams(window.location.search);
  const device = params.get('device');
  return device === 'phone' || device === 'tablet' || params.has('paired');
}

const VIEWER_COMMANDS = new Set([
  'peer_state',
  'peer_command',
  'device_link_terminal_open',
  'device_link_terminal_action',
  'device_link_terminal_history',
  'device_link_action',
  'peer_reload',
  'peer_retry',
]);

export function viewerFixtureHandles(command: string) {
  return viewerFixtureEnabled() && VIEWER_COMMANDS.has(command);
}

type Session = NonNullable<PeerDevice['workspace']>['sessions'][number];

function session(
  id: string,
  topicId: string,
  title: string,
  agent: string,
  fields: Partial<Session>,
): Session {
  return { id, topicId, title, agent, status: 'Exited', updatedAt: ago(90), ...fields };
}

function demoDesktop(): PeerDevice {
  return {
    id: 'demo-desktop',
    name: 'Demo desktop',
    phase: 'online',
    workspace: {
      machineId: 'demo-desktop',
      projects: [
        { id: 'harbor', name: 'harbor-api' },
        { id: 'atlas', name: 'atlas-docs' },
      ],
      topics: [
        { id: 'ms-general', projectId: null, title: 'General' },
        { id: 'auth', projectId: 'harbor', title: 'Auth' },
        { id: 'sync', projectId: 'harbor', title: 'Sync' },
        { id: 'guides', projectId: 'atlas', title: 'Guides' },
      ],
      sessions: [
        session('s-expiry', 'auth', 'Session expiry policy', 'Claude Code', {
          status: 'Running',
          activity: 'awaiting_permission',
          workingSince: ago(6),
          updatedAt: ago(1),
        }),
        session('s-tokens', 'auth', 'Refresh token rotation', 'Codex CLI', {
          activity: 'done',
          restingSince: ago(240),
          lastViewedAt: ago(200),
          flaggedAt: ago(200),
        }),
        session('s-retry', 'sync', 'Wire sync retry', 'Cortex Code', {
          status: 'Running',
          activity: 'working',
          workingSince: ago(4),
          updatedAt: ago(0),
        }),
        session('s-backoff', 'sync', 'Backoff jitter tests', 'Claude Code', {
          status: 'Running',
          activity: 'done',
          restingSince: ago(25),
          lastViewedAt: ago(20),
        }),
        session('s-quickstart', 'guides', 'Quickstart rewrite', 'Claude Code', {
          activity: 'done',
          restingSince: ago(60 * 30),
          lastViewedAt: ago(60 * 29),
        }),
        session('s-notes', 'ms-general', 'Standup notes', 'Claude Code', {
          status: 'Not started',
          updatedAt: ago(3),
        }),
      ],
      control: {
        connection: 'fixture-demo-desktop',
        targets: ['ms-general', 'auth', 'sync', 'guides'].map(topicId => ({
          topicId,
          agent: 'Claude Code',
          policyRevision: '1',
          supportsInitialPrompt: true,
        })),
        runs: [
          { sessionId: 's-expiry', terminalId: 't-expiry' },
          { sessionId: 's-retry', terminalId: 't-retry' },
          { sessionId: 's-backoff', terminalId: 't-backoff' },
        ],
        resumes: [
          { sessionId: 's-tokens', revision: '1' },
          { sessionId: 's-quickstart', revision: '1' },
          { sessionId: 's-notes', revision: '1' },
        ],
        approvals: [
          {
            sessionId: 's-expiry',
            terminalId: 't-expiry',
            requestId: 'r-expiry',
            toolName: 'Bash',
            displaySummary: 'npm run migrate -- --env staging',
          },
        ],
      },
    },
  };
}

function demoLaptop(): PeerDevice {
  return {
    id: 'demo-laptop',
    name: 'Demo laptop',
    phase: 'online',
    workspace: {
      machineId: 'demo-laptop',
      projects: [
        { id: 'lighthouse', name: 'lighthouse' },
        { id: 'site', name: 'reverie-site' },
      ],
      topics: [
        { id: 'mb-general', projectId: null, title: 'General' },
        { id: 'deck', projectId: 'lighthouse', title: 'Deck renderer' },
        { id: 'landing', projectId: 'site', title: 'Landing page' },
      ],
      sessions: [
        session('s-shader', 'deck', 'Shader compile cache', 'Claude Code', {
          status: 'Running',
          activity: 'awaiting_permission',
          workingSince: ago(9),
          updatedAt: ago(2),
        }),
        session('s-hero', 'landing', 'Hero copy pass', 'Claude Code', {
          status: 'Running',
          activity: 'working',
          workingSince: ago(2),
          updatedAt: ago(0),
        }),
        session('s-summary', 'mb-general', 'Weekly summary', 'Claude Code', {
          status: 'Running',
          activity: 'done',
          restingSince: ago(8),
          lastViewedAt: ago(40),
        }),
      ],
      control: {
        connection: 'fixture-demo-laptop',
        targets: ['mb-general', 'deck', 'landing'].map(topicId => ({
          topicId,
          agent: 'Claude Code',
          policyRevision: '1',
          supportsInitialPrompt: true,
        })),
        runs: [
          { sessionId: 's-shader', terminalId: 't-shader' },
          { sessionId: 's-hero', terminalId: 't-hero' },
          { sessionId: 's-summary', terminalId: 't-summary' },
        ],
        resumes: [],
        approvals: [
          {
            sessionId: 's-shader',
            terminalId: 't-shader',
            requestId: 'r-shader',
            toolName: 'Bash',
            displaySummary: 'rm -rf ./build/shader-cache',
          },
        ],
      },
    },
  };
}

function workstation(): PeerDevice {
  return { id: 'workstation', name: 'Demo workstation', phase: 'offline', workspace: null };
}

let state: PeerState | null = null;
const previews: Record<string, WorkspacePreview> = {};

function savedDesktop(phase: 'connecting' | 'offline'): PeerDevice {
  const { id, name, workspace } = demoDesktop();
  if (workspace) {
    previews[id] = {
      savedAt: Math.floor(Date.now() / 1000) - 420,
      projects: workspace.projects,
      topics: workspace.topics.map(({ id, title, projectId }) => ({ id, title, projectId })),
      sessions: workspace.sessions.map(({ id, title, agent, topicId }) => ({
        id,
        title,
        agent,
        topicId,
      })),
    };
  }
  return { id, name, phase };
}

function pairedDevices(paired: string | null): PeerDevice[] {
  switch (paired) {
    case 'none':
      return [];
    case 'saved':
    case 'refreshing':
      return [savedDesktop(paired === 'refreshing' ? 'connecting' : 'offline')];
    case 'incompatible':
      return [
        {
          ...workstation(),
          phase: 'incompatible',
          error: 'Update both devices to the same version.',
        },
      ];
    case 'connecting':
      return [{ ...workstation(), phase: 'connecting' }];
    case 'offline':
    case 'retrying':
      return [{ ...workstation(), retryScheduled: paired === 'retrying' }];
    default:
      return [demoDesktop(), demoLaptop(), workstation()];
  }
}

function current(): PeerState {
  const paired = new URLSearchParams(window.location.search).get('paired');
  state ??= {
    viewerEpoch: 1,
    localName:
      new URLSearchParams(window.location.search).get('device') === 'windows'
        ? 'Demo PC'
        : 'This device',
    discovering: paired === 'offline',
    devices: pairedDevices(paired),
  };
  return state;
}

const deviceLinkAction = createFixtureLink({
  list: () => current().devices,
  add() {
    const devices = current().devices;
    const next = [demoLaptop(), demoDesktop(), workstation()].find(
      candidate => !devices.some(device => device.id === candidate.id),
    );
    if (next) devices.push(next);
    return next;
  },
  remove(id) {
    delete previews[id];
    const devices = current().devices;
    const index = devices.findIndex(device => device.id === id);
    if (index >= 0) devices.splice(index, 1);
  },
});

type Request = { owner: string; operationId: string; action: PeerAction };

// Apply a command the way the owner would, then report its outcome on the
// device's operation, which is how the viewer learns the result.
function command(request: Request) {
  const device = current().devices.find(d => d.workspace?.machineId === request.owner);
  const workspace = device?.workspace;
  if (!device || !workspace?.control) throw new Error('Device is not connected');
  const control = workspace.control;
  const { action } = request;
  let outcome: Partial<PeerOperation> = { status: 'edited' };
  const find = (id: string) => workspace.sessions.find(s => s.id === id);
  switch (action.kind) {
    case 'decide': {
      control.approvals = control.approvals.filter(a => a.requestId !== action.requestId);
      const target = find(action.sessionId);
      if (target) target.activity = 'working';
      outcome = { status: 'answered', sessionId: action.sessionId, terminalId: action.terminalId };
      break;
    }
    case 'stop': {
      control.runs = control.runs.filter(r => r.sessionId !== action.sessionId);
      const target = find(action.sessionId);
      if (target) target.status = 'Exited';
      outcome = { status: 'stopped', sessionId: action.sessionId, terminalId: action.terminalId };
      break;
    }
    case 'createTopic': {
      const id = `topic-${Date.now()}`;
      workspace.topics.push({ id, projectId: action.projectId, title: action.title });
      control.targets.push({
        topicId: id,
        agent: 'Claude Code',
        policyRevision: '1',
        supportsInitialPrompt: true,
      });
      outcome = { status: 'topicCreated', topicId: id };
      break;
    }
    case 'create':
    case 'resume': {
      const id = action.kind === 'resume' ? action.sessionId : `session-${Date.now()}`;
      if (action.kind === 'create') {
        workspace.sessions.unshift(
          session(id, action.topicId, 'New session', action.agent, { updatedAt: ago(0) }),
        );
      }
      const target = find(id);
      if (target) {
        target.status = 'Running';
        target.activity = 'working';
        target.workingSince = ago(0);
      }
      control.resumes = control.resumes.filter(r => r.sessionId !== id);
      control.runs.push({ sessionId: id, terminalId: `t-${id}` });
      outcome = { status: 'started', sessionId: id, terminalId: `t-${id}` };
      break;
    }
    case 'edit': {
      outcome = { status: 'edited', sessionId: action.sessionId };
      const target = find(action.sessionId);
      const change = action.change;
      if (target && change.kind === 'rename') {
        target.title = change.title || target.title;
        target.customTitle = !!change.title;
      }
      if (target && change.kind === 'followUp') target.flaggedAt = change.marked ? ago(0) : null;
      if (target && change.kind === 'setAside') target.setAsideAt = ago(0);
      if (change.kind === 'archive') {
        workspace.sessions = workspace.sessions.filter(s => s.id !== action.sessionId);
      }
      break;
    }
  }
  device.operation = { operationId: request.operationId, ...outcome } as PeerOperation;
}

export async function invokeViewerFixture<T>(
  name: string,
  args?: Record<string, unknown>,
): Promise<T> {
  switch (name) {
    case 'peer_state':
      return structuredClone({ ...current(), previews }) as T;
    case 'peer_retry': {
      const device = current().devices.find(d => d.id === args?.id);
      if (device) {
        device.phase = 'connecting';
        device.retryScheduled = false;
        setTimeout(() => {
          const sample = previews[device.id] ? demoDesktop() : demoLaptop();
          delete previews[device.id];
          if (!sample.workspace) return;
          sample.workspace.machineId = device.id;
          Object.assign(device, { phase: 'online', workspace: sample.workspace });
        }, 2000);
      }
      return undefined as T;
    }
    case 'peer_command':
      command((args as { request: Request }).request);
      return undefined as T;
    case 'device_link_action':
      return deviceLinkAction(
        (args as { request: Parameters<typeof deviceLinkAction>[0] }).request,
      ) as T;
    case 'device_link_terminal_open':
    case 'device_link_terminal_action':
    case 'device_link_terminal_history':
      return fakeTerminal(args as Parameters<typeof fakeTerminal>[0]) as T;
    default:
      return undefined as T;
  }
}
