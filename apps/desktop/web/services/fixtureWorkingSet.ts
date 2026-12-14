import type {
  ActivityState,
  AgentKind,
  ShellFocus,
  ShellProject,
  ShellSession,
  WorkspaceShellSnapshot,
} from '../domain';

// `?fixture=workingset`: a workspace at the scale the sidebar's Now section is
// built for. Many projects and topics, a couple of hundred mostly dormant
// sessions, and about a dozen in play across several projects, with every
// timestamp relative to the moment the fixture is generated so the in-play
// window and the age labels read realistically. Covers each state the sidebar
// draws: working, blocked, ready (unseen), your turn (seen), follow-up, set
// aside, aged out (Earlier), dormant, and never launched.

const MIN = 60_000;
const HOUR = 60 * MIN;
const DAY = 24 * HOUR;

// `waving` is a working agent that raised attention (the `attention` tool)
// mid-turn without stopping.
type Kind =
  | 'working'
  | 'waving'
  | 'blocked'
  | 'ready'
  | 'yourturn'
  | 'followup'
  | 'aside'
  | 'dormant';

interface Spec {
  title: string;
  kind: Kind;
  // How long ago the session's last turn happened (rest or start).
  agoMs: number;
  agent?: AgentKind;
}

// Topics per project. Each topic lists its sessions in sidebar order; topics
// with no in-play session get filler dormant sessions generated below.
const PROJECTS: Array<{ name: string; topics: Array<{ title: string; sessions: Spec[] }> }> = [
  {
    name: 'lighthouse',
    topics: [
      {
        title: 'Deck renderer',
        sessions: [
          { title: 'Shader compile cache', kind: 'blocked', agoMs: 4 * MIN },
          { title: 'Card flip easing', kind: 'dormant', agoMs: 9 * DAY },
          { title: 'Atlas packing pass', kind: 'yourturn', agoMs: 2 * HOUR, agent: 'codex_cli' },
        ],
      },
      {
        title: 'Save format',
        sessions: [
          { title: 'Migration for v3 saves', kind: 'dormant', agoMs: 18 * DAY },
          { title: 'Corrupt save recovery', kind: 'aside', agoMs: 5 * HOUR },
        ],
      },
      { title: 'Audio mixer', sessions: [] },
      { title: 'Input remapping', sessions: [] },
      { title: 'Localization', sessions: [] },
      { title: 'Steam deck build', sessions: [] },
      {
        title: 'Crash reports',
        sessions: [{ title: 'Symbolicate minidumps', kind: 'followup', agoMs: 2 * DAY }],
      },
      { title: 'Achievements', sessions: [] },
      { title: 'Tutorial flow', sessions: [] },
      { title: 'Perf budget', sessions: [] },
    ],
  },
  {
    name: 'harbor-api',
    topics: [
      {
        title: 'Evals',
        sessions: [
          { title: 'Router eval harness', kind: 'yourturn', agoMs: 25 * MIN },
          { title: 'Token budget pass', kind: 'working', agoMs: 3 * MIN, agent: 'codex_cli' },
          { title: 'Eval dataset split', kind: 'waving', agoMs: 6 * MIN },
          { title: 'Old baseline run', kind: 'dormant', agoMs: 5 * 7 * DAY },
        ],
      },
      {
        title: 'Sync',
        sessions: [
          { title: 'Wire sync retry', kind: 'ready', agoMs: 12 * MIN, agent: 'cortex_code' },
          { title: 'Backoff jitter', kind: 'dormant', agoMs: 4 * DAY },
        ],
      },
      { title: 'Auth', sessions: [] },
      { title: 'Billing webhooks', sessions: [] },
      { title: 'Rate limits', sessions: [] },
    ],
  },
  {
    name: 'reverie-site',
    topics: [
      {
        title: 'Landing page',
        sessions: [{ title: 'Hero copy pass', kind: 'working', agoMs: 1 * MIN }],
      },
      { title: 'Docs search', sessions: [] },
      { title: 'Changelog feed', sessions: [] },
    ],
  },
  {
    name: 'ledger',
    topics: [
      { title: 'Import CSV', sessions: [] },
      { title: 'Categories', sessions: [] },
      {
        title: 'Reports',
        sessions: [{ title: 'Monthly rollup chart', kind: 'dormant', agoMs: 4 * DAY + 3 * HOUR }],
      },
    ],
  },
  { name: 'garden-notes', topics: [{ title: 'Planting calendar', sessions: [] }] },
  {
    name: 'mobile-companion',
    topics: [
      {
        title: 'Push relay',
        sessions: [{ title: 'APNs token refresh', kind: 'yourturn', agoMs: 20 * HOUR }],
      },
      { title: 'Pairing flow', sessions: [] },
      { title: 'Offline queue', sessions: [] },
      { title: 'Widget', sessions: [] },
    ],
  },
];

const FILLER_TITLES = [
  'Spike: alternative approach',
  'Investigate flaky test',
  'Refactor module boundaries',
  'Write migration notes',
  'Review dependency bump',
  'Profile startup time',
];

export function makeWorkingSetFixtureSnapshot(
  workspace: WorkspaceShellSnapshot['workspace'],
  generalFocus: ShellFocus,
): WorkspaceShellSnapshot {
  const now = Date.now();
  const iso = (ms: number) => new Date(ms).toISOString();
  const projects: ShellProject[] = [];
  const focuses: ShellFocus[] = [generalFocus];
  const sessions: ShellSession[] = [];
  let seq = 0;

  const addSession = (focusId: string, cwd: string, sortOrder: number, spec: Spec) => {
    seq += 1;
    const id = `ws-session-${seq}`;
    const nativeId = `ws-native-${seq}`;
    const agent = spec.agent ?? 'claude_code';
    const at = now - spec.agoMs;
    const startedAt = at - 4 * MIN;
    const waving = spec.kind === 'waving';
    const working = spec.kind === 'working' || waving;
    const blocked = spec.kind === 'blocked';
    const activity: ActivityState = {
      version: 1,
      sessionId: nativeId,
      status: working ? 'working' : blocked ? 'awaiting_permission' : 'awaiting_input',
      updatedAt: iso(at),
      sequence: 1,
      cwd,
      turn:
        working || blocked
          ? { id: `${nativeId}-turn`, status: 'running', startedAt: iso(at) }
          : {
              id: `${nativeId}-turn`,
              status: 'completed',
              startedAt: iso(startedAt),
              endedAt: iso(at),
            },
      activeTools: working
        ? [
            {
              toolCallId: 't1',
              toolName: 'bash',
              startedAt: iso(at),
              displaySummary: 'Running the test suite',
            },
          ]
        : [],
    };
    sessions.push({
      id,
      focusId,
      title: spec.title,
      agentKind: agent,
      cwd,
      nativeSessionRef: { kind: agent, sessionId: nativeId },
      launchMode: 'resume',
      launchPolicyOverride: null,
      status: 'restorable',
      lastExitCode: null,
      archived: false,
      sortOrder,
      latestActivity: activity,
      // Ready = finished while unseen; everything else was looked at after.
      lastViewedAt: spec.kind === 'ready' ? iso(at - HOUR) : iso(at + MIN),
      stateTimeline: {
        createdAt: iso(at - DAY),
        workingSince: iso(working || blocked ? at : startedAt),
        restingSince: working || blocked ? iso(at - HOUR) : iso(at),
        blockedSince: blocked ? iso(at) : null,
      },
      flaggedAt: spec.kind === 'followup' ? iso(at + 2 * MIN) : null,
      setAsideAt: spec.kind === 'aside' ? iso(at + 10 * MIN) : null,
      attention: waving
        ? {
            message: 'Should the held-out split be by user or by date? I can do either.',
            raisedAt: iso(at + 2 * MIN),
          }
        : null,
    });
  };

  PROJECTS.forEach((projectSpec, projectIndex) => {
    const project: ShellProject = {
      id: `ws-project-${projectIndex}`,
      name: projectSpec.name,
      path: `/Users/user/Code/${projectSpec.name}`,
      archived: false,
      sortOrder: projectIndex,
    };
    projects.push(project);
    projectSpec.topics.forEach((topicSpec, topicIndex) => {
      const focus: ShellFocus = {
        id: `ws-focus-${projectIndex}-${topicIndex}`,
        projectId: project.id,
        title: topicSpec.title,
        description: null,
        sortOrder: topicIndex,
        archived: false,
      };
      focuses.push(focus);
      const specs: Spec[] =
        topicSpec.sessions.length > 0
          ? topicSpec.sessions
          : // Filler: two to four dormant sessions aged weeks to months.
            Array.from({ length: 2 + ((projectIndex + topicIndex) % 3) }, (_, i) => ({
              title: FILLER_TITLES[(topicIndex + i) % FILLER_TITLES.length],
              kind: 'dormant' as const,
              agoMs: (8 + ((projectIndex * 7 + topicIndex * 5 + i * 11) % 90)) * DAY,
            }));
      specs.forEach((spec, i) => {
        addSession(focus.id, project.path, i, spec);
      });
    });
  });

  // General: one session in play, one dormant, one never launched.
  addSession(generalFocus.id, '/Users/user', 0, {
    title: 'Weekly summary',
    kind: 'yourturn',
    agoMs: 3 * HOUR,
  });
  addSession(generalFocus.id, '/Users/user', 1, {
    title: 'Trip packing list',
    kind: 'dormant',
    agoMs: 12 * DAY,
  });
  sessions.push({
    id: 'ws-session-fresh',
    focusId: generalFocus.id,
    title: 'Scratch notes',
    agentKind: 'cortex_code',
    cwd: '/Users/user',
    nativeSessionRef: null,
    launchMode: 'new',
    launchPolicyOverride: null,
    status: 'not_started',
    lastExitCode: null,
    archived: false,
    sortOrder: 2,
    stateTimeline: { createdAt: iso(now - 30 * MIN) },
  });

  return { workspace, projects, focuses, sessions };
}
