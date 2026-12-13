//! Shared, typed launch settings. The owner resolves these into agent-specific flags.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionMode {
    #[default]
    Ask,
    Auto,
    Bypass,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SandboxMode {
    AgentDefault,
    On,
    Off,
}

/// Permissions and containment inherit independently. At launch, an unset
/// permission mode means Ask and an unset sandbox means the CLI's default.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchPolicy {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission: Option<PermissionMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox: Option<SandboxMode>,
}

impl LaunchPolicy {
    pub fn inherit(self, parent: Self) -> Self {
        Self {
            permission: self.permission.or(parent.permission),
            sandbox: self.sandbox.or(parent.sandbox),
        }
    }
}
