//! Core domain and runtime boundaries for Reverie.
//!
//! This crate intentionally contains no Tauri UI code. The goal is to keep
//! Reverie's durable product model, agent adapters, and terminal contracts
//! testable and independent from whichever terminal renderer wins the v1 spike.

pub mod activity;
pub mod activity_persistence;
pub mod activity_reconciler;
pub mod activity_source;
pub mod agents;
pub mod approval;
pub mod attention;
pub mod bookmark;
pub mod bridge_protocol;
pub mod bridge_server;
pub mod claude_activity;
pub mod codex_hooks;
pub mod codex_rollout;
pub mod completion;
pub mod connection;
pub mod connection_repository;
pub mod connection_service;
pub mod cortex_state;
pub mod cortex_transcript;
pub mod dispatch;
pub mod domain;
pub mod git_status;
pub mod hook_config;
pub mod hook_server;
pub mod idle_policy;
pub mod local_ipc;
pub mod mailbox;
pub mod notice;
pub mod peer;
pub mod peer_endpoint;
pub mod pty;
pub mod reentry_context;
pub mod repository;
pub mod session_log;
pub mod session_supervision;
pub mod speech;
pub mod terminal;
pub mod time;
pub mod workspace_service;

pub use activity::{
    ActiveTool, ActivityError, ActivityEvent, ActivityEventKind, ActivityState, ActivityStatus,
    ActivityTurn, ErrorCategory, ExitReason, FinalExit, PermissionRequest, PermissionResolution,
    PermissionResolvedPayload, StatusChangedPayload, ToolCallEndedPayload, ToolCallStartedPayload,
    TurnEndedPayload, TurnOutcome, TurnStartedPayload, TurnStatus, TurnTrigger, parse_event,
    parse_events, parse_state,
};
pub use activity_source::{ActivitySourceKind, ActivityUpdate, Fidelity, SessionKey};
pub use agents::{
    AdapterDetection, AgentAdapter, CommandSpec, CortexAdapter, CortexSessionDiscovery,
    CortexSessionMetadata, DiscoveryContext, LaunchContext, find_claude_transcript_by_native_id,
    read_claude_reentry_context,
};
pub use approval::{ApprovalCapability, ApprovalDecision, ApprovalKey, ApprovalRegistry};
pub use bookmark::{BookmarkProvider, NoopBookmarkProvider};
pub use bridge_server::{
    BridgeSession, Clock, FixedClock, HandshakeOutcome, PROTOCOL_VERSION, SystemClock,
    dispatch_request, handle_handshake, serve_connection,
};
pub use codex_rollout::CodexLogSource;
pub use completion::{CompletionRequest, complete_structured, string_object_schema};
pub use connection::{
    Connection, ConnectionClosedBy, ConnectionId, ConnectionInitiator, ConnectionMessage,
    ConnectionPolicy, ConnectionStatus, ConnectionTransitionError, MessageId, PendingRequest,
    RequestId,
};
pub use connection_repository::{ConnectionRepository, InMemoryConnectionRepository};
pub use connection_service::{
    ConnectionCaller, ConnectionEvent, ConnectionObserver, ConnectionService, DecisionBy,
    PeerScope, PeerView, PolicyDecision, RegisteredSession, RequestOutcome, SessionAddress,
    WaitOutcome,
};
pub use cortex_state::CortexStateSource;
pub use cortex_transcript::{cortex_transcript_path, read_cortex_reentry_context};
pub use dispatch::{
    DISPATCH_CLASSIFY_TIMEOUT, DispatchRouting, DispatchScope, classify_dispatch, utility_model,
};
pub use domain::{
    AgentKind, Focus, NativeSessionRef, Project, ReentrySummary, ReentrySummaryFields, Session,
    SessionStateTimeline, SessionStatus, Workspace, WorkspaceSnapshot,
};
pub use git_status::{CommitSummary, DirtyStat, RepoStatus, compute_repo_status};
pub use hook_config::{WrittenHookConfig, hook_url, write_claude_settings};
pub use hook_server::{HookServerControl, HookServerHandle, HookSource, start_hook_server};
pub use reentry_context::{ReentryBudget, ReentryContext, ReentryEntry, ReentryRole};
pub use repository::{
    InMemoryWorkspaceRepository, PersistenceError, RepoResult, WorkspaceRepository,
};
pub use session_log::{
    CompositeLogSource, LogReadMode, SessionLogControl, SessionLogFold, SessionLogSource,
    SessionLogWatcher, start_session_log_watcher,
};
pub use speech::{
    CaptureId, CaptureSignal, EngineState, MicPermission, ProvisionPhase, TranscriptResult,
};
pub use terminal::{
    TerminalCell, TerminalCellStyle, TerminalColor, TerminalColors, TerminalCursor,
    TerminalCursorStyle, TerminalDirtyState, TerminalFrame, TerminalId, TerminalPosition,
    TerminalRow, TerminalSpawnSpec, TerminalUnderline,
};
pub use workspace_service::WorkspaceService;
