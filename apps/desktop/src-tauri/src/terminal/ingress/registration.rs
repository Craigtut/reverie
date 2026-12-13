//! Runtime-side registration. Secrets travel over private host IPC only.
use reverie_core::domain::SessionId;
use reverie_core::hook_server::{HookServerControl, HookSource};
use reverie_core::{ConnectionService, RegisteredSession, WorkspaceService};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tauri::{AppHandle, Manager};

use super::Targets;
use crate::bridge::BridgeInfo;
use crate::state::HookTokenRegistry;

#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct Registration {
    pub(super) hook: Option<(HookSource, String)>,
    #[cfg(target_os = "macos")]
    #[serde(default)]
    pub(crate) codex_wake: bool,
    pub(crate) bridge: Option<RegisteredSession>,
}

impl Registration {
    // The caller owns the current run or holds the launch barrier. Keep
    // registrations through transport loss, retire them before allowing reuse.
    pub fn release(app: &AppHandle, session_id: SessionId) {
        if let (Some(control), Some(registry)) = (
            app.try_state::<HookServerControl>(),
            app.try_state::<HookTokenRegistry>(),
        ) {
            if let Some((source, token)) = registry.take(session_id) {
                control.revoke_session(source, &token);
            }
        }
        if let Some(connections) = app.try_state::<Arc<ConnectionService>>() {
            connections.unregister_session(session_id);
        }
    }

    pub fn register_hook(
        &mut self,
        control: &HookServerControl,
        registry: &HookTokenRegistry,
        session_id: SessionId,
        source: HookSource,
        token: String,
    ) {
        install_hook(control, registry, session_id, source, &token);
        self.hook = Some((source, token));
    }

    pub fn restore(&self, app: &AppHandle, service: &WorkspaceService, session_id: SessionId) {
        if let (Some((source, token)), Some(control), Some(registry)) = (
            self.hook.as_ref(),
            app.try_state::<HookServerControl>(),
            app.try_state::<HookTokenRegistry>(),
        ) {
            install_hook(&control, &registry, session_id, *source, token);
        }
        if let (Some(session), Some(connections)) = (
            self.bridge.as_ref().filter(|s| s.session_id == session_id),
            app.try_state::<Arc<ConnectionService>>(),
        ) {
            let mut session = session.clone();
            if let Some(address) = service.snapshot().ok().and_then(|snapshot| {
                crate::commands::resolve_session_address(&snapshot, session_id)
            }) {
                session.address = address;
            }
            if service
                .is_agent_cli_enabled(session.address.agent_kind)
                .unwrap_or(false)
            {
                connections.register_session(session);
            }
        }
    }
}

fn install_hook(
    control: &HookServerControl,
    registry: &HookTokenRegistry,
    session_id: SessionId,
    source: HookSource,
    token: &str,
) {
    if let Some((previous, old_token)) = registry.replace(session_id, source, token.to_owned()) {
        if previous != source || old_token != token {
            control.revoke_session(previous, &old_token);
        }
    }
    control.register_session(source, token.to_owned(), session_id);
}

impl Targets {
    pub fn current(app: &AppHandle) -> Self {
        Self {
            hook_port: app.try_state::<HookServerControl>().map(|s| s.port),
            bridge_socket: app.try_state::<BridgeInfo>().map(|s| s.socket_path.clone()),
        }
    }
}
