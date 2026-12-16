import type { TerminalFrame, TerminalRow } from '../terminalTypes';

// The Reverie domain model as consumed by the frontend: the workspace shell
// snapshot, the activity stream, agent/session descriptors, and the command
// payload shapes shared between the React shell and the Tauri runtime. These
// are plain data shapes with no React or Tauri coupling.

export type ProjectFilter = string | null;
// The surface on stage. `dashboard` is Home (the whole workspace), `project-dashboard`
// is one project's overview (its topics intermingled, grouped by state), and
// `session-history` is one topic's overview. Together they form the zoom ladder
// Home -> Project -> Topic -> Session(terminal).
export type SurfaceMode =
  | 'remote'
  | 'dashboard'
  | 'project-dashboard'
  | 'terminal'
  | 'settings'
  | 'session-history';
export type AgentKind = 'claude_code' | 'codex_cli' | 'cortex_code';
export type CreationMode = 'project' | 'focus' | 'session' | null;

export interface RenderMetrics {
  mode: string;
  frames: number;
  framesReceived?: number;
  droppedFrames?: number;
  chunksRead?: number;
  cellsDrawn: number;
  elapsedMs: number;
  avgFrameMs: number;
  p95FrameMs: number;
  maxFrameMs: number;
  frontendFrameBatches?: number;
  coalescedFrames?: number;
  avgFramesPerBatch?: number;
  maxFramesPerBatch?: number;
  avgBatchPaintMs?: number;
  p95BatchPaintMs?: number;
  maxBatchPaintMs?: number;
  cellsPerSecond: number;
  bridgeMs?: number;
  outputBytes?: number;
  rustElapsedMs?: number;
  totalEmitMs?: number;
  avgEmitMs?: number;
  maxEmitMs?: number;
  avgInterEventMs?: number;
  p95InterEventMs?: number;
  maxInterEventMs?: number;
  childSuccess?: boolean;
  targetFrames?: number;
  terminalId?: string;
  rendererBackend?: string;
  paintSamples?: number;
  scrollPaintSamples?: number;
  avgPaintMs?: number;
  p95PaintMs?: number;
  maxPaintMs?: number;
  avgScrollPaintMs?: number;
  p95ScrollPaintMs?: number;
  maxScrollPaintMs?: number;
  rendererPaints?: number;
  rendererClears?: number;
  rendererRowsPainted?: number;
  rendererCellsPainted?: number;
  rendererGlyphsPainted?: number;
  rendererBlockGlyphsPainted?: number;
  rendererDrawCalls?: number;
  rendererRectDrawCalls?: number;
  rendererGlyphDrawCalls?: number;
  rendererBufferUploads?: number;
  rendererBufferUploadBytes?: number;
  glyphAtlasHits?: number;
  glyphAtlasMisses?: number;
  glyphAtlasUploads?: number;
  glyphAtlasResets?: number;
  maxRowsPerPaint?: number;
  maxCellsPerPaint?: number;
  terminalTraceEvents?: number;
  rendererMounts?: number;
  rendererMountStarts?: number;
  rendererDisposes?: number;
  terminalSurfaceChanges?: number;
  terminalLiveRowRequests?: number;
  terminalBufferCacheMisses?: number;
  terminalLiveBufferCacheMisses?: number;
  terminalFullPaints?: number;
  terminalPartialPaints?: number;
  maxRendererRows?: number;
}

export interface GhosttyFrameSequencePayload {
  frames: TerminalFrame[];
  output_bytes: number;
}

export interface StartSessionRequest {
  sessionId?: string | null;
  terminalId?: string;
  spawnSpec?: TerminalSpawnSpec;
  cols?: number;
  rows?: number;
  // Optional initial prompt to deliver to a freshly launched agent (dispatch).
  // The backend passes it to the CLI as a launch arg where supported, else
  // types it into the PTY once running.
  initialPrompt?: string;
}

export interface TerminalSpawnSpec {
  command: TerminalCommandSpec;
  cols: number;
  rows: number;
  title?: string | null;
  initialInput?: string | null;
}

export interface TerminalCommandSpec {
  program: string;
  args: string[];
  cwd: string;
  env: Record<string, string>;
}

export interface TerminalStreamStartedPayload {
  terminalId: string;
  targetFrames?: number | null;
  cols: number;
  rows: number;
}

export interface TerminalExitPayload {
  terminalId: string;
  framesEmitted: number;
  chunksRead: number;
  bytesRead: number;
  rustElapsedMs: number;
  totalEmitMs: number;
  avgEmitMs: number;
  maxEmitMs: number;
  childSuccess: boolean;
}

export interface TerminalFailedPayload {
  terminalId?: string;
  message?: string;
}

export interface WorkspaceShellSnapshot {
  workspace: ShellWorkspace;
  projects: ShellProject[];
  focuses: ShellFocus[];
  sessions: ShellSession[];
}

export type PermissionMode = 'ask' | 'auto' | 'bypass';
export type SandboxMode = 'agent_default' | 'on' | 'off';

export interface LaunchPolicy {
  permission?: PermissionMode | undefined;
  sandbox?: SandboxMode | undefined;
}

export interface ShellWorkspace {
  id: string;
  name: string;
  generalLabel: string;
  defaultLaunchPolicy: LaunchPolicy;
  // Agent CLIs the user has switched off. Absent/empty means all enabled.
  disabledAgentKinds?: AgentKind[];
  // Persisted light/dark appearance. The renderer seeds the live uiStore theme
  // from this on load, so the chosen mode survives restarts.
  theme: 'light' | 'dark';
  // Persisted default agent kind seeded into the new-session composer. Only a
  // starting value for the form; it does not affect existing sessions.
  defaultAgentKind: AgentKind;
  // Persisted terminal font size (CSS px). The renderer measures the cell from
  // this (and the configured monospace font) so cell size tracks the setting.
  // Absent (pre-migration / fresh) falls back to the default font size.
  terminalFontSize?: number;
  // Persisted left navigation panel width (CSS px). The shell seeds the layout
  // grid's first column from this so the rail reopens at the dragged width.
  // Absent (pre-migration / fresh) falls back to the default rail width.
  sidebarWidth?: number;
  // Opaque, frontend-owned UI view state (last selection, surface, sidebar
  // accordion) serialized as JSON, so the workspace reopens where the user left
  // it. Absent/null means "never saved" (seed the default view). See
  // PersistedNavState and useNavPersistence.
  navState?: string | null;
  // Opt-in "keep my Mac awake while tasks run". When on, the desktop app holds a
  // macOS power assertion while any session is alive so long-running tasks
  // survive the user walking away. Off by default; absent (pre-migration) means
  // off. macOS-only; ignored elsewhere.
  keepAwakeEnabled?: boolean;
  // Secondary opt-in that, with keepAwakeEnabled, also keeps the display on
  // instead of letting it sleep while the system stays awake. Off by default.
  keepDisplayAwake?: boolean;
  // Opt-in retro CRT post-process over the terminal (convex-glass warp + faint
  // vignette/aberration, plus a cranked variant for the loading sequences). Off
  // by default; absent (pre-migration) means off.
  crtEnabled?: boolean;
  // Whether on-device voice input affordances are shown. On by default (a
  // first-class feature); absent (pre-migration) means on. UI visibility only:
  // the speech model provisions eagerly on first launch regardless. macOS /
  // Apple-Silicon only.
  voiceEnabled?: boolean;
  // Transcription language hint: 'auto' (detect) or an ISO 639-1 code.
  voiceLanguage?: string;
  // Voice control style: press-and-hold (push-to-talk) vs a click toggle.
  // True (push-to-talk) by default.
  voicePushToTalk?: boolean;
  // Chosen microphone input device name for voice capture; absent/null uses the
  // system default input.
  voiceInputDevice?: string | null;
  // Global-shortcut accelerator (Tauri syntax) that opens the dispatch popup.
  // Absent (pre-migration) falls back to the default Cmd+Shift+Space.
  dispatchShortcut?: string;
  // Whether opening dispatch starts in voice mode (auto-listen) vs typed. On by
  // default; absent (pre-migration) means on.
  dispatchDefaultVoice?: boolean;
  // Saved dispatch-window position (physical px, top-left). Absent centers it.
  dispatchWindowX?: number | null;
  dispatchWindowY?: number | null;
  // Per-CLI launch setting: the CLIs that run in their own fullscreen
  // (alternate-screen) renderer inside Reverie's terminal (Claude Code, Codex).
  // Absent from the set means inline: Reverie forces the CLI's classic renderer
  // so the conversation stays in Reverie's own scrollback. Read at launch; takes
  // effect the next time a session of that CLI starts.
  fullscreenAgentKinds?: AgentKind[];
  // System notification preferences. Absent in hand-built fixtures.
  noticePreferences?: NoticePreferences;
}

// The navigation we persist so a reload or relaunch reopens the last view
// instead of resetting to the dashboard. Serialized into ShellWorkspace.navState
// (a backend column the domain stores verbatim). Sets are stored as arrays since
// JSON has no Set; creationMode is deliberately excluded (we never restore a
// half-finished creation flow).
export interface PersistedNavState {
  selectedProjectId: ProjectFilter;
  selectedFocusId: string | null;
  selectedSessionId: string | null;
  surfaceMode: SurfaceMode;
  collapsedProjectIds: string[];
  expandedFocusIds: string[];
  generalCollapsed: boolean;
}

export interface ShellProject {
  id: string;
  name: string;
  path: string;
  archived: boolean;
  // Position in the left-nav project list, for drag-to-reorder. The backend
  // always sends it; absent only in hand-built fixtures/tests (treated as 0).
  sortOrder?: number;
  // Computed by the backend on every snapshot: the project's folder is not on
  // disk right now and could not be auto-reconnected, so the UI shows a missing
  // -folder badge and the "Locate folder" repair. Absent/false means present.
  folderMissing?: boolean;
}

// Read-only git context for a project folder, computed by the backend (gix) and
// pushed over the `git_status_changed` event. A project's entry is `null` when
// its folder is not a git repository, so the UI can drop the repo strip and nav
// counts cleanly. Mirrors `reverie_core::git_status::RepoStatus`.
export interface RepoStatus {
  branch: string | null;
  detached: boolean;
  upstream: string | null;
  ahead: number;
  behind: number;
  dirty: DirtyStat;
  lastCommit: CommitSummary | null;
}

export interface DirtyStat {
  filesChanged: number;
  insertions: number;
  deletions: number;
}

export interface CommitSummary {
  subject: string;
  timeSeconds: number;
}

// The payload the backend emits per project on `git_status_changed`.
export interface GitStatusEventPayload {
  projectId: string;
  status: RepoStatus | null;
}

export interface ShellFocus {
  id: string;
  projectId?: string | null;
  title: string;
  description?: string | null;
  sortOrder: number;
  archived: boolean;
  // Topic-specific overrides of the workspace launch defaults.
  defaultLaunchPolicy?: LaunchPolicy | null;
}

export interface NativeSessionRef {
  kind: string;
  sessionId?: string | null;
  metadataPath?: string | null;
  adapterPayload?: unknown;
}

export interface ShellSession {
  id: string;
  focusId: string;
  // The automatic display title, derived live from the agent CLI's OSC terminal
  // title. Keeps tracking the CLI even when the user has pinned a custom name.
  title: string;
  // A user-chosen name that overrides `title` for display (set by renaming the
  // session). Absent/null means the session shows its automatic title; clearing
  // it ("Use automatic name") reveals the live one again. See agentTabLabel.
  customTitle?: string | null;
  agentKind: string;
  cwd: string;
  // Position within its focus (topic), for drag-to-reorder. The backend always
  // sends it; absent only in hand-built fixtures/tests (treated as 0).
  sortOrder?: number;
  nativeSessionRef?: NativeSessionRef | null;
  launchMode: 'new' | 'resume';
  launchPolicyOverride?: LaunchPolicy | null;
  status: 'not_started' | 'running' | 'exited' | 'restorable' | 'restore_failed';
  lastExitCode?: number | null;
  // Whether the user archived this session. Archived sessions leave Home and the
  // sidebar focus lists and live only in the focus's archived list (restorable
  // anytime). Closing a session archives it. A session is also *effectively*
  // archived (hidden the same way) when its focus or project is archived; that is
  // computed by ancestry (see domain/archive.ts), not stored, so restoring the
  // ancestor brings it back. Absent/false means not archived.
  archived?: boolean;
  // Persisted last-observed activity for this session (from the Cortex
  // filesystem watcher, eventually also Claude/Codex hooks). Seeds the
  // dashboard cortexActivity map on app start so state is visible immediately.
  latestActivity?: ActivityState | null;
  // When the user last viewed this session (ISO 8601, frontend clock). Compared
  // against the activity feed's last turn-completion time to derive the
  // `finished` ("Ready for you") state: a turn that completed after this, while
  // the session was off-screen, is unseen. Absent/null means never recorded
  // (treated as the epoch); the backend backfills existing rows on upgrade so a
  // fresh launch does not mass-badge long-finished sessions. See deriveSessionState.
  lastViewedAt?: string | null;
  // When this session last entered each meaningful state. The dashboards order
  // each status group by transition recency (most-recently-changed first); see
  // enteredCurrentStateAt / sortGroupByRecency. Backend-owned, rides the snapshot;
  // live updates arrive on the activity event. Absent in hand-built fixtures.
  stateTimeline?: SessionStateTimeline | null;
  // When the user marked this session for follow-up (ISO 8601, frontend clock),
  // or absent/null when not flagged. A durable, hand-placed version of the
  // transient `finished` ("Ready for you") signal: the user has seen the session
  // but is deliberately keeping it on their plate. Viewing does NOT clear it (the
  // whole point); the follow-up state is derived by comparing this against the
  // session's workingSince, so a reply (which starts a new turn) supersedes it.
  // See isFollowingUp / deriveSessionState.
  flaggedAt?: string | null;
  // When the user said they were done with this session for now (ISO 8601,
  // frontend clock), or absent/null. Drops it out of the sidebar's Now working
  // set (the `yourturn` state settles to `idle`) until its next turn, which
  // supersedes the marker. See isSetAside / deriveSessionState.
  setAsideAt?: string | null;
  // The catch-up "where we left off" summary generated when this session came to
  // rest while the user was away (the re-entry header). Backend-owned, rides the
  // snapshot and the session_record_changed event. Shown only while it still
  // describes the current rest (generatedForRestingSince === restingSince) and
  // the session is not working again; absent/null until the first unseen rest.
  // See ReentrySummary, useReentryHeader.
  reentrySummary?: ReentrySummary | null;
  // The agent's latest "please look at me", raised through the `attention`
  // bridge tool. Stored verbatim; it still stands until a turn starts after it
  // (the user replied), the user dismisses it, or the agent withdraws it. See
  // pendingAttention / deriveSessionState.
  attention?: SessionAttention | null;
}

// Mirrors reverie-core's SessionAttention.
export interface SessionAttention {
  // One line, in the agent's words: what it needs from you.
  message: string;
  // When the agent raised it (ISO 8601, desktop clock).
  raisedAt: string;
}

// Which "a session needs you" system notifications the user wants. Mirrors
// reverie-core's NoticePreferences; the backend owns the defaults.
export interface NoticePreferences {
  enabled: boolean;
  agentAttention: boolean;
  permission: boolean;
  question: boolean;
  errored: boolean;
  finished: boolean;
  sound: boolean;
}

// The model-written catch-up summary shown when returning to a session that
// finished while you were away. Mirrors reverie-core's ReentrySummary.
export interface ReentrySummary {
  fields: ReentrySummaryFields;
  // The session's stateTimeline.restingSince this summary was generated for. The
  // header is visible only while this still equals the session's current resting
  // marker; a new turn advances the marker and supersedes this summary.
  generatedForRestingSince: string;
  // The CLI whose completion engine produced it (snake_case, e.g. "codex_cli").
  cli: string;
  // Whether the user dismissed the header for this rest. A fresh summary for a
  // later rest resets this to false.
  dismissed?: boolean;
  schemaVersion?: number;
}

// The four things the re-entry header shows. Mirrors reverie-core's
// ReentrySummaryFields. See docs/product/core-experience/completions-and-reentry.md.
export interface ReentrySummaryFields {
  // The thread of work in one line.
  currentGoal: string;
  // The last two or three meaningful actions, newest last.
  whereWeLeftOff?: string[];
  // What is new since the user last looked, one line (absent when nothing notable).
  whatChanged?: string | null;
  // The exact thing being asked, when the session is blocked on the user.
  pendingDecision?: string | null;
}

// Reverie's record of when a session last entered each meaningful state. Mirrors
// reverie-core's SessionStateTimeline. Every field is an ISO 8601 string in the
// same format as ActivityState.updatedAt, or absent/null when not yet observed.
export interface SessionStateTimeline {
  // When the session record was created. Orders the `fresh` group.
  createdAt?: string | null;
  // When the agent last entered `working` (mid-turn). Orders the `active` group.
  workingSince?: string | null;
  // When the agent last came to rest (turn done / awaiting input / recoverable
  // error). Orders the `finished` ("Ready for you") group and feeds the idle key.
  restingSince?: string | null;
  // When the session last entered an attention state (a blocking ask, a hard
  // error, or a failed resume). Orders the `attention` group.
  blockedSince?: string | null;
  // When the session's process last exited into a resumable/ended state. Feeds
  // the idle key for sessions with no activity feed.
  exitedAt?: string | null;
}

// Mirrors reverie-core's ActivityStatus enum (snake_case wire format).
//   - awaiting_input    = turn ended, agent at the prompt, your move whenever.
//   - awaiting_permission = blocked mid-turn on a tool-permission gate.
//   - awaiting_response = blocked mid-turn on a question / plan approval the
//     agent raised (AskUserQuestion / ExitPlanMode / MCP elicitation). The turn
//     cannot proceed until you answer, and auto-approve does NOT clear it.
export type ActivityStatus =
  | 'working'
  | 'idle'
  | 'awaiting_input'
  | 'awaiting_permission'
  | 'awaiting_response'
  | 'done'
  | 'error';

export interface ActivityPermissionRequest {
  id: string;
  toolName: string;
  displaySummary: string;
  args?: unknown;
  requestedAt: string;
}

export interface ActivityError {
  category:
    | 'rate_limit'
    | 'authentication'
    | 'network'
    | 'context_overflow'
    | 'cancelled'
    | 'other';
  message: string;
  recoverable: boolean;
  occurredAt: string;
}

export interface ActivityState {
  version: number;
  sessionId: string;
  status: ActivityStatus;
  updatedAt: string;
  sequence: number;
  cwd: string;
  turn?: {
    id: string;
    status: 'running' | 'completed' | 'aborted';
    startedAt: string;
    endedAt?: string | null;
  } | null;
  activeTools?: {
    toolCallId: string;
    toolName: string;
    startedAt: string;
    displaySummary?: string | null;
    childTaskId?: string | null;
  }[];
  awaitingPermission?: ActivityPermissionRequest | null;
  lastError?: ActivityError | null;
}

// Payload shape from the Tauri `session_activity_changed` event. Matches the
// Rust `SessionActivityEvent` enum at apps/desktop/src-tauri/src/main.rs.
// One stream now carries Cortex (filesystem watcher) plus Claude and Codex
// (HTTP hook receiver) updates; the `source` discriminator says which.
export type SessionActivitySource = 'cortex_code' | 'claude_code' | 'codex_cli';
export type SessionActivityEventPayload =
  | {
      kind: 'updated';
      payload: {
        source: SessionActivitySource;
        nativeSessionId: string;
        state: ActivityState;
        // The session's state timeline as of this update, so the dashboards can
        // reorder a status group live without a snapshot refetch. Omitted when no
        // session owns this native id yet.
        stateTimeline?: SessionStateTimeline | null;
      };
    }
  | { kind: 'removed'; payload: { source: SessionActivitySource; nativeSessionId: string } };

export interface CreateProjectRequest {
  name: string;
  path: string;
}

export interface ProjectFolderSelection {
  name: string;
  path: string;
}

export interface SessionTerminalBinding {
  terminalId: string;
  remoteControlled?: boolean;
  inputArmed: boolean;
}

export interface SessionTerminalView {
  lastFrame: TerminalFrame | null;
  compositeFrame: TerminalFrame;
  scrollbackRows: TerminalRow[];
  rowCount: number;
  liveFollow: boolean;
}

export interface CreateFocusRequest {
  projectId: string | null;
  title: string;
  description?: string | null;
  defaultLaunchPolicy?: LaunchPolicy | null;
}

export interface CreateSessionRecordRequest {
  focusId: string;
  title: string;
  agentKind: AgentKind;
  cwd: string;
  launchPolicyOverride?: LaunchPolicy | null;
}

export interface AgentCliDetection {
  kind: AgentKind;
  displayName: string;
  executable?: string | null;
  candidates: string[];
  unavailableReason?: string | null;
  // Installed, discoverable and compatible with the launch policy.
  available: boolean;
  // User has this CLI switched on. Enabled by default; only an explicit
  // toggle-off in settings sets this false. A CLI must be both `available`
  // and `enabled` to be offered as a session agent.
  enabled: boolean;
}

// How to install one supported agent CLI, shown wherever a user is blocked
// because nothing is installed (the creation composer's agent picker and the
// Agents settings rows). Reverie does not install these for the user; it points
// the way. The fast path is a one-line package-manager command they can copy;
// the thorough path is a docs link with every install method. Either field can
// be absent for a CLI that lacks a public one-liner or a hosted page yet.
export interface AgentInstallGuide {
  kind: AgentKind;
  displayName: string;
  // A copy-and-run quick install (a global npm install today). Null when the
  // CLI has no single canonical one-liner to offer.
  quickInstall: { manager: string; command: string } | null;
  // Full installation docs (other install methods, auth, requirements). Empty
  // when no public page exists yet, in which case the UI omits the link.
  docsUrl: string;
  docsLabel: string;
}

export type PaletteEntry = { deviceName?: string } & (
  | {
      kind: 'remote';
      deviceId: string;
      topicId: string;
      sessionId?: string;
      agentKind?: AgentKind;
      title: string;
      breadcrumb: string;
      status?: string;
    }
  | {
      kind: 'focus';
      id: string;
      title: string;
      projectId: string | null;
      projectName: string | null;
      sessionCount: number;
    }
  | {
      kind: 'session';
      session: ShellSession;
      breadcrumb: string;
      activity: ActivityState | null;
    }
);

export type DashboardStatus = 'attention' | 'live' | 'recent';

// The user-facing lifecycle state a session is grouped under on Home and in the
// focus view. Derived from the live activity feed when present, the persisted
// record status otherwise. `archived` is handled separately (a filter, not a
// group), so it is not part of this set. Listed in the order the home renders
// them, top (most demanding of you) to bottom:
//   errored  = an unrecoverable error, or a failed restore: the agent is stuck
//              and cannot continue on its own. The loudest tier.
//   blocked  = the agent raised a blocking ask mid-turn (a tool permission gate,
//              or a question / plan approval) and cannot proceed until you answer.
//              Both errored and blocked mean "act now".
//   active   = the agent is mid-turn, actively working
//   finished = the agent finished a turn (or paused for input) while you were
//              NOT looking at it: "Ready for you, come take a look." The unseen
//              variant of idle, cleared by viewing the session. Reads quieter
//              than errored/blocked (act now); this is invitational.
//   followup = the user hand-flagged this session to come back to it ("Following
//              up"). The durable, user-applied counterpart to `finished`: it
//              survives viewing (unlike `finished`) and clears only when the user
//              replies (a new working turn) or clears the flag. Orthogonal to the
//              agent lifecycle, but rendered as its own rail, below `finished`.
//   yourturn = the session is at rest, you have seen the latest, and it is still
//              in play: its last turn was recent (IN_PLAY_WINDOW_MS) and you have
//              not marked it "done for now". The ball is in your court. It
//              settles to `idle` when the window passes or you set it aside.
//   idle     = the session is waiting for you and you have already seen the
//              latest, and it is no longer in play (dormant). Whether its process is still alive or has exited is
//              deliberately not surfaced: opening it re-attaches if live and
//              resumes if not, so both read the same to a user. `fresh` (never
//              launched) stays separate because there is no conversation to reopen yet.
export type SessionState =
  | 'errored'
  | 'blocked'
  | 'active'
  | 'finished'
  | 'followup'
  | 'yourturn'
  | 'idle'
  | 'fresh';

export type GlyphState = 'working' | 'attention' | 'error' | 'idle';
