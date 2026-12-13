//! Per-run authentication for the stdio MCP server and pre-turn hook.
use anyhow::{Context, Result, bail};
pub mod client;
pub mod mcp;
mod tools;
pub use client::{BridgeCallError, BridgeTransport, LocalBridgeTransport, handshake};

/// Three environment variables we read at startup.
pub mod env_vars {
    pub const SESSION_ID: &str = "REVERIE_SESSION_ID";
    pub const SESSION_SECRET: &str = "REVERIE_SESSION_SECRET";
    pub const BRIDGE_SOCK: &str = "REVERIE_BRIDGE_SOCK";
}

/// Resolved spawn environment. Shared by calls within one helper process.
#[derive(Clone)]
pub struct BridgeEnv {
    pub session_id: uuid::Uuid,
    pub secret: String,
    pub socket_path: std::path::PathBuf,
}

impl BridgeEnv {
    /// Read the three required env vars from the process environment.
    pub fn from_process_env() -> Result<Self> {
        let session_id = std::env::var(env_vars::SESSION_ID)
            .with_context(|| format!("{} not set", env_vars::SESSION_ID))?;
        let secret = std::env::var(env_vars::SESSION_SECRET)
            .with_context(|| format!("{} not set", env_vars::SESSION_SECRET))?;
        let socket = std::env::var(env_vars::BRIDGE_SOCK)
            .with_context(|| format!("{} not set", env_vars::BRIDGE_SOCK))?;
        Ok(Self {
            session_id: uuid::Uuid::parse_str(&session_id)
                .with_context(|| format!("{} is not a UUID", env_vars::SESSION_ID))?,
            secret,
            socket_path: std::path::PathBuf::from(socket),
        })
    }
}

pub fn ensure_bridge_env() -> Result<BridgeEnv> {
    let env = BridgeEnv::from_process_env()?;
    if env.secret.is_empty() {
        bail!("{} must not be empty", env_vars::SESSION_SECRET);
    }
    Ok(env)
}
