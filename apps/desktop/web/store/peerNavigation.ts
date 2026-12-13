import {
  nowRunLabel,
  type AgentKind,
  type CellSessionState,
  type NowRun,
  type ShellSession,
} from '../domain';
import type { PeerControl, PeerDevice, PeerWorkspace } from './peerDevices';

export type RemoteSession = PeerWorkspace['sessions'][number] & {
  approval?: PeerControl['approvals'][number];
  resume?: PeerControl['resumes'][number];
};
export type RemoteTopic = PeerWorkspace['topics'][number] & {
  label: string;
  sessions: RemoteSession[];
  canCreate: boolean;
};

export type RemoteSelection = {
  deviceId: string;
  topicId: string;
  sessionId?: string;
  terminalId?: string;
  backTo?: RemoteSelection;
};

// A disconnected snapshot can be useful for browsing, but must never contribute
// live rows or command targets. Keep all lookups scoped to a single device.
export function deviceTree(device: PeerDevice) {
  const workspace = device.workspace;
  const control = device.phase === 'online' ? workspace?.control : null;
  const targets = new Set(control?.targets.map(target => target.topicId));
  const projects = (workspace?.projects ?? []).map(project => ({
    ...project,
    topics: [] as RemoteTopic[],
  }));
  const byProject = new Map(projects.map(project => [project.id, project]));
  const general: RemoteTopic[] = [];
  const topics = new Map<string, RemoteTopic>();
  for (const topic of workspace?.topics ?? []) {
    const project = topic.projectId == null ? null : byProject.get(topic.projectId);
    if (topic.projectId != null && !project) continue;
    const entry: RemoteTopic = {
      ...topic,
      label: project ? `${project.name} / ${topic.title}` : topic.title,
      sessions: [],
      canCreate: Boolean(project && targets.has(topic.id)),
    };
    topics.set(topic.id, entry);
    (project?.topics ?? general).push(entry);
  }
  // Permission activity can lag behind a request. Only the offer for the
  // current run carries authority, never the activity label itself.
  const runs = new Map(control?.runs.map(run => [run.sessionId, run.terminalId]));
  const approvals = new Map(control?.approvals.map(a => [a.sessionId, a]));
  const resumes = new Map(control?.resumes.map(r => [r.sessionId, r]));
  for (const session of workspace?.sessions ?? []) {
    const running = session.status === 'Running';
    const approval = approvals.get(session.id);
    topics.get(session.topicId)?.sessions.push({
      ...session,
      approval: running && approval?.terminalId === runs.get(session.id) ? approval : undefined,
      resume: !running && !runs.has(session.id) ? resumes.get(session.id) : undefined,
    });
  }
  return { device, projects, general, topics, control };
}

export type DeviceTree = ReturnType<typeof deviceTree>;

// Visible session metadata alone cannot authorize attachment. Only use the
// run advertised by this device on its current online control connection.
export function remoteTerminalTarget(
  tree: DeviceTree | undefined,
  session: RemoteSession | undefined,
) {
  if (!tree?.control || !tree.device.workspace || session?.status !== 'Running') return null;
  const run = tree.control.runs.find(candidate => candidate.sessionId === session.id);
  if (!run) return null;
  const owner = tree.device.workspace.machineId;
  const runKey = JSON.stringify([owner, run.sessionId, run.terminalId]);
  return { runKey, run, target: { owner, connection: tree.control.connection, ...run } };
}

type NowEntry = { key: string; label: string; time: number } & (
  | { kind: 'local'; session: ShellSession }
  | { kind: 'remote'; session: RemoteSession; deviceId: string }
);

export function mixedNow(
  runs: NowRun[],
  generalLabel: string,
  localName: string,
  lastTurn: (session: ShellSession) => number | null,
  trees: DeviceTree[],
): NowEntry[] {
  const entries: NowEntry[] = [];
  for (const run of runs) {
    const label = `${localName} · ${nowRunLabel(run, generalLabel)}`;
    for (const session of run.sessions) {
      entries.push({
        kind: 'local',
        key: JSON.stringify([session.id]),
        label,
        time: lastTurn(session) ?? 0,
        session,
      });
    }
  }
  for (const { device, topics } of trees) {
    if (device.phase !== 'online') continue;
    for (const topic of topics.values()) {
      for (const session of topic.sessions) {
        if (session.status !== 'Running') continue;
        entries.push({
          kind: 'remote',
          key: JSON.stringify([device.id, session.id]),
          deviceId: device.id,
          label: `${device.name} · ${topic.label}`,
          time: Date.parse(session.updatedAt ?? '') || 0,
          session,
        });
      }
    }
  }
  return entries.sort((a, b) => b.time - a.time);
}

// A remote snapshot has no local read marker, so a completed turn
// indicates that the agent is ready for input, without an unseen badge.
export function remoteCell(session: RemoteSession): CellSessionState {
  if (session.status === 'Not started') return 'fresh';
  if (session.status === 'Restore failed') return 'error';
  if (session.status !== 'Running') return 'idle';
  if (session.approval) return 'attention';
  switch (session.activity) {
    case 'error':
      return 'error';
    case 'awaiting_response':
    case 'awaiting_permission':
      return 'attention';
    case 'done':
    case 'idle':
    case 'awaiting_input':
      return 'yourturn';
    default:
      return 'active';
  }
}

export function peerAgentKind(agent: string): AgentKind {
  return agent === 'Claude Code'
    ? 'claude_code'
    : agent === 'Codex CLI'
      ? 'codex_cli'
      : 'cortex_code';
}
