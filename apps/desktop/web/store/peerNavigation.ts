import {
  cellForState,
  EARLIER_WINDOW_MS,
  isFollowingUp,
  isInPlayState,
  isStillInPlay,
  lastTurnAtMs,
  nowRunLabel,
  type SessionState,
  type AgentKind,
  type CellSessionState,
  type NowRun,
  type ShellSession,
} from '../domain';
import type { PeerControl, PeerDevice, PeerWorkspace } from './peerDevices';

export type RemoteSession = PeerWorkspace['sessions'][number] & {
  terminalId?: string;
  unavailableReason?: string;
  viewerSeenMs?: number;
  approval?: PeerControl['approvals'][number];
  resume?: PeerControl['resumes'][number];
};
export type RemoteTopic = PeerWorkspace['topics'][number] & {
  label: string;
  sessions: RemoteSession[];
  canCreate: boolean;
  unavailableReason?: string;
};

export type RemoteRoute =
  | RemoteSelection
  | {
      deviceId: string;
      newTopicProjectId: string;
      topicId?: never;
      sessionId?: never;
      terminalId?: never;
    };
export type RemoteSelection = {
  newTopicProjectId?: never;
  deviceId: string;
  topicId: string;
  sessionId?: string;
  terminalId?: string;
  backTo?: RemoteSelection;
  autoStart?: false;
};

// A disconnected snapshot can be useful for browsing, but must never contribute
// live rows or command targets. Keep all lookups scoped to a single device.
export function deviceTree(device: PeerDevice, seen?: ReadonlyMap<string, number>) {
  const workspace = device.workspace;
  const control = device.phase === 'online' ? workspace?.control : null;
  const targets = new Set(control?.targets.map(target => target.topicId));
  const topicReasons = new Map<string, string>();
  const sessionReasons = new Map<string, string>();
  for (const issue of control?.unavailable ?? []) {
    if (issue.topicId) topicReasons.set(issue.topicId, issue.reason);
    if (issue.sessionId) sessionReasons.set(issue.sessionId, issue.reason);
  }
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
      canCreate: targets.has(topic.id),
      unavailableReason: topicReasons.get(topic.id),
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
      terminalId: running ? runs.get(session.id) : undefined,
      unavailableReason: sessionReasons.get(session.id),
      viewerSeenMs: seen?.get(viewKey(device.id, session.id)),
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
  list: 'now' | 'earlier' = 'now',
  now = Date.now(),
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
        const state = remoteState(session, now);
        const time = lastTurnAtMs(timing(session), null) ?? 0;
        if (
          list === 'now'
            ? !isInPlayState(state)
            : state !== 'idle' || !time || now - time >= EARLIER_WINDOW_MS
        )
          continue;
        entries.push({
          kind: 'remote',
          key: JSON.stringify([device.id, session.id]),
          deviceId: device.id,
          label: `${device.name} · ${topic.label}`,
          time,
          session,
        });
      }
    }
  }
  return entries.sort((a, b) => b.time - a.time);
}

export function viewKey(owner: string, sessionId: string) {
  return JSON.stringify([owner, sessionId]);
}

type Session = PeerWorkspace['sessions'][number];

export function remoteCompletion(session: Session) {
  if (session.activity !== 'done' && session.activity !== 'awaiting_input') return 0;
  return Date.parse(session.restingSince ?? '') || Date.parse(session.updatedAt ?? '') || 0;
}

function timing(session: Session) {
  return {
    flaggedAt: session.flaggedAt,
    setAsideAt: session.setAsideAt,
    stateTimeline: {
      restingSince: session.restingSince,
      workingSince: session.workingSince,
      createdAt: session.restingSince || session.workingSince ? null : session.updatedAt,
    },
  };
}

export function remoteFollowingUp(session: RemoteSession) {
  return isFollowingUp(timing(session), null);
}

export function remoteState(session: RemoteSession, now = Date.now()): SessionState {
  if (session.status === 'Not started') return 'fresh';
  if (session.status === 'Restore failed') return 'errored';
  if (session.status === 'Running') {
    if (
      session.approval ||
      session.activity === 'awaiting_response' ||
      session.activity === 'awaiting_permission'
    )
      return 'blocked';
    if (session.activity === 'error') return 'errored';
    if (!session.activity || session.activity === 'working') return 'active';
  }
  const seen = Math.max(Date.parse(session.lastViewedAt ?? '') || 0, session.viewerSeenMs ?? 0);
  if (remoteCompletion(session) > seen) return 'finished';
  if (remoteFollowingUp(session)) return 'followup';
  return isStillInPlay(timing(session), null, now) ? 'yourturn' : 'idle';
}

export function remoteCell(session: RemoteSession): CellSessionState {
  return cellForState(remoteState(session));
}

export function peerAgentKind(agent: string): AgentKind {
  return agent === 'Claude Code'
    ? 'claude_code'
    : agent === 'Codex CLI'
      ? 'codex_cli'
      : 'cortex_code';
}
