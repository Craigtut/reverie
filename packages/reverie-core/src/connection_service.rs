//! Inter-agent connection business logic over a
//! [`ConnectionRepository`](crate::connection_repository::ConnectionRepository).
//!
//! Mirrors [`crate::workspace_service::WorkspaceService`] in shape: a concrete
//! struct over an `Arc<dyn ConnectionRepository>`, fully testable against
//! [`crate::connection_repository::InMemoryConnectionRepository`].
//!
//! The service owns the following state alongside persistent records.
//!
//! 1. The in-memory registry of currently-running registered sessions (their
//!    secrets and addresses) so peer lookups and authentication work without
//!    a round-trip to persistence. On restart, surviving session hosts
//!    register again as part of recovery.
//! 2. The configured workspace-level [`ConnectionPolicy`], evaluated at
//!    request time with the topic overrides for both participants.
//! 3. Coordination state for the long-poll accept/deny flow. Bridge calls
//!    block in [`ConnectionService::wait_for_decision`] on a [`Condvar`] that
//!    is signalled when the UI accepts or denies a request. The Condvar is
//!    paired with the `pending` mutex so waiters atomically release and
//!    re-acquire as required by `Condvar::wait_timeout`.
//! 4. Live routes for paired devices. The paired module owns the directory,
//!    conversation grants and delivery state. The device link carries typed
//!    events between services without forwarding bridge credentials.
//!
//! The full design lives in `docs/technical/inter-agent-connections.md`.

mod inbox;
mod paired;
mod policy;
mod wake;
use crate::mailbox::Collaboration;
use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
pub use wake::{WakeDriver, WakeResult, WakeStatus};

use crate::activity::ActivityStatus;
use crate::connection::{
    Connection, ConnectionClosedBy, ConnectionId, ConnectionInitiator, ConnectionMessage,
    ConnectionPolicy, ConnectionStatus, MessageId, RequestId,
};
use crate::connection_repository::ConnectionRepository;
use crate::domain::{AgentKind, FocusId, ProjectId, SessionId};
use crate::hook_server::HookPushSource;
use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};

/// Display address for a session, computed once at registration and held by
/// the service. The participant references in the persisted
/// [`Connection`] are by `SessionId` only; the address is the projection used
/// by banners, chips, panels, and activity-log entries.
///
/// Held in the in-memory registry rather than the persistent store because it
/// is derived from the live workspace snapshot. If the user renames a focus
/// or session, the desktop re-registers with the updated address.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionAddress {
    pub agent_kind: AgentKind,
    pub project_id: Option<ProjectId>,
    pub project_name: Option<String>,
    pub focus_id: FocusId,
    pub focus_title: String,
    pub session_title: String,
}

/// Identity record for a session known to be live. Registered at spawn,
/// removed at terminate. The `secret` field is the per-session token the
/// helper binary presents on the local socket; see the bridge protocol.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct RegisteredSession {
    pub session_id: SessionId,
    pub secret: String,
    pub address: SessionAddress,
}

/// View of a peer returned by [`ConnectionService::list_peers`] and
/// [`ConnectionService::peer_status`]. Computed live, never persisted.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerView {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_name: Option<String>,
    pub session_id: SessionId,
    pub address: SessionAddress,
    /// The peer's currently reported activity status, if any. Populated from
    /// the activity stream by the caller before passing to the bridge.
    #[serde(default)]
    pub current_activity: Option<ActivityStatus>,
    /// Optional short human-readable summary of what the peer is doing.
    #[serde(default)]
    pub current_summary: Option<String>,
    /// If the caller already has an open connection to this peer, its id.
    /// Useful for the bridge to detect duplicate `request_connection` calls.
    #[serde(default)]
    pub open_connection_id: Option<ConnectionId>,
}

/// Scope filter for peer enumeration. Defaults to `Focus` per the design
/// guardrail that agents see only their own focus's peers unless explicitly
/// widened.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeerScope {
    #[serde(alias = "topic")]
    Focus,
    Project,
    Workspace,
    Paired,
}

/// Decision the configured policy makes for a particular (caller, target)
/// pair. The caller is responsible for translating this into either an
/// immediate auto-allow or a user-facing request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyDecision {
    Allow,
    RequireDecision,
}

/// Outcome of [`ConnectionService::request_connection`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum RequestOutcome {
    /// Policy auto-allowed the request; the connection is already `Open`.
    Allowed { connection_id: ConnectionId },
    /// The user must decide. Bridge callers should
    /// [`ConnectionService::wait_for_decision`] on `request_id`.
    Pending {
        connection_id: ConnectionId,
        request_id: RequestId,
    },
    /// The two sessions already have an open connection. No new record was
    /// created; the existing one is returned for reuse.
    AlreadyOpen { connection_id: ConnectionId },
    /// The user explicitly blocked this initiator-target pair for a
    /// duration. The agent should not re-issue requests until the window
    /// elapses. `blockedUntilSecs` is a soft hint; the agent SHOULD wait at
    /// least that long.
    BlockedByPair {
        blocked_until_secs: u64,
        reason: String,
    },
}

/// Outcome of [`ConnectionService::wait_for_decision`]. `Timeout` means the
/// configured wall-clock window elapsed without a decision; the bridge may
/// return `pending(request_id)` to its caller and the agent may re-query via
/// [`ConnectionService::poll_decision`] on a later turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum WaitOutcome {
    Allowed { connection_id: ConnectionId },
    Denied,
    Timeout,
    Unknown,
}

/// Who or what made an accept/deny decision. The user case is the common
/// banner-click; `Policy` is used by auto-allow paths and by request expiry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecisionBy {
    User,
    Policy { reason: String },
}

/// Identity of the actor closing a connection. Distinct from
/// [`ConnectionClosedBy`] in `connection.rs` only at the API boundary:
/// callers describe their identity, the service maps to the persisted enum.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConnectionCaller {
    Session(SessionId),
    User,
    SessionEnded(SessionId),
    Policy(String),
}

impl ConnectionCaller {
    fn into_closed_by(self) -> ConnectionClosedBy {
        match self {
            ConnectionCaller::Session(session_id) => ConnectionClosedBy::Agent { session_id },
            ConnectionCaller::User => ConnectionClosedBy::User,
            ConnectionCaller::SessionEnded(session_id) => {
                ConnectionClosedBy::SessionEnded { session_id }
            }
            ConnectionCaller::Policy(reason) => ConnectionClosedBy::Policy { reason },
        }
    }
}

#[derive(Clone, Debug)]
enum PendingState {
    Waiting {
        connection_id: ConnectionId,
    },
    Decided {
        connection_id: ConnectionId,
        decision: DecisionResult,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DecisionResult {
    Allowed(ConnectionId),
    Denied,
}

/// Default rate-limit window for the "recent denial" detection used by the
/// UI to surface the "block further requests for N min" affordance.
pub const RECENT_DENIAL_WINDOW: Duration = Duration::from_secs(60 * 10);
/// Default block duration applied when the user opts into "block further
/// requests" on a repeated denial.
pub const DEFAULT_PAIR_BLOCK_DURATION: Duration = Duration::from_secs(60 * 10);

/// Per-(initiator, target) repeat-denial tracking. Held in-memory only:
/// rate-limit nudges do not need to survive a desktop restart, and a fresh
/// boot is a reasonable signal that the user wants a clean slate.
#[derive(Clone, Copy, Debug)]
struct PairDenialRecord {
    last_denied_at: Instant,
    block_until: Option<Instant>,
}

/// A change to [`ConnectionService`] state worth surfacing to the UI. The
/// desktop registers an observer (via [`ConnectionService::set_observer`]) that
/// translates these into Tauri events so the React banner and connection panels
/// stay live. Headless and test builds leave the observer unset; the
/// notifications are then dropped.
///
/// The observer also wakes mailbox readers after a commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConnectionEvent {
    /// The set of pending (awaiting-user-decision) requests changed: a request
    /// was created, accepted, or denied. Listeners re-read
    /// [`ConnectionService::list_pending_requests`].
    RequestsChanged,
    /// One connection's lifecycle state changed (opened or closed). Carries the
    /// affected id so a listener can refresh just that connection's panel.
    StateChanged { connection_id: ConnectionId },
}

/// Observer invoked synchronously on the thread performing a state change.
/// Implementations must be cheap and non-blocking (the desktop's just enqueues
/// a Tauri event) and must not call back into [`ConnectionService`].
pub type ConnectionObserver = Arc<dyn Fn(ConnectionEvent) + Send + Sync>;

pub struct ConnectionService {
    paired: Mutex<paired::Routes>,
    repo: Arc<dyn ConnectionRepository>,
    sessions: Mutex<HashMap<SessionId, RegisteredSession>>,
    settings: Mutex<Collaboration>,
    transitions: Mutex<()>,
    mailbox: inbox::Mailbox,
    wakes: wake::Scheduler,
    pending: Mutex<HashMap<RequestId, PendingState>>,
    pair_denials: Mutex<HashMap<(SessionId, SessionId), PairDenialRecord>>,
    decisions: Condvar,
    observer: Mutex<Option<ConnectionObserver>>,
    /// Receives agent `attention` calls. The bridge routes them here because it
    /// already authenticates the calling session; the handler owns the rest.
    attention: Mutex<Option<Arc<dyn crate::attention::AttentionHandler>>>,
}

/// Compare two byte strings without short-circuiting on the first mismatch, so
/// the time taken does not leak how many leading bytes of a presented bridge
/// secret were correct. Length is allowed to short-circuit: the secret length
/// is fixed, so it carries no useful signal.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

impl RegisteredSession {
    pub fn matches_secret(&self, secret: &str) -> bool {
        constant_time_eq(self.secret.as_bytes(), secret.as_bytes())
    }
}

impl ConnectionService {
    pub fn new(repo: Arc<dyn ConnectionRepository>) -> Self {
        Self {
            paired: Mutex::default(),
            settings: Mutex::new(
                repo.collaboration()
                    .unwrap_or_default()
                    .workspace_messaging(),
            ),
            repo,
            sessions: Mutex::new(HashMap::new()),
            transitions: Mutex::default(),
            mailbox: inbox::Mailbox::default(),
            wakes: Default::default(),
            pending: Mutex::new(HashMap::new()),
            pair_denials: Mutex::new(HashMap::new()),
            decisions: Condvar::new(),
            observer: Mutex::new(None),
            attention: Mutex::new(None),
        }
    }

    /// Register the handler for agent `attention` calls. Wired once at startup,
    /// before the bridge accepts connections; unset in tests and headless builds,
    /// where the call reports that attention is unavailable.
    pub fn set_attention_handler(&self, handler: Arc<dyn crate::attention::AttentionHandler>) {
        *self.attention.lock().expect("attention mutex") = Some(handler);
    }

    pub fn attention_handler(&self) -> Option<Arc<dyn crate::attention::AttentionHandler>> {
        self.attention.lock().expect("attention mutex").clone()
    }

    /// Register the observer that receives every [`ConnectionEvent`]. Replaces
    /// any prior observer. The desktop wires this once at startup (before the
    /// bridge accept loop goes live, so no request can race it); tests and
    /// headless builds leave it unset.
    pub fn set_observer(&self, observer: ConnectionObserver) {
        *self.observer.lock().expect("observer mutex") = Some(observer);
    }

    /// Fire the observer, if one is registered. Always called *after* the
    /// service's inner locks (`pending`, `sessions`, ...) have been released, so
    /// the observer can never deadlock against the mutation that triggered it.
    fn notify(&self, event: ConnectionEvent) {
        self.mailbox.changed();
        let observer = self.observer.lock().expect("observer mutex").clone();
        if let Some(observer) = observer {
            observer(event);
        }
    }

    // ---------------------------------------------------------------
    // Session registry
    // ---------------------------------------------------------------

    /// Register a live session. Called by the desktop at spawn and on any
    /// metadata refresh (title, focus, project rename). Replaces any prior
    /// registration for the same `session_id`, including the secret, so a
    /// re-launched session cannot reuse an old secret.
    pub fn register_session(&self, session: RegisteredSession) {
        let _transition = self.transitions.lock().unwrap();
        if self.effective_policy_for(&session.address) == ConnectionPolicy::Off {
            return;
        }
        if self
            .sessions
            .lock()
            .unwrap()
            .get(&session.session_id)
            .is_some_and(|s| !s.matches_secret(&session.secret))
        {
            self.retire_session(session.session_id);
        }
        let mut guard = self.sessions.lock().expect("sessions mutex");
        let same = guard
            .get(&session.session_id)
            .is_some_and(|old| old.matches_secret(&session.secret));
        self.paired.lock().unwrap().register(self, &session, same);
        if !same {
            self.mailbox.retire(session.session_id);
            self.wakes.register(&session);
        }
        guard.insert(session.session_id, session);
    }

    /// End this run's authority, including live invitations and open routes.
    pub fn unregister_session(&self, session_id: SessionId) {
        let _transition = self.transitions.lock().unwrap();
        self.retire_session(session_id);
    }
    fn retire_session(&self, session_id: SessionId) {
        let mut guard = self.sessions.lock().expect("sessions mutex");
        guard.remove(&session_id);
        self.mailbox.retire(session_id);
        self.wakes.retire(session_id);
        self.mailbox.changed();
        self.paired.lock().unwrap().unregister(self, session_id);
        drop(guard);
        if let Err(e) = self.retire_local(session_id) {
            eprintln!("Failed to retire conversations: {e}");
        }
    }

    /// Authenticate a (session_id, presented_secret) tuple. Returns
    /// `Ok(address)` if the registration matches; errors otherwise. The
    /// bridge calls this on every helper handshake.
    pub fn authenticate(&self, session_id: SessionId, secret: &str) -> Result<SessionAddress> {
        let guard = self.sessions.lock().expect("sessions mutex");
        let session = guard
            .get(&session_id)
            .ok_or_else(|| anyhow!("session {session_id} is not registered with the bridge"))?;
        if !session.matches_secret(secret) {
            bail!("session {session_id} presented an invalid bridge secret");
        }
        Ok(session.address.clone())
    }

    /// Currently registered sessions, in arbitrary order. For diagnostics.
    pub fn registered_session_count(&self) -> usize {
        let guard = self.sessions.lock().expect("sessions mutex");
        guard.len()
    }

    // ---------------------------------------------------------------
    // Peer discovery
    // ---------------------------------------------------------------

    pub fn list_peers(&self, caller: SessionId, scope: PeerScope) -> Result<Vec<PeerView>> {
        let sessions = self.sessions.lock().expect("sessions mutex");
        let caller_session = sessions
            .get(&caller)
            .ok_or_else(|| anyhow!("session {caller} is not registered with the bridge"))?
            .clone();

        if scope == PeerScope::Paired {
            drop(sessions);
            return Ok(self.paired.lock().unwrap().peers(caller));
        }
        let mut peers: Vec<PeerView> = Vec::new();
        for session in sessions.values() {
            if session.session_id == caller {
                continue;
            }
            if !scope_matches(scope, &caller_session.address, &session.address) {
                continue;
            }
            peers.push(PeerView {
                device_name: None,
                session_id: session.session_id,
                address: session.address.clone(),
                current_activity: None,
                current_summary: None,
                open_connection_id: None,
            });
        }
        drop(sessions);

        // Annotate with open-connection ids so the bridge can short-circuit
        // duplicate request_connection calls.
        let caller_connections = self.repo.list_connections_for(caller)?;
        for peer in &mut peers {
            if let Some(open) = caller_connections.iter().find(|c| {
                c.status == ConnectionStatus::Open
                    && c.involves(peer.session_id)
                    && c.involves(caller)
            }) {
                peer.open_connection_id = Some(open.id);
            }
        }

        // Stable ordering for tests and UI: by focus title, then session title.
        peers.sort_by(|a, b| {
            a.address
                .focus_title
                .to_lowercase()
                .cmp(&b.address.focus_title.to_lowercase())
                .then_with(|| {
                    a.address
                        .session_title
                        .to_lowercase()
                        .cmp(&b.address.session_title.to_lowercase())
                })
                .then_with(|| a.session_id.cmp(&b.session_id))
        });
        Ok(peers)
    }

    pub fn peer_status(&self, caller: SessionId, peer: SessionId) -> Result<Option<PeerView>> {
        let peers = self.list_peers(caller, PeerScope::Workspace)?;
        Ok(peers
            .into_iter()
            .chain(self.paired.lock().unwrap().peers(caller))
            .find(|view| view.session_id == peer))
    }

    // ---------------------------------------------------------------
    // Connection lifecycle
    // ---------------------------------------------------------------

    /// Open a connection on behalf of an agent. The configured policy
    /// determines whether this returns `Allowed` immediately or `Pending`
    /// requiring a user decision. If the pair already has an open
    /// connection, returns `AlreadyOpen` without modifying state.
    pub fn request_connection(
        &self,
        initiator: SessionId,
        target: SessionId,
        reason: impl Into<String>,
        now: impl Into<String>,
        expires_at: impl Into<String>,
    ) -> Result<RequestOutcome> {
        if initiator == target {
            bail!("cannot request a connection to your own session");
        }
        let (reason, now, expires_at) = (reason.into(), now.into(), expires_at.into());
        anyhow::ensure!(
            !reason.trim().is_empty() && reason.len() <= 2048,
            "Reason must be 1 to 2048 bytes"
        );
        let _transition = self.transitions.lock().unwrap();
        self.require_active(initiator)?;
        if let Some(outcome) = self.paired.lock().unwrap().request(
            self,
            initiator,
            target,
            &reason,
            &now,
            &expires_at,
        )? {
            return Ok(outcome);
        }
        let (caller_addr, target_addr) = {
            let sessions = self.sessions.lock().expect("sessions mutex");
            let caller = sessions
                .get(&initiator)
                .ok_or_else(|| anyhow!("session {initiator} is not registered"))?
                .clone();
            let target = sessions
                .get(&target)
                .ok_or_else(|| anyhow!("target session {target} is not registered"))?
                .clone();
            (caller.address, target.address)
        };

        self.require_active(target)?;
        // Deduplicate against any existing open or in-flight connection
        // between the pair. A concurrent second agent (or a slow one re-
        // issuing) must not stack a duplicate request.
        let existing = self.repo.list_connections_for(initiator)?;
        if let Some(open) = existing.iter().find(|c| {
            c.status == ConnectionStatus::Open && c.involves(initiator) && c.involves(target)
        }) {
            return Ok(RequestOutcome::AlreadyOpen {
                connection_id: open.id,
            });
        }

        // A `Requested` connection that is still `Waiting` in the in-memory map
        // is a genuine in-flight duplicate: return it so we don't stack a
        // second request. Any other `Requested` record for this pair is an
        // orphan from a previous app session, because the in-memory waiter
        // state and the requesting process are both gone. Left in place, an
        // orphan poisons everything downstream: dedup returns it (masking the
        // current policy, so auto-allow never applies and the TTL never
        // refreshes), the banner never shows it (the banner reads the in-memory
        // map), and `wait_for_decision` answers `Unknown`. So retire every
        // orphan and only dedup onto a live one.
        let mut live_pending: Option<(ConnectionId, RequestId)> = None;
        for conn in existing.iter().filter(|c| {
            c.status == ConnectionStatus::Requested && c.involves(initiator) && c.involves(target)
        }) {
            let Some(pending) = conn.pending_request.as_ref() else {
                continue;
            };
            let is_live = {
                let map = self.pending.lock().expect("pending mutex");
                matches!(
                    map.get(&pending.request_id),
                    Some(PendingState::Waiting { .. })
                )
            };
            if is_live && policy::expired(&pending.expires_at, &now) {
                self.deny_inner(
                    pending.request_id,
                    DecisionBy::Policy {
                        reason: "Expired".into(),
                    },
                    now.clone(),
                    Some("Expired".into()),
                )?;
            } else if is_live {
                live_pending = Some((conn.id, pending.request_id));
            } else {
                self.retire_orphaned_request(conn, &now)?;
            }
        }
        if let Some((connection_id, request_id)) = live_pending {
            return Ok(RequestOutcome::Pending {
                connection_id,
                request_id,
            });
        }

        // Pair-level block: if the user previously chose "block further
        // requests" on a repeat denial, requests against this pair are
        // auto-denied until the block window expires. The agent gets a
        // structured `BlockedByPair` outcome so it can back off cleanly.
        if let Some(until) = self.pair_block_until(initiator, target) {
            let block_label = format!(
                "blocked by user; rate-limit until +{}s",
                until.saturating_duration_since(Instant::now()).as_secs(),
            );
            return Ok(RequestOutcome::BlockedByPair {
                blocked_until_secs: until.saturating_duration_since(Instant::now()).as_secs(),
                reason: block_label,
            });
        }

        // Automatic opens need authorization from both scopes.
        let policy = self.effective_policy_for(&caller_addr);
        let decision = self.evaluate_policy_with(policy, &caller_addr, &target_addr);
        let target_policy = self.effective_policy_for(&target_addr);
        anyhow::ensure!(
            target_policy != ConnectionPolicy::Off,
            "Peer collaboration disabled"
        );
        let decision = if self.evaluate_policy_with(target_policy, &target_addr, &caller_addr)
            == PolicyDecision::Allow
        {
            decision
        } else {
            PolicyDecision::RequireDecision
        };

        match decision {
            PolicyDecision::Allow => {
                let mut conn = Connection::user_opened(initiator, target, reason, policy, now);
                conn.initiator = ConnectionInitiator::Agent {
                    session_id: initiator,
                    remote: None,
                };
                let conn_id = conn.id;
                self.repo.upsert_connection(&conn)?;
                self.notify(ConnectionEvent::StateChanged {
                    connection_id: conn_id,
                });
                Ok(RequestOutcome::Allowed {
                    connection_id: conn_id,
                })
            }
            PolicyDecision::RequireDecision => {
                let request_id = RequestId::new_v4();
                let conn = Connection::agent_requested(
                    initiator, target, reason, policy, request_id, now, expires_at,
                );
                let conn_id = conn.id;
                self.repo.upsert_connection(&conn)?;

                {
                    let mut pending = self.pending.lock().expect("pending mutex");
                    pending.insert(
                        request_id,
                        PendingState::Waiting {
                            connection_id: conn_id,
                        },
                    );
                }
                // The decision-required path is the one that drives the
                // accept/deny banner; this notify is what makes the banner
                // appear the moment an agent issues a `request_connection`.
                self.notify(ConnectionEvent::RequestsChanged);
                Ok(RequestOutcome::Pending {
                    connection_id: conn_id,
                    request_id,
                })
            }
        }
    }

    /// Retire a `Requested` connection left behind by a previous app session.
    /// Its in-memory waiter and the requesting process are gone, so it can
    /// never resolve on its own. Moving it to `Denied` (by policy) frees the
    /// pair for a fresh request under the current policy and clears it from the
    /// pending-request listing. Idempotent in effect: a connection that is no
    /// longer `Requested` (a concurrent decision raced us) is left untouched.
    fn retire_orphaned_request(&self, conn: &Connection, now: &str) -> Result<()> {
        let mut conn = conn.clone();
        if conn.status != ConnectionStatus::Requested {
            return Ok(());
        }
        let connection_id = conn.id;
        conn.deny(
            now.to_owned(),
            ConnectionClosedBy::Policy {
                reason: "request retired: left over from a previous app session".to_owned(),
            },
            Some("retired stale request".to_owned()),
        )?;
        self.repo.upsert_connection(&conn)?;
        self.notify(ConnectionEvent::StateChanged { connection_id });
        Ok(())
    }

    pub(crate) fn owns_request(&self, who: SessionId, id: RequestId) -> bool {
        let connection = match self.pending.lock().unwrap().get(&id) {
            Some(
                PendingState::Waiting { connection_id }
                | PendingState::Decided { connection_id, .. },
            ) => *connection_id,
            None => return false,
        };
        self.repo
            .get_connection(connection)
            .ok()
            .flatten()
            .is_some_and(|c| c.involves(who))
    }

    /// Block until the named request is decided or `timeout` elapses.
    /// Designed for the bridge's long-poll handler. Safe to call multiple
    /// times for the same `request_id`: subsequent calls observe the same
    /// `Decided` state and return immediately.
    pub fn wait_for_decision(&self, request_id: RequestId, timeout: Duration) -> WaitOutcome {
        let deadline = Instant::now() + timeout;
        let mut pending = self.pending.lock().expect("pending mutex");
        loop {
            match pending.get(&request_id) {
                Some(PendingState::Decided { decision, .. }) => {
                    return match decision {
                        DecisionResult::Allowed(id) => WaitOutcome::Allowed { connection_id: *id },
                        DecisionResult::Denied => WaitOutcome::Denied,
                    };
                }
                Some(PendingState::Waiting { .. }) => {
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    if remaining.is_zero() {
                        return WaitOutcome::Timeout;
                    }
                    let (next_pending, wait_result) = self
                        .decisions
                        .wait_timeout(pending, remaining)
                        .expect("condvar wait");
                    pending = next_pending;
                    if wait_result.timed_out() {
                        // Recheck once more in case the signal raced the timeout.
                        return match pending.get(&request_id) {
                            Some(PendingState::Decided {
                                decision: DecisionResult::Allowed(id),
                                ..
                            }) => WaitOutcome::Allowed { connection_id: *id },
                            Some(PendingState::Decided {
                                decision: DecisionResult::Denied,
                                ..
                            }) => WaitOutcome::Denied,
                            _ => WaitOutcome::Timeout,
                        };
                    }
                    // Spurious wake or signal arrived: loop and recheck.
                }
                None => return WaitOutcome::Unknown,
            }
        }
    }

    /// Non-blocking equivalent for use from agent re-query turns. Returns
    /// `None` if the request is still waiting on a user decision.
    pub fn poll_decision(&self, request_id: RequestId) -> Option<WaitOutcome> {
        let pending = self.pending.lock().expect("pending mutex");
        match pending.get(&request_id) {
            Some(PendingState::Decided { decision, .. }) => Some(match decision {
                DecisionResult::Allowed(id) => WaitOutcome::Allowed { connection_id: *id },
                DecisionResult::Denied => WaitOutcome::Denied,
            }),
            Some(PendingState::Waiting { .. }) => None,
            None => Some(WaitOutcome::Unknown),
        }
    }

    /// Accept a pending request. Promotes the underlying connection to
    /// `Open` and signals any long-poll waiter. Errors if the request is
    /// unknown or already resolved.
    pub fn accept_request(
        &self,
        request_id: RequestId,
        _by: DecisionBy,
        now: impl Into<String>,
    ) -> Result<ConnectionId> {
        let now: String = now.into();

        let transition = self.transitions.lock().unwrap();
        let connection_id = {
            let pending = self.pending.lock().expect("pending mutex");
            match pending.get(&request_id) {
                Some(PendingState::Waiting { connection_id }) => *connection_id,
                Some(PendingState::Decided { .. }) => {
                    bail!("request {request_id} has already been decided")
                }
                None => bail!("no such pending request: {request_id}"),
            }
        };

        let mut conn = self
            .repo
            .get_connection(connection_id)?
            .ok_or_else(|| anyhow!("connection {connection_id} disappeared from storage"))?;
        if conn
            .pending_request
            .as_ref()
            .is_some_and(|r| policy::expired(&r.expires_at, &now))
        {
            self.deny_inner(
                request_id,
                DecisionBy::Policy {
                    reason: "Expired".into(),
                },
                now,
                Some("Expired".into()),
            )?;
            bail!("Connection request expired")
        }
        if !conn.is_remote() {
            self.require_active(conn.participant_a)?;
            self.require_active(conn.participant_b)?;
        }
        if conn.is_remote() {
            self.paired
                .lock()
                .unwrap()
                .decide(self, connection_id, true, &now, None)?;
            return Ok(connection_id);
        }
        conn.accept(now)?;
        self.repo.upsert_connection(&conn)?;

        {
            let mut pending = self.pending.lock().expect("pending mutex");
            // Defensive: if a concurrent caller raced us, prefer the existing
            // Decided state over overwriting. Only commit when still Waiting.
            if matches!(
                pending.get(&request_id),
                Some(PendingState::Waiting { .. }) | None
            ) {
                pending.insert(
                    request_id,
                    PendingState::Decided {
                        connection_id,
                        decision: DecisionResult::Allowed(connection_id),
                    },
                );
            }
            self.decisions.notify_all();
        }
        // Both the banner (one fewer pending request) and any open-connection
        // panel (the connection just went Open) need to refresh.
        self.notify(ConnectionEvent::StateChanged { connection_id });
        self.notify(ConnectionEvent::RequestsChanged);
        drop(transition);
        self.flush_local(connection_id);
        Ok(connection_id)
    }

    /// Deny a pending request. Moves the underlying connection to `Denied`
    /// and signals any long-poll waiter.
    pub fn deny_request(
        &self,
        request_id: RequestId,
        by: DecisionBy,
        now: impl Into<String>,
        reason: Option<String>,
    ) -> Result<()> {
        let _transition = self.transitions.lock().unwrap();
        self.deny_inner(request_id, by, now.into(), reason)
    }

    fn deny_inner(
        &self,
        request_id: RequestId,
        by: DecisionBy,
        now: String,
        reason: Option<String>,
    ) -> Result<()> {
        let connection_id = {
            let pending = self.pending.lock().expect("pending mutex");
            match pending.get(&request_id) {
                Some(PendingState::Waiting { connection_id }) => *connection_id,
                Some(PendingState::Decided { .. }) => {
                    bail!("request {request_id} has already been decided")
                }
                None => bail!("no such pending request: {request_id}"),
            }
        };

        let mut conn = self
            .repo
            .get_connection(connection_id)?
            .ok_or_else(|| anyhow!("connection {connection_id} disappeared from storage"))?;
        if conn.is_remote() {
            return self
                .paired
                .lock()
                .unwrap()
                .decide(self, connection_id, false, &now, reason);
        }
        let closed_by = match by {
            DecisionBy::User => ConnectionClosedBy::User,
            DecisionBy::Policy { reason: r } => ConnectionClosedBy::Policy { reason: r },
        };
        conn.deny(now, closed_by, reason)?;
        let initiator = match &conn.initiator {
            ConnectionInitiator::Agent { session_id, .. } => Some(*session_id),
            ConnectionInitiator::User => None,
        };
        let other = initiator.and_then(|s| conn.other_participant(s));
        self.repo.upsert_connection(&conn)?;

        {
            let mut pending = self.pending.lock().expect("pending mutex");
            if matches!(
                pending.get(&request_id),
                Some(PendingState::Waiting { .. }) | None
            ) {
                pending.insert(
                    request_id,
                    PendingState::Decided {
                        connection_id,
                        decision: DecisionResult::Denied,
                    },
                );
            }
            self.decisions.notify_all();
        }

        // Track the (initiator, target) denial for the UI's repeat-denial
        // rate-limit affordance. Skip if the connection had no agent
        // initiator (which shouldn't happen for Requested connections, but
        // is defensive).
        if let (Some(source), Some(target)) = (initiator, other) {
            let mut pair_denials = self.pair_denials.lock().expect("pair_denials mutex");
            let entry = pair_denials
                .entry((source, target))
                .or_insert(PairDenialRecord {
                    last_denied_at: Instant::now(),
                    block_until: None,
                });
            entry.last_denied_at = Instant::now();
        }

        // Clear the banner card and refresh any panel showing this connection,
        // which just moved to Denied.
        self.notify(ConnectionEvent::StateChanged { connection_id });
        self.notify(ConnectionEvent::RequestsChanged);
        Ok(())
    }

    /// User-initiated open: skip the request flow and create the connection
    /// directly in `Open` state. Errors if the pair already has an open
    /// connection.
    pub fn user_open(
        &self,
        a: SessionId,
        b: SessionId,
        reason: impl Into<String>,
        now: impl Into<String>,
    ) -> Result<ConnectionId> {
        let _transition = self.transitions.lock().unwrap();
        self.require_active(a)?;
        self.require_active(b)?;
        if a == b {
            bail!("cannot open a connection to your own session");
        }
        {
            let sessions = self.sessions.lock().expect("sessions mutex");
            if !sessions.contains_key(&a) {
                bail!("session {a} is not registered");
            }
            if !sessions.contains_key(&b) {
                bail!("session {b} is not registered");
            }
        }
        let existing = self.repo.list_connections_for(a)?;
        if existing
            .iter()
            .any(|c| c.status == ConnectionStatus::Open && c.involves(a) && c.involves(b))
        {
            bail!("an open connection between these sessions already exists");
        }
        let conn = Connection::user_opened(a, b, reason, self.current_policy(), now);
        let id = conn.id;
        self.repo.upsert_connection(&conn)?;
        self.notify(ConnectionEvent::StateChanged { connection_id: id });
        Ok(id)
    }

    // ---------------------------------------------------------------
    // Messaging
    // ---------------------------------------------------------------

    /// Send a message from `caller` through an open connection.
    pub fn send_message(
        &self,
        caller: SessionId,
        connection_id: ConnectionId,
        body: impl Into<String>,
        now: impl Into<String>,
    ) -> Result<MessageId> {
        self.require_active(caller)?;
        let body = body.into();
        anyhow::ensure!(
            !body.trim().is_empty() && body.len() <= 32768,
            "Use 1 to 32768 bytes of message text"
        );
        let connection = self
            .repo
            .get_connection(connection_id)?
            .ok_or_else(|| anyhow!("no such connection: {connection_id}"))?;
        if !connection.is_open() {
            bail!(
                "cannot send through connection {connection_id}: status is {:?}",
                connection.status
            );
        }
        let peer = connection
            .other_participant(caller)
            .ok_or_else(|| anyhow!("session {caller} is not a participant of {connection_id}"))?;

        if connection.is_remote() {
            let confirmed = self.paired.lock().unwrap().send(
                self,
                connection_id,
                caller,
                body.into(),
                now.into(),
            )?;
            return confirmed
                .recv_timeout(Duration::from_secs(10))
                .map_err(|_| {
                    anyhow!("Delivery uncertain. Check the transcript before sending again.")
                });
        }
        self.require_active(peer)?;
        let message = ConnectionMessage::new(connection_id, caller, peer, body, now, 0);
        self.repo
            .commit_local(&message, None, self.wake_run(&message).as_deref())?;
        self.notify(ConnectionEvent::StateChanged { connection_id });
        Ok(message.id)
    }

    /// Read-only transcript fetch for a connection: every message regardless
    /// of direction or delivery state, in sequence order. Does **not** stamp
    /// `delivered_at`. Use this for UI panels and audit views; agents that
    /// want to claim delivery should call [`Self::pending_messages`].
    pub fn list_messages(
        &self,
        caller: SessionId,
        connection_id: ConnectionId,
        since_sequence: u64,
    ) -> Result<Vec<ConnectionMessage>> {
        let connection = self
            .repo
            .get_connection(connection_id)?
            .ok_or_else(|| anyhow!("no such connection: {connection_id}"))?;
        if !connection.involves(caller) {
            bail!("session {caller} is not a participant of {connection_id}");
        }
        Ok(self.repo.messages_after(connection_id, since_sequence)?)
    }

    /// Fetch messages addressed to `caller` on `connection_id` with sequence
    /// strictly greater than `since_sequence`. Marks each returned message
    /// delivered if it was not already.
    pub fn pending_messages(
        &self,
        caller: SessionId,
        connection_id: ConnectionId,
        since_sequence: u64,
        now: impl Into<String>,
    ) -> Result<Vec<ConnectionMessage>> {
        let connection = self
            .repo
            .get_connection(connection_id)?
            .ok_or_else(|| anyhow!("no such connection: {connection_id}"))?;
        if !connection.involves(caller) {
            bail!("session {caller} is not a participant of {connection_id}");
        }
        if connection.is_remote() && !self.paired.lock().unwrap().recipient(connection_id, caller) {
            bail!("session {caller} is not a participant of a live paired connection");
        }
        let now: String = now.into();
        let messages = self.repo.messages_after(connection_id, since_sequence)?;
        let mut inbound = Vec::new();
        let mut bytes = 0;
        for message in messages {
            if message.to_session != caller {
                continue;
            }
            bytes += serde_json::to_vec(&message)?.len() + 64;
            if bytes > 800_000 || inbound.len() >= 32 {
                break;
            }
            let mut stamped = message.clone();
            if stamped.delivered_at.is_none() {
                self.repo.mark_message_delivered(message.id, &now)?;
                stamped.delivered_at = Some(now.clone());
            }
            inbound.push(stamped);
        }
        Ok(inbound)
    }

    // ---------------------------------------------------------------
    // Closure
    // ---------------------------------------------------------------

    /// Close an `Open` connection. Errors if the connection is not currently
    /// open. Callers that want to clean up a session-end automatically should
    /// pass [`ConnectionCaller::SessionEnded`].
    pub fn close(
        &self,
        caller: ConnectionCaller,
        connection_id: ConnectionId,
        now: impl Into<String>,
        reason: Option<String>,
    ) -> Result<()> {
        let _transition = self.transitions.lock().unwrap();
        self.close_inner(caller, connection_id, now.into(), reason)
    }

    fn close_inner(
        &self,
        caller: ConnectionCaller,
        connection_id: ConnectionId,
        now: String,
        reason: Option<String>,
    ) -> Result<()> {
        let mut connection = self
            .repo
            .get_connection(connection_id)?
            .ok_or_else(|| anyhow!("no such connection: {connection_id}"))?;
        // Authorization: only a participant, the user, or the system may close.
        if let ConnectionCaller::Session(session_id) = caller {
            if !connection.involves(session_id) {
                bail!("session {session_id} is not a participant of {connection_id}");
            }
        }
        if connection.is_remote() {
            return self.paired.lock().unwrap().close(
                self,
                connection_id,
                caller,
                now.into(),
                reason,
            );
        }
        connection.close(now, caller.into_closed_by(), reason)?;
        self.repo.upsert_connection(&connection)?;
        self.notify(ConnectionEvent::StateChanged { connection_id });
        Ok(())
    }

    // ---------------------------------------------------------------
    // Lookups
    // ---------------------------------------------------------------

    pub fn get_connection(&self, id: ConnectionId) -> Result<Option<Connection>> {
        let mut record = self.repo.get_connection(id)?;
        if let Some(c) = record.as_mut() {
            self.retire_stale_route(c);
        }
        Ok(record)
    }

    pub fn list_connections_for(&self, session: SessionId) -> Result<Vec<Connection>> {
        let mut records = self.repo.list_connections_for(session)?;
        for c in &mut records {
            self.retire_stale_route(c);
        }
        Ok(records)
    }

    // A runtime restart invalidates any live grant. Keep the transcript
    // readable, but never infer a routable connection from a database row.
    fn retire_stale_route(&self, conn: &mut Connection) {
        if !conn.is_remote() || self.paired.lock().unwrap().active(conn.id) {
            return;
        }
        use crate::bridge_server::{Clock, SystemClock};
        let reason = ConnectionClosedBy::Policy {
            reason: "Paired session ended".to_owned(),
        };
        match conn.status {
            ConnectionStatus::Open => {
                let _ = conn.close(SystemClock.now_iso8601(), reason, None);
            }
            ConnectionStatus::Requested => {
                let _ = conn.deny(SystemClock.now_iso8601(), reason, None);
            }
            _ => (),
        }
    }

    // ---------------------------------------------------------------
    // Pair-level rate-limit (Phase 7)
    // ---------------------------------------------------------------

    /// True if `(source, target)` was denied within [`RECENT_DENIAL_WINDOW`].
    /// The UI calls this when rendering a connection-request banner: a true
    /// return surfaces the extra "block further requests" affordance.
    pub fn pair_recently_denied(&self, source: SessionId, target: SessionId) -> bool {
        let guard = self.pair_denials.lock().expect("pair_denials mutex");
        guard
            .get(&(source, target))
            .map(|record| record.last_denied_at.elapsed() < RECENT_DENIAL_WINDOW)
            .unwrap_or(false)
    }

    /// Block this pair from issuing new requests for `duration`. Used by the
    /// UI when the user clicks "block further requests" on a repeat-denial
    /// banner. Any in-flight request is unaffected.
    pub fn block_pair_for(&self, source: SessionId, target: SessionId, duration: Duration) {
        let mut guard = self.pair_denials.lock().expect("pair_denials mutex");
        let entry = guard.entry((source, target)).or_insert(PairDenialRecord {
            last_denied_at: Instant::now(),
            block_until: None,
        });
        entry.block_until = Some(Instant::now() + duration);
    }

    /// Clear any active block (and recent-denial memory) for a pair. The UI
    /// uses this from a "forget rate-limit" admin gesture; not exposed by
    /// default.
    pub fn clear_pair_block(&self, source: SessionId, target: SessionId) {
        let mut guard = self.pair_denials.lock().expect("pair_denials mutex");
        guard.remove(&(source, target));
    }

    fn pair_block_until(&self, source: SessionId, target: SessionId) -> Option<Instant> {
        let guard = self.pair_denials.lock().expect("pair_denials mutex");
        guard
            .get(&(source, target))
            .and_then(|record| record.block_until)
            .filter(|&until| until > Instant::now())
    }

    /// Every connection currently in `Requested` status. The UI uses this to
    /// render outstanding accept/deny banners; the pending request id can be
    /// extracted from `connection.pending_request`.
    pub fn list_pending_requests(&self) -> Result<Vec<Connection>> {
        let pending_ids: Vec<ConnectionId> = {
            let pending = self.pending.lock().expect("pending mutex");
            pending
                .values()
                .filter_map(|state| match state {
                    PendingState::Waiting { connection_id } => Some(*connection_id),
                    PendingState::Decided { .. } => None,
                })
                .collect()
        };
        let mut out = Vec::with_capacity(pending_ids.len());
        for id in pending_ids {
            if let Some(connection) = self.repo.get_connection(id)? {
                if connection.status == ConnectionStatus::Requested
                    && (!connection.is_remote() || self.paired.lock().unwrap().approvable(id))
                {
                    out.push(connection);
                }
            }
        }
        Ok(out)
    }
}

fn scope_matches(scope: PeerScope, caller: &SessionAddress, peer: &SessionAddress) -> bool {
    match scope {
        PeerScope::Focus => caller.focus_id == peer.focus_id,
        PeerScope::Project => caller.project_id == peer.project_id,
        PeerScope::Workspace => true,
        PeerScope::Paired => false,
    }
}

impl HookPushSource for ConnectionService {
    fn observe_claude(&self, id: SessionId, event: crate::hook_server::DeliveryEvent) {
        if let Err(err) = self.claude_event(id, event) {
            eprintln!("[reverie-bridge] could not update delivery pause for {id}: {err}");
        }
    }
    fn pre_turn_nudge_for(&self, session: SessionId) -> String {
        self.inbox_notice(session).unwrap_or_default()
    }
}
#[cfg(test)]
mod tests;
