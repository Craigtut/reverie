use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[cfg(windows)]
pub(crate) mod windows;

use crate::approval::ApprovalCapability;
use crate::domain::{
    AgentKind, LaunchMode, LaunchPolicy, NativeSessionRef, PermissionMode, SandboxMode, Session,
    SessionId,
};
use crate::reentry_context::{ReentryBudget, ReentryContext, ReentryEntry, ReentryRole};
use crate::terminal::TerminalSpawnSpec;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CommandSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: BTreeMap<String, String>,
}

impl CommandSpec {
    pub fn new(program: impl Into<PathBuf>, cwd: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            cwd: cwd.into(),
            env: BTreeMap::new(),
        }
    }

    pub fn with_arg(mut self, arg: impl Into<String>) -> Self {
        self.args.push(arg.into());
        self
    }

    pub fn with_args(mut self, args: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct LaunchContext {
    pub session_id: SessionId,
    pub cwd: PathBuf,
    pub launch_policy: LaunchPolicy,
    pub model: Option<String>,
    pub executable_path: Option<PathBuf>,
    /// A native session id Reverie minted for a brand-new launch, to be passed
    /// to the CLI so Reverie owns the Reverie-session <-> CLI-session pairing
    /// from t=0 instead of guessing it from the filesystem afterward. Only set
    /// for new launches of adapters that report [`AgentAdapter::mints_new_session_id`];
    /// it is left `None` on resume and ignored by adapters that cannot accept an
    /// injected id.
    pub new_session_id: Option<String>,
}

/// Inputs for adapter-driven native-session discovery after a launch.
/// `agent_home` is the CLI's home directory (e.g. `CORTEX_HOME`), resolved by
/// the shell so core stays free of environment lookups for it.
#[derive(Clone, Debug, Default)]
pub struct DiscoveryContext {
    pub cwd: PathBuf,
    pub launched_after_ms: Option<i64>,
    pub agent_home: Option<PathBuf>,
    /// Native session ids already owned by a *different* Reverie session.
    /// Filesystem discovery matches sessions by cwd + newest mtime, which cannot
    /// tell apart several sessions of the same CLI running in one folder (a
    /// first-class supported scenario). Without this exclusion, a launching
    /// session adopts whichever sibling most recently wrote its transcript and
    /// both then `--resume` into one conversation. Scanners skip any candidate
    /// in this set so they bind only to an unclaimed (i.e. this launch's) file.
    pub claimed_native_ids: BTreeSet<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdapterDetection {
    Available { executable: PathBuf },
    Missing { candidates: Vec<String> },
}

impl AdapterDetection {
    pub fn is_available(&self) -> bool {
        matches!(self, Self::Available { .. })
    }

    pub fn executable(&self) -> Option<&PathBuf> {
        match self {
            Self::Available { executable } => Some(executable),
            Self::Missing { .. } => None,
        }
    }
}

pub trait AgentAdapter: Send + Sync {
    fn kind(&self) -> AgentKind;
    fn display_name(&self) -> &'static str;
    fn executable_candidates(&self) -> &'static [&'static str];

    fn detect(&self) -> AdapterDetection {
        match find_executable(self.executable_candidates()) {
            Some(executable) => AdapterDetection::Available { executable },
            None => AdapterDetection::Missing {
                candidates: self
                    .executable_candidates()
                    .iter()
                    .map(|s| (*s).to_owned())
                    .collect(),
            },
        }
    }

    fn build_new_command(&self, ctx: &LaunchContext) -> Result<CommandSpec>;

    fn build_resume_command(
        &self,
        ctx: &LaunchContext,
        native: &NativeSessionRef,
    ) -> Result<CommandSpec>;

    /// Whether this adapter can be told to use a Reverie-minted session id for a
    /// brand-new session, so the pairing is injected at spawn instead of guessed
    /// from disk afterward. Adapters that support it read
    /// [`LaunchContext::new_session_id`] in [`AgentAdapter::build_new_command`].
    ///
    /// Defaults to false: the CLI generates its own id and Reverie captures it
    /// through a token-bound hook (Claude/Codex SessionStart) or, only as a last
    /// resort, a folder scan. Claude Code overrides this to true (`--session-id`).
    fn mints_new_session_id(&self) -> bool {
        false
    }

    /// Whether a brand-new interactive launch can take the user's initial prompt
    /// as a trailing positional argument (`claude "<prompt>"`, `codex
    /// "<prompt>"`), which submits it on startup. Adapters that report `true`
    /// get the dispatch prompt appended to their new-session command; adapters
    /// that report `false` (e.g. Cortex, whose CLI rejects positional args)
    /// receive it via [`TerminalSpawnSpec::initial_input`] instead, typed into
    /// the PTY after the session starts. Defaults to false.
    fn supports_initial_prompt_arg(&self) -> bool {
        false
    }

    /// Whether this CLI has its own fullscreen (alternate-screen) renderer that
    /// Reverie can switch on or off per launch (see
    /// [`crate::domain::Workspace::fullscreen_agent_kinds`]). Defaults to false.
    fn supports_fullscreen_toggle(&self) -> bool {
        false
    }

    /// Express the fullscreen choice on a launch command, new or resume. Only
    /// called for adapters that report [`AgentAdapter::supports_fullscreen_toggle`].
    /// Adapters set the choice in both directions so it overrides the CLI's own
    /// saved renderer setting and the launch is deterministic.
    fn apply_fullscreen_preference(&self, command: &mut CommandSpec, fullscreen: bool) {
        let _ = (command, fullscreen);
    }

    /// Discover the native session this CLI created for `ctx.cwd`, if any.
    /// Defaults to no discovery: adapters that record sessions on disk override
    /// this (Cortex via `meta.json`, Claude via its transcript scanner; Codex's
    /// rollout reader lands with the Phase 2 watcher). The caller only persists
    /// the returned ref; it does not interpret it.
    fn discover_native_session(&self, ctx: &DiscoveryContext) -> Result<Option<NativeSessionRef>> {
        let _ = ctx;
        Ok(None)
    }

    /// Extra CLI arguments that attach Reverie's externally-written per-session
    /// hook config file to this launch, given the path it was written to.
    ///
    /// Defaults to none: a CLI is either observed through its own on-disk state
    /// (Cortex) or attaches hooks by a different mechanism. Claude Code overrides
    /// this to pass `--settings <path>`, which merges the file on top of the
    /// user's settings for this run only, without redirecting the config or
    /// credential home. Pure: the shell owns writing the file and minting the
    /// token; the adapter only knows the flag.
    fn hook_config_args(&self, config_file: &Path) -> Vec<String> {
        let _ = config_file;
        Vec::new()
    }

    /// What this adapter can do when its agent blocks on a tool-permission
    /// request (see [`crate::approval`] and the approval-cards design). Defaults
    /// to [`ApprovalCapability::None`]: a new CLI shows as blocked and the user
    /// opens the terminal until its decision channel is wired. Claude, Codex, and
    /// Cortex override this to [`ApprovalCapability::AnswerFromCard`].
    fn approval_capability(&self) -> ApprovalCapability {
        ApprovalCapability::None
    }

    /// Turn a raw OSC terminal title this CLI emitted into a displayable session
    /// label, or `None` when it is just the CLI's default (its own name or the
    /// working folder) or pure status decoration not worth showing.
    ///
    /// The default handles every CLI we ship: it strips the leading animated
    /// status/spinner glyphs CLIs prefix their title with while working (see
    /// [`is_status_decoration`]) and suppresses the product/folder defaults.
    /// `folder_name` is the session's working-directory basename. This is the
    /// per-CLI plug-in point: a future CLI with a non-standard title scheme can
    /// override it. Pure: no IO, no terminal knowledge.
    fn normalize_title(&self, raw: &str, folder_name: &str) -> Option<String> {
        meaningful_title(clean_title(raw), folder_name, self.display_name())
    }
}

/// Inclusive codepoint ranges of the glyphs CLIs animate at the start of their
/// terminal title while they work. None of these ever begins a human-meaningful
/// label, so [`clean_title`] strips a leading run of them.
///
/// This is deliberately family-wide rather than a list of the exact frames a CLI
/// ships today: agent CLIs change their spinner between releases (Claude has run
/// braille, a dingbat asterisk, and now half-filled circles), and any frame we do
/// not know about leaks animated junk into the session label. Covering the whole
/// block a spinner is drawn from means the next redesign needs no code change.
/// Add generic decoration here so every adapter (and future CLI) benefits; keep
/// only truly CLI-specific title quirks in a per-adapter `normalize_title`.
const STATUS_DECORATION_RANGES: &[(char, char)] = &[
    ('\u{00B7}', '\u{00B7}'),   // · middle dot (Claude's dimmest spinner frame)
    ('\u{2022}', '\u{2022}'),   // • bullet
    ('\u{2190}', '\u{2199}'),   // ← ↑ → ↓ ↖ ↗ ↘ ↙ arrow spinners
    ('\u{21BA}', '\u{21BB}'),   // ↺ ↻ rotation spinners
    ('\u{2217}', '\u{2219}'),   // ∗ asterisk operator, ∙ bullet operator
    ('\u{22C5}', '\u{22C5}'),   // ⋅ dot operator
    ('\u{231A}', '\u{231B}'),   // ⌚ ⌛ watch, hourglass
    ('\u{23F0}', '\u{23F3}'),   // ⏰ ⏱ ⏲ ⏳ clocks, timers, flowing hourglass
    ('\u{2580}', '\u{259F}'),   // Block Elements: bar spinners (▁▂▃, ▖▘▝▗)
    ('\u{25A0}', '\u{25FF}'),   // Geometric Shapes: ◐◑◒◓ half circles, ●○ dots, ◴◷ quadrants
    ('\u{2605}', '\u{2606}'),   // ★ ☆ stars
    ('\u{2722}', '\u{2727}'),   // dingbat crosses ✢ ✣ ✤ ✥ ✦ ✧
    ('\u{2731}', '\u{2749}'),   // dingbat asterisks and sparkles: ✳ ✶ ✻ ✽ (Claude), ❄ ❈
    ('\u{2800}', '\u{28FF}'),   // Braille Patterns: spinner frames (Claude, Codex)
    ('\u{1F311}', '\u{1F318}'), // moon-phase spinners (new moon through waning crescent)
    ('\u{1F550}', '\u{1F567}'), // clock-face spinners (whole and half hours)
];

/// Invisible codepoints that ride along with decoration (emoji presentation
/// selectors, zero-width joiners). Stripped in the same leading run so a frame
/// written as an emoji plus a variation selector leaves nothing behind.
fn is_invisible_marker(c: char) -> bool {
    matches!(
        c,
        '\u{200B}'..='\u{200D}' | '\u{2060}' | '\u{FE0E}' | '\u{FE0F}'
    )
}

/// Whether `c` is animated status decoration rather than part of the title text.
fn is_status_decoration(c: char) -> bool {
    is_invisible_marker(c)
        || STATUS_DECORATION_RANGES
            .iter()
            .any(|(first, last)| c >= *first && c <= *last)
}

/// Strip a leading run of status decoration and whitespace from `raw`, then trim
/// the remainder. Only the leading run is stripped, so interior punctuation in a
/// real title (a `·`, a path slash) is preserved.
fn clean_title(raw: &str) -> &str {
    raw.trim_start_matches(|c: char| c.is_whitespace() || is_status_decoration(c))
        .trim()
}

/// A cleaned title is worth displaying only when it is non-empty and not just the
/// CLI's own name or the working folder (the values CLIs emit by default). Folder
/// comparison is case-insensitive; the product name match is exact.
fn meaningful_title(cleaned: &str, folder_name: &str, display_name: &str) -> Option<String> {
    #[cfg(windows)]
    if windows::is_executable_title(cleaned) {
        return None;
    }
    if cleaned.is_empty()
        || cleaned == display_name
        || cleaned.eq_ignore_ascii_case(folder_name.trim())
    {
        None
    } else {
        Some(cleaned.to_owned())
    }
}

/// Resolve the per-CLI title rule for `kind` and normalize a raw OSC title into a
/// displayable session label, or `None` when the CLI is showing its default or
/// decoration. The terminal runtime calls this so normalization stays in the
/// domain layer (the worker never special-cases a CLI itself).
pub fn derive_session_title(kind: AgentKind, raw: &str, folder_name: &str) -> Option<String> {
    built_in_adapters()
        .into_iter()
        .find(|adapter| adapter.kind() == kind)
        .and_then(|adapter| adapter.normalize_title(raw, folder_name))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CortexSessionMetadata {
    pub id: String,
    pub mode: Option<String>,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub cwd: PathBuf,
    pub created_at: Option<i64>,
    pub updated_at: Option<i64>,
    #[serde(flatten)]
    pub adapter_payload: BTreeMap<String, serde_json::Value>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CortexSessionDiscovery {
    pub metadata_path: PathBuf,
    pub metadata: CortexSessionMetadata,
}

impl CortexSessionMetadata {
    pub fn from_json(encoded: &str) -> Result<Self> {
        serde_json::from_str(encoded).context("failed to decode Cortex session metadata")
    }

    pub fn metadata_path(cortex_home: impl AsRef<Path>, session_id: &str) -> PathBuf {
        cortex_home
            .as_ref()
            .join("sessions")
            .join(session_id)
            .join("meta.json")
    }

    pub fn discover_latest_for_cwd(
        cortex_home: impl AsRef<Path>,
        cwd: impl AsRef<Path>,
        launched_after_ms: Option<i64>,
        claimed_native_ids: &BTreeSet<String>,
    ) -> Result<Option<CortexSessionDiscovery>> {
        let sessions_dir = cortex_home.as_ref().join("sessions");
        if !sessions_dir.exists() {
            return Ok(None);
        }

        let mut best: Option<CortexSessionDiscovery> = None;
        for entry in fs::read_dir(&sessions_dir).with_context(|| {
            format!(
                "failed to read Cortex sessions directory at {}",
                sessions_dir.display()
            )
        })? {
            let entry = entry.with_context(|| {
                format!(
                    "failed to inspect Cortex session entry under {}",
                    sessions_dir.display()
                )
            })?;
            let metadata_path = entry.path().join("meta.json");
            if !metadata_path.is_file() {
                continue;
            }

            let encoded = match fs::read_to_string(&metadata_path) {
                Ok(encoded) => encoded,
                Err(_) => continue,
            };
            let metadata = match Self::from_json(&encoded) {
                Ok(metadata) => metadata,
                Err(_) => continue,
            };

            if !same_logical_path(&metadata.cwd, cwd.as_ref()) {
                continue;
            }
            // Never adopt a native id another Reverie session already owns.
            if claimed_native_ids.contains(&metadata.id) {
                continue;
            }

            let timestamp = metadata
                .updated_at
                .or(metadata.created_at)
                .unwrap_or_default();
            if let Some(min_timestamp) = launched_after_ms {
                if timestamp < min_timestamp {
                    continue;
                }
            }

            let should_replace = best
                .as_ref()
                .map(|current| {
                    let current_timestamp = current
                        .metadata
                        .updated_at
                        .or(current.metadata.created_at)
                        .unwrap_or_default();
                    timestamp > current_timestamp
                        || (timestamp == current_timestamp && metadata.id > current.metadata.id)
                })
                .unwrap_or(true);

            if should_replace {
                best = Some(CortexSessionDiscovery {
                    metadata_path,
                    metadata,
                });
            }
        }

        Ok(best)
    }

    pub fn into_native_ref(self, metadata_path: impl Into<PathBuf>) -> NativeSessionRef {
        let mut payload = serde_json::Map::new();
        payload.insert("cwd".to_owned(), serde_json::json!(self.cwd));
        if let Some(mode) = self.mode {
            payload.insert("mode".to_owned(), serde_json::json!(mode));
        }
        if let Some(provider) = self.provider {
            payload.insert("provider".to_owned(), serde_json::json!(provider));
        }
        if let Some(model) = self.model {
            payload.insert("model".to_owned(), serde_json::json!(model));
        }
        if let Some(created_at) = self.created_at {
            payload.insert("createdAt".to_owned(), serde_json::json!(created_at));
        }
        if let Some(updated_at) = self.updated_at {
            payload.insert("updatedAt".to_owned(), serde_json::json!(updated_at));
        }
        for (key, value) in self.adapter_payload {
            payload.insert(key, value);
        }

        NativeSessionRef {
            kind: AgentKind::CortexCode,
            session_id: Some(self.id),
            metadata_path: Some(metadata_path.into()),
            adapter_payload: serde_json::Value::Object(payload),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CortexAdapter;

impl CortexAdapter {
    fn apply_launch_policy(command: &mut CommandSpec, policy: LaunchPolicy) {
        let mode = match policy.permission.unwrap_or_default() {
            PermissionMode::Ask => "ask",
            PermissionMode::Auto => "auto",
            PermissionMode::Bypass => "bypass",
        };
        command
            .args
            .extend(["--permission-mode".to_owned(), mode.to_owned()]);
        if let Some(sandbox) = policy.sandbox.and_then(workspace_sandbox_enabled) {
            let rung = if sandbox { "workspace" } else { "off" };
            command
                .args
                .extend(["--sandbox".to_owned(), rung.to_owned()]);
        }
    }
}

impl AgentAdapter for CortexAdapter {
    fn kind(&self) -> AgentKind {
        AgentKind::CortexCode
    }

    fn approval_capability(&self) -> ApprovalCapability {
        // Cortex is ours: its permission handler awaits an external decision file
        // before falling back to the TUI prompt. See `cortex-mono` session.ts.
        ApprovalCapability::AnswerFromCard
    }

    fn display_name(&self) -> &'static str {
        "Cortex Code"
    }

    fn executable_candidates(&self) -> &'static [&'static str] {
        &["cortex", "cortex-code"]
    }

    fn supports_fullscreen_toggle(&self) -> bool {
        true
    }

    fn apply_fullscreen_preference(&self, command: &mut CommandSpec, fullscreen: bool) {
        command.args.push(
            if fullscreen {
                "--fullscreen"
            } else {
                "--inline"
            }
            .to_owned(),
        );
    }

    fn build_new_command(&self, ctx: &LaunchContext) -> Result<CommandSpec> {
        let mut command = CommandSpec::new(program_or_default(ctx, "cortex"), &ctx.cwd);

        Self::apply_launch_policy(&mut command, ctx.launch_policy);

        if let Some(model) = &ctx.model {
            command.args.extend(["--model".to_owned(), model.clone()]);
        }

        Ok(command)
    }

    fn build_resume_command(
        &self,
        ctx: &LaunchContext,
        native: &NativeSessionRef,
    ) -> Result<CommandSpec> {
        if native.kind != AgentKind::CortexCode {
            bail!(
                "cannot resume {} native session with Cortex adapter",
                native.kind.as_str()
            );
        }

        let session_id = native
            .session_id
            .as_deref()
            .ok_or_else(|| anyhow!("Cortex resume requires a native Cortex session id"))?;

        let mut command = CommandSpec::new(program_or_default(ctx, "cortex"), &ctx.cwd)
            .with_args(["--resume", session_id]);

        Self::apply_launch_policy(&mut command, ctx.launch_policy);

        Ok(command)
    }

    fn discover_native_session(&self, ctx: &DiscoveryContext) -> Result<Option<NativeSessionRef>> {
        let Some(cortex_home) = ctx.agent_home.as_ref() else {
            return Ok(None);
        };
        match CortexSessionMetadata::discover_latest_for_cwd(
            cortex_home,
            &ctx.cwd,
            ctx.launched_after_ms,
            &ctx.claimed_native_ids,
        )? {
            Some(discovery) => Ok(Some(
                discovery.metadata.into_native_ref(discovery.metadata_path),
            )),
            None => Ok(None),
        }
    }
}

fn workspace_sandbox_enabled(mode: SandboxMode) -> Option<bool> {
    match mode {
        SandboxMode::AgentDefault => None,
        SandboxMode::On => Some(true),
        SandboxMode::Off => Some(false),
    }
}

/// Claude Code adapter command semantics from the public CLI reference, with
/// local transcript evidence under `~/.claude/projects/{escaped-cwd}/*.jsonl`.
/// Native session capture still needs a JSONL scanner, but command construction
/// can already use the documented `--resume <session-id>` path.
#[derive(Clone, Copy, Debug, Default)]
pub struct ClaudeCodeAdapter;

impl ClaudeCodeAdapter {
    fn apply_launch_policy(command: &mut CommandSpec, policy: LaunchPolicy) {
        let mode = match policy.permission.unwrap_or_default() {
            PermissionMode::Ask => "manual",
            PermissionMode::Auto => "auto",
            PermissionMode::Bypass => "bypassPermissions",
        };
        command
            .args
            .extend(["--permission-mode".to_owned(), mode.to_owned()]);
        if let Some(enabled) = policy.sandbox.and_then(workspace_sandbox_enabled) {
            command.args.extend([
                "--settings".to_owned(),
                serde_json::json!({"sandbox": {"enabled": enabled}}).to_string(),
            ]);
        }
    }
}

impl AgentAdapter for ClaudeCodeAdapter {
    fn kind(&self) -> AgentKind {
        AgentKind::ClaudeCode
    }

    fn approval_capability(&self) -> ApprovalCapability {
        // The PermissionRequest HTTP hook returns an allow/deny decision that
        // short-circuits Claude's own prompt. See `hook_server`.
        ApprovalCapability::AnswerFromCard
    }

    fn display_name(&self) -> &'static str {
        "Claude Code"
    }

    fn executable_candidates(&self) -> &'static [&'static str] {
        &["claude"]
    }

    fn supports_fullscreen_toggle(&self) -> bool {
        true
    }

    /// Claude's fullscreen renderer drives the alternate screen buffer (the way
    /// `vim` does). Either env var overrides Claude's own saved `tui` setting;
    /// `CLAUDE_CODE_DISABLE_ALTERNATE_SCREEN` wins over everything.
    fn apply_fullscreen_preference(&self, command: &mut CommandSpec, fullscreen: bool) {
        let (key, value) = if fullscreen {
            ("CLAUDE_CODE_NO_FLICKER", "1")
        } else {
            ("CLAUDE_CODE_DISABLE_ALTERNATE_SCREEN", "1")
        };
        command.env.insert(key.to_owned(), value.to_owned());
    }

    fn build_new_command(&self, ctx: &LaunchContext) -> Result<CommandSpec> {
        let mut command = CommandSpec::new(program_or_default(ctx, "claude"), &ctx.cwd);

        // Own the pairing from t=0: when Reverie minted a session id for this
        // launch, force Claude to use it with `--session-id <uuid>`. This makes
        // the native id deterministic and removes any need to guess it from the
        // transcript directory afterward (a guess that adopts whichever session,
        // including one started outside Reverie, most recently wrote in this
        // folder). Verified honored in the interactive TUI on claude 2.1.x.
        if let Some(new_session_id) = &ctx.new_session_id {
            command
                .args
                .extend(["--session-id".to_owned(), new_session_id.clone()]);
        }

        Self::apply_launch_policy(&mut command, ctx.launch_policy);

        if let Some(model) = &ctx.model {
            command.args.extend(["--model".to_owned(), model.clone()]);
        }

        Ok(command)
    }

    fn mints_new_session_id(&self) -> bool {
        true
    }

    fn supports_initial_prompt_arg(&self) -> bool {
        // `claude [options] [prompt]` submits a trailing positional prompt.
        true
    }

    fn build_resume_command(
        &self,
        ctx: &LaunchContext,
        native: &NativeSessionRef,
    ) -> Result<CommandSpec> {
        if native.kind != AgentKind::ClaudeCode {
            bail!(
                "cannot resume {} native session with Claude Code adapter",
                native.kind.as_str()
            );
        }

        let session_id = native
            .session_id
            .as_deref()
            .ok_or_else(|| anyhow!("Claude Code resume requires a native Claude session id"))?;

        let mut command = CommandSpec::new(program_or_default(ctx, "claude"), &ctx.cwd)
            .with_args(["--resume", session_id]);

        Self::apply_launch_policy(&mut command, ctx.launch_policy);

        if let Some(model) = &ctx.model {
            command.args.extend(["--model".to_owned(), model.clone()]);
        }

        Ok(command)
    }

    /// Attach Reverie's per-session hook settings with `--settings <file>`.
    /// Claude merges this file additively over `~/.claude/settings.json` for
    /// this run, so the user's own hooks and credentials are untouched.
    fn hook_config_args(&self, config_file: &Path) -> Vec<String> {
        vec!["--settings".to_owned(), config_file.display().to_string()]
    }

    /// Retired on purpose. Claude identity is injected at spawn
    /// (`--session-id <uuid>`, persisted by the shell after a successful launch)
    /// and corroborated by the token-bound SessionStart hook. Both are immune to
    /// other Claude sessions sharing the folder. The old fallback scanned the
    /// transcript directory and adopted the newest file by mtime, which would
    /// bind a Reverie session to a conversation started outside Reverie in the
    /// same folder, so it is no longer used.
    /// [`discover_latest_claude_transcript_for_cwd`] is kept for tests and
    /// possible future backfill but is not part of the live identity path.
    fn discover_native_session(&self, _ctx: &DiscoveryContext) -> Result<Option<NativeSessionRef>> {
        Ok(None)
    }
    // Title normalization uses the default: Claude's `✳` idle mark and `⠂ ⠐ ...`
    // working spinner are both handled by `is_status_decoration`.
}

/// Codex CLI adapter command semantics verified against `codex-cli 0.133.0`.
///
/// This only owns launch/resume command construction. Native session discovery is
/// still intentionally separate because Codex records sessions as JSONL under
/// `~/.codex/sessions/YYYY/MM/DD/...`, unlike Cortex's simple `meta.json` layout.
#[derive(Clone, Copy, Debug, Default)]
pub struct CodexCliAdapter;

impl CodexCliAdapter {
    fn apply_launch_policy(command: &mut CommandSpec, policy: LaunchPolicy) {
        let permission = policy.permission.unwrap_or_default();
        let sandbox = policy.sandbox.and_then(workspace_sandbox_enabled);
        if permission == PermissionMode::Bypass && sandbox != Some(true) {
            command
                .args
                .push("--dangerously-bypass-approvals-and-sandbox".to_owned());
            return;
        }
        if let Some(enabled) = sandbox {
            let mode = if enabled {
                "workspace-write"
            } else {
                "danger-full-access"
            };
            command
                .args
                .extend(["--sandbox".to_owned(), mode.to_owned()]);
        }
        let approval = if permission == PermissionMode::Bypass {
            "never"
        } else {
            "on-request"
        };
        let reviewer = if permission == PermissionMode::Auto {
            "auto_review"
        } else {
            "user"
        };
        command.args.extend([
            "--ask-for-approval".to_owned(),
            approval.to_owned(),
            "-c".to_owned(),
            format!("approvals_reviewer={reviewer}"),
        ]);
    }
}

impl AgentAdapter for CodexCliAdapter {
    fn kind(&self) -> AgentKind {
        AgentKind::CodexCli
    }

    fn approval_capability(&self) -> ApprovalCapability {
        // The PermissionRequest command hook blocks on Reverie's reply (relayed by
        // the reverie-bridge-codex-hook forwarder) and short-circuits the prompt.
        ApprovalCapability::AnswerFromCard
    }

    fn display_name(&self) -> &'static str {
        "Codex CLI"
    }

    fn executable_candidates(&self) -> &'static [&'static str] {
        &["codex"]
    }

    fn supports_initial_prompt_arg(&self) -> bool {
        // `codex [OPTIONS] [PROMPT]` accepts a trailing positional prompt.
        true
    }

    fn supports_fullscreen_toggle(&self) -> bool {
        true
    }

    /// Codex 0.157+ defaults to its fullscreen transcript (alternate screen,
    /// mouse capture, in-app scrolling and selection); `false` keeps the classic
    /// scrollback mode. Appended after the subcommand, next to the hook `-c`
    /// overrides the launch adds later: for `codex resume`, overrides given
    /// after the subcommand replace any given before it (verified on 0.159.2),
    /// so a root-level flag here would be silently dropped. Older Codex ignores
    /// the unknown key.
    fn apply_fullscreen_preference(&self, command: &mut CommandSpec, fullscreen: bool) {
        command.args.extend([
            "-c".to_owned(),
            format!("tui.fullscreen_transcript={fullscreen}"),
        ]);
    }

    fn build_new_command(&self, ctx: &LaunchContext) -> Result<CommandSpec> {
        let mut command = CommandSpec::new(program_or_default(ctx, "codex"), &ctx.cwd);

        command
            .args
            .extend(["--cd".to_owned(), ctx.cwd.display().to_string()]);

        Self::apply_launch_policy(&mut command, ctx.launch_policy);

        if let Some(model) = &ctx.model {
            command.args.extend(["--model".to_owned(), model.clone()]);
        }

        Ok(command)
    }

    fn build_resume_command(
        &self,
        ctx: &LaunchContext,
        native: &NativeSessionRef,
    ) -> Result<CommandSpec> {
        if native.kind != AgentKind::CodexCli {
            bail!(
                "cannot resume {} native session with Codex CLI adapter",
                native.kind.as_str()
            );
        }

        let session_id = native
            .session_id
            .as_deref()
            .ok_or_else(|| anyhow!("Codex CLI resume requires a native Codex session id"))?;

        // Protect persisted refs created by the retired cwd + mtime scanner.
        // Some of those can point at a subagent rollout. Never hand that id to
        // `codex resume`, which would reopen the child conversation as if it
        // were this Reverie session. A missing or unreadable historical path is
        // not proof of corruption, so only reject positively identified cases.
        if let Some(path) = native.metadata_path.as_deref() {
            if let Some(meta) = crate::codex_rollout::read_codex_rollout_meta(path) {
                if !meta.is_root_cli_session {
                    bail!(
                        "refusing to resume Codex subagent session {} as a Reverie root session",
                        session_id
                    );
                }
                if meta.session_id != session_id {
                    bail!(
                        "Codex rollout id {} does not match stored session id {}",
                        meta.session_id,
                        session_id
                    );
                }
            }
        }

        let mut command = CommandSpec::new(program_or_default(ctx, "codex"), &ctx.cwd)
            .with_args(["resume", session_id, "--cd"])
            .with_arg(ctx.cwd.display().to_string());

        Self::apply_launch_policy(&mut command, ctx.launch_policy);

        if let Some(model) = &ctx.model {
            command.args.extend(["--model".to_owned(), model.clone()]);
        }

        Ok(command)
    }

    /// Codex identity is captured only from the launch's token-bound
    /// `SessionStart` hook. A cwd + mtime rollout scan cannot distinguish this
    /// root thread from another interactive session or a newly written subagent
    /// in the same folder, so failing to capture is safer than resuming a guess.
    /// Once the hook supplies the exact id, the shell resolves its rollout path
    /// with `find_codex_rollout_by_native_id` for activity and title generation.
    fn discover_native_session(&self, _ctx: &DiscoveryContext) -> Result<Option<NativeSessionRef>> {
        Ok(None)
    }
    // Title normalization uses the default: Codex's `⠙ ⠹ ...` working spinner is
    // handled by `is_status_decoration`, and its folder-name-when-idle default is
    // suppressed by the folder_name check in `meaningful_title`.
}

pub fn built_in_adapters() -> Vec<Box<dyn AgentAdapter>> {
    vec![
        Box::new(ClaudeCodeAdapter),
        Box::new(CodexCliAdapter),
        Box::new(CortexAdapter),
    ]
}

/// Whether a session launches via its adapter's resume path: it has either been
/// flagged for resume or already carries the CLI's native session id.
pub(crate) fn session_should_resume(session: &Session) -> bool {
    session.launch_mode == LaunchMode::Resume || session.native_session_ref.is_some()
}

/// Build the terminal spawn spec for a session, choosing the adapter's resume
/// or new-launch command. Pure given the session, the workspace dangerous-mode
/// default, the terminal dimensions, the resolved executable, the adapter, and
/// any Reverie-minted native id for a fresh launch: it lives next to the
/// adapters it drives, not in the persistence layer.
///
/// `new_session_id` is the id Reverie minted for this launch (see
/// [`AgentAdapter::mints_new_session_id`]); it is applied only on the new-launch
/// path and ignored on resume.
pub fn build_spawn_spec(
    session: &Session,
    inherited_policy: LaunchPolicy,
    cols: u16,
    rows: u16,
    executable_path: PathBuf,
    adapter: &dyn AgentAdapter,
    new_session_id: Option<String>,
    fullscreen: bool,
) -> Result<TerminalSpawnSpec> {
    if cols == 0 || rows == 0 {
        bail!("terminal launch requires non-zero dimensions");
    }
    if session.agent_kind != adapter.kind() {
        bail!(
            "cannot launch {:?} session through {} adapter",
            session.agent_kind,
            adapter.display_name()
        );
    }

    let should_resume = session_should_resume(session);
    let context = LaunchContext {
        session_id: session.id,
        cwd: session.cwd.clone(),
        launch_policy: session
            .launch_policy_override
            .unwrap_or_default()
            .inherit(inherited_policy),
        model: None,
        executable_path: Some(executable_path),
        new_session_id: if should_resume { None } else { new_session_id },
    };
    let mut command = if should_resume {
        let native = session.native_session_ref.as_ref().ok_or_else(|| {
            anyhow!(
                "{} resume requested for session {} but no native session ref is attached",
                adapter.display_name(),
                session.id
            )
        })?;
        adapter.build_resume_command(&context, native)?
    } else {
        adapter.build_new_command(&context)?
    };
    if adapter.supports_fullscreen_toggle() {
        adapter.apply_fullscreen_preference(&mut command, fullscreen);
    }

    let mut spec = TerminalSpawnSpec::new(command);
    spec.cols = cols;
    spec.rows = rows;
    spec.title = Some(format!("{} · {}", session.title, adapter.display_name()));
    Ok(spec)
}

pub(crate) fn same_logical_path(left: &Path, right: &Path) -> bool {
    match (left.canonicalize(), right.canonicalize()) {
        (Ok(left), Ok(right)) => left == right,
        _ => left == right,
    }
}

/// Minimal identity fields Reverie reads from a Claude transcript record. The
/// `.jsonl` lines carry far more (conversation content); we read only these and
/// ignore the rest.
#[derive(Debug, Deserialize)]
struct ClaudeTranscriptEnvelope {
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default, alias = "sessionId")]
    session_id: Option<String>,
}

/// Discover the newest Claude Code transcript for `cwd` written after the launch
/// window, returned as a resume ref.
///
/// The on-disk project directory name (`~/.claude/projects/<encoded>`) is a
/// lossy encoding of the cwd (both `/` and a literal `-` map to `-`), so we
/// never trust it: every candidate is validated against the `cwd` field inside
/// the transcript. The filename stem is the session id; we prefer the envelope's
/// `sessionId` and fall back to the stem. Metadata-only: we read just the first
/// lines until the identity fields appear and never parse conversation content.
pub fn discover_latest_claude_transcript_for_cwd(
    claude_home: impl AsRef<Path>,
    cwd: impl AsRef<Path>,
    launched_after_ms: Option<i64>,
    claimed_native_ids: &BTreeSet<String>,
) -> Result<Option<NativeSessionRef>> {
    let projects_dir = claude_home.as_ref().join("projects");
    if !projects_dir.exists() {
        return Ok(None);
    }
    let cwd = cwd.as_ref();

    let mut best: Option<(i64, NativeSessionRef)> = None;
    for project_entry in fs::read_dir(&projects_dir).with_context(|| {
        format!(
            "failed to read Claude projects directory at {}",
            projects_dir.display()
        )
    })? {
        let Ok(project_entry) = project_entry else {
            continue;
        };
        let project_path = project_entry.path();
        if !project_path.is_dir() {
            continue;
        }
        let Ok(files) = fs::read_dir(&project_path) else {
            continue;
        };
        for file_entry in files.flatten() {
            let path = file_entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("jsonl") {
                continue;
            }
            // Bound to the launch window by mtime so we pick this launch's
            // transcript, not an older session in the same project dir.
            let Some(modified_ms) = file_modified_ms(&path) else {
                continue;
            };
            if let Some(min) = launched_after_ms {
                if modified_ms < min {
                    continue;
                }
            }
            let Some(envelope) = read_claude_transcript_envelope(&path) else {
                continue;
            };
            // Validate the cwd from inside the file (the dir name is lossy).
            let Some(file_cwd) = envelope.cwd else {
                continue;
            };
            if !same_logical_path(Path::new(&file_cwd), cwd) {
                continue;
            }
            let session_id = envelope
                .session_id
                .or_else(|| path.file_stem().and_then(|s| s.to_str()).map(str::to_owned));
            let Some(session_id) = session_id else {
                continue;
            };
            // Never adopt a native id another Reverie session already owns, so a
            // session launched into a folder shared with its siblings binds to
            // its own transcript rather than whichever sibling wrote most
            // recently. The siblings hold the claimed ids; this launch's own
            // (not-yet-captured) transcript is unclaimed and still eligible.
            if claimed_native_ids.contains(&session_id) {
                continue;
            }

            let is_newer = best
                .as_ref()
                .map(|(ms, _)| modified_ms > *ms)
                .unwrap_or(true);
            if is_newer {
                best = Some((
                    modified_ms,
                    NativeSessionRef::claude(session_id, Some(path)),
                ));
            }
        }
    }

    Ok(best.map(|(_, reference)| reference))
}

pub(crate) fn file_modified_ms(path: &Path) -> Option<i64> {
    let modified = fs::metadata(path).ok()?.modified().ok()?;
    let dur = modified.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some(dur.as_millis() as i64)
}

/// Read the first lines of a transcript until the `cwd` and `sessionId` identity
/// fields are found (or a small line budget is exhausted). Returns `None` if
/// neither appears; the caller treats that as "not a usable transcript".
fn read_claude_transcript_envelope(path: &Path) -> Option<ClaudeTranscriptEnvelope> {
    use std::io::{BufRead, BufReader};
    let reader = BufReader::new(fs::File::open(path).ok()?);
    let mut cwd: Option<String> = None;
    let mut session_id: Option<String> = None;
    for line in reader.lines().take(64) {
        let Ok(line) = line else {
            break;
        };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(envelope) = serde_json::from_str::<ClaudeTranscriptEnvelope>(&line) else {
            continue;
        };
        if cwd.is_none() {
            cwd = envelope.cwd;
        }
        if session_id.is_none() {
            session_id = envelope.session_id;
        }
        if cwd.is_some() && session_id.is_some() {
            break;
        }
    }
    if cwd.is_none() && session_id.is_none() {
        return None;
    }
    Some(ClaudeTranscriptEnvelope { cwd, session_id })
}

/// Locate a Claude transcript by its native session id. The Claude adapter mints
/// the id at launch (`--session-id <uuid>`) and Claude names the transcript file
/// `<session-id>.jsonl`, but the adapter usually leaves the ref's `metadata_path`
/// unset (disk discovery is retired), so the re-entry reader needs to find the
/// file itself. The project directory name is a lossy encoding of the cwd, so we
/// scan the project dirs for `<id>.jsonl` and soft-validate the cwd recorded
/// inside the file when it is present.
pub fn find_claude_transcript_by_native_id(
    claude_home: impl AsRef<Path>,
    cwd: impl AsRef<Path>,
    session_id: &str,
) -> Option<PathBuf> {
    let projects_dir = claude_home.as_ref().join("projects");
    if !projects_dir.exists() {
        return None;
    }
    let cwd = cwd.as_ref();
    let filename = format!("{session_id}.jsonl");
    for project_entry in fs::read_dir(&projects_dir).ok()?.flatten() {
        let candidate = project_entry.path().join(&filename);
        if !candidate.is_file() {
            continue;
        }
        // The filename stem is the (globally unique) session id, so this is
        // already an authoritative match; when the envelope exposes a cwd that
        // disagrees, skip it as a guard against a hand-copied transcript.
        if let Some(file_cwd) = read_claude_transcript_envelope(&candidate).and_then(|e| e.cwd) {
            if !same_logical_path(Path::new(&file_cwd), cwd) {
                continue;
            }
        }
        return Some(candidate);
    }
    None
}

/// The maximum slug length Claude keeps verbatim before switching to a
/// truncated-prefix-plus-hash directory name (claude 2.1.x: `prt = 200`). Past
/// this we decline to compute the directory name rather than reproduce Claude's
/// hash.
const CLAUDE_PROJECT_SLUG_MAX_LEN: usize = 200;

/// Reproduce Claude Code's project-directory slug for a working directory:
/// `cwd.replace(/[^a-zA-Z0-9]/g, "-")` (verified against claude 2.1.x, which
/// builds the dir as `~/.claude/projects/<slug>`). Claude files every session
/// transcript at `<slug>/<id>.jsonl` and resolves `--resume` by that slug, so a
/// resumed session's transcript has to live under the slug of the cwd the resume
/// runs in.
///
/// Returns `None` when we cannot match Claude with confidence: a non-ASCII path
/// (Claude slugs per UTF-16 code unit, which diverges from Rust's scalar values
/// for non-BMP characters) or a slug longer than [`CLAUDE_PROJECT_SLUG_MAX_LEN`]
/// (Claude appends a path hash we do not reproduce). Both are vanishingly rare
/// for a real project folder; the caller treats `None` as "leave Claude's files
/// alone".
fn claude_project_slug(cwd: &Path) -> Option<String> {
    let raw = cwd.to_str()?;
    if !raw.is_ascii() {
        return None;
    }
    let slug: String = raw
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    if slug.len() > CLAUDE_PROJECT_SLUG_MAX_LEN {
        return None;
    }
    Some(slug)
}

/// Locate `<session-id>.jsonl` under any `~/.claude/projects/*` directory,
/// ignoring the cwd recorded inside it. The session id is globally unique, so the
/// first match is authoritative. This differs from
/// [`find_claude_transcript_by_native_id`], which soft-validates the internal
/// cwd: here we specifically want the transcript whose recorded cwd is the *old*
/// (pre-relocation) path, so validating it against the new cwd would wrongly
/// reject the very file we are trying to bring forward.
fn find_claude_transcript_file_anywhere(claude_home: &Path, session_id: &str) -> Option<PathBuf> {
    let projects_dir = claude_home.join("projects");
    let filename = format!("{session_id}.jsonl");
    for entry in fs::read_dir(&projects_dir).ok()?.flatten() {
        let candidate = entry.path().join(&filename);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Outcome of [`ensure_claude_transcript_under_cwd`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClaudeTranscriptMigration {
    /// The transcript already lives under the cwd's slug directory; a resume from
    /// that cwd will find it. The common, no-relocation case.
    AlreadyPresent,
    /// The transcript was copied into the cwd's slug directory from where it was
    /// stranded (its pre-relocation slug directory). `from`/`to` are the source
    /// and destination transcript paths.
    Migrated { from: PathBuf, to: PathBuf },
    /// No transcript for this id exists anywhere under `~/.claude/projects`. The
    /// conversation cannot be resumed on this machine (it was created on a
    /// different machine, or its transcript was deleted).
    NotFound,
    /// The cwd's slug directory could not be computed safely (a non-ASCII or
    /// over-long path), so Claude's files were left untouched and resume proceeds
    /// as-is.
    Skipped,
}

/// Ensure a Claude session's transcript is filed under the *current* cwd's slug
/// directory so `claude --resume <id>`, run in that cwd, can find it.
///
/// Claude keys transcript storage and `--resume` lookup off the working
/// directory: `~/.claude/projects/<slug(cwd)>/<id>.jsonl`. When a project folder
/// is renamed or moved and Reverie relinks it, the session's cwd changes but the
/// transcript stays under the *old* cwd's slug, so a resume from the new folder
/// finds nothing and silently fails (the session drops back to its Resume
/// button). This heals that by copying the transcript, and its per-session
/// sidecar directory, into the new cwd's slug directory.
///
/// It is a cheap no-op (a single `stat`) once the transcript is in place, so it
/// is safe to call before every resume. The copy is non-destructive: the
/// original (now orphaned) transcript is left where it was.
pub fn ensure_claude_transcript_under_cwd(
    claude_home: &Path,
    cwd: &Path,
    session_id: &str,
) -> Result<ClaudeTranscriptMigration> {
    let Some(slug) = claude_project_slug(cwd) else {
        return Ok(ClaudeTranscriptMigration::Skipped);
    };
    let dest_dir = claude_home.join("projects").join(&slug);
    let dest = dest_dir.join(format!("{session_id}.jsonl"));
    if dest.is_file() {
        return Ok(ClaudeTranscriptMigration::AlreadyPresent);
    }
    let Some(source) = find_claude_transcript_file_anywhere(claude_home, session_id) else {
        return Ok(ClaudeTranscriptMigration::NotFound);
    };
    if source == dest {
        return Ok(ClaudeTranscriptMigration::AlreadyPresent);
    }
    fs::create_dir_all(&dest_dir)
        .with_context(|| format!("create Claude project dir {}", dest_dir.display()))?;
    fs::copy(&source, &dest).with_context(|| {
        format!(
            "copy Claude transcript {} -> {}",
            source.display(),
            dest.display()
        )
    })?;
    // Claude keeps per-session state (subagents, workflows, tool-results) in a
    // sibling directory named exactly the session id. Bring it along so a resumed
    // session is not missing that state. Best-effort: the transcript itself is
    // what `--resume` requires, so a sidecar copy failure does not fail the heal.
    if let Some(source_sidecar) = source.parent().map(|parent| parent.join(session_id)) {
        if source_sidecar.is_dir() {
            let dest_sidecar = dest_dir.join(session_id);
            if let Err(err) = copy_dir_recursive(&source_sidecar, &dest_sidecar) {
                eprintln!(
                    "[reverie] copied Claude transcript but not its sidecar {}: {err:#}",
                    source_sidecar.display()
                );
            }
        }
    }
    Ok(ClaudeTranscriptMigration::Migrated {
        from: source,
        to: dest,
    })
}

/// Recursively copy a directory tree (std has no built-in). Small helper for the
/// Claude transcript sidecar; skips symlinks and other special files, which are
/// not expected inside a transcript sidecar.
fn copy_dir_recursive(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to).with_context(|| format!("create {}", to.display()))?;
    for entry in fs::read_dir(from).with_context(|| format!("read {}", from.display()))? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let src = entry.path();
        let dst = to.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir_recursive(&src, &dst)?;
        } else if file_type.is_file() {
            fs::copy(&src, &dst)
                .with_context(|| format!("copy {} -> {}", src.display(), dst.display()))?;
        }
    }
    Ok(())
}

/// Read a re-entry window from a Claude transcript, distilled into the
/// CLI-agnostic [`ReentryContext`]. Claude records are flat JSONL lines typed
/// `user` / `assistant`, whose `message.content` is either a string or an array
/// of content blocks (`text`, `tool_use`, `tool_result`); we keep text as the
/// speaker's turn and render tool use/results as `Tool` entries.
pub fn read_claude_reentry_context(
    path: &Path,
    budget: ReentryBudget,
) -> Result<Option<ReentryContext>> {
    use std::io::{BufRead, BufReader};
    let reader = BufReader::new(
        fs::File::open(path)
            .with_context(|| format!("open Claude transcript {}", path.display()))?,
    );
    let mut entries = Vec::new();
    for line in reader.lines() {
        let line = line?;
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Ok(record) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let role = match record.get("type").and_then(Value::as_str) {
            Some("user") => ReentryRole::User,
            Some("assistant") => ReentryRole::Assistant,
            _ => continue,
        };
        let Some(content) = record
            .get("message")
            .and_then(|message| message.get("content"))
        else {
            continue;
        };
        collect_claude_entries(content, role, &mut entries);
    }

    let context = ReentryContext::from_entries(entries, budget);
    if context.is_empty() {
        Ok(None)
    } else {
        Ok(Some(context))
    }
}

/// Flatten a Claude `message.content` (a string or an array of content blocks)
/// into re-entry entries. Plain text takes the speaker's role; `tool_use` and
/// `tool_result` blocks render as `Tool` actions; `thinking` blocks are dropped.
fn collect_claude_entries(content: &Value, role: ReentryRole, entries: &mut Vec<ReentryEntry>) {
    match content {
        Value::String(text) => {
            entries.push(ReentryEntry {
                role,
                text: text.clone(),
            });
        }
        Value::Array(blocks) => {
            for block in blocks {
                match block.get("type").and_then(Value::as_str).unwrap_or("") {
                    "text" => {
                        if let Some(text) = block.get("text").and_then(Value::as_str) {
                            entries.push(ReentryEntry {
                                role,
                                text: text.to_owned(),
                            });
                        }
                    }
                    "tool_use" => {
                        let name = block.get("name").and_then(Value::as_str).unwrap_or("tool");
                        entries.push(ReentryEntry::tool(format!("Use {name}")));
                    }
                    "tool_result" => {
                        if let Some(text) = claude_tool_result_text(block.get("content")) {
                            entries.push(ReentryEntry::tool(text));
                        }
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
}

/// Extract the text of a Claude `tool_result` block, whose `content` is a string
/// or an array of `{type:"text", text}` blocks.
fn claude_tool_result_text(content: Option<&Value>) -> Option<String> {
    match content? {
        Value::String(text) if !text.trim().is_empty() => Some(text.trim().to_owned()),
        Value::Array(blocks) => {
            let joined = blocks
                .iter()
                .filter_map(|block| block.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n");
            let trimmed = joined.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_owned())
            }
        }
        _ => None,
    }
}

fn program_or_default(ctx: &LaunchContext, fallback: &'static str) -> PathBuf {
    ctx.executable_path
        .clone()
        .unwrap_or_else(|| PathBuf::from(fallback))
}

fn find_executable(candidates: &[&str]) -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    let path_dirs = env::split_paths(&path_var);

    for dir in path_dirs {
        for candidate in candidates {
            for executable_name in executable_names(candidate) {
                let path = dir.join(executable_name);
                if path.is_file() {
                    #[cfg(windows)]
                    if !path.is_absolute() || windows::executable(&path).is_err() {
                        continue;
                    }
                    return Some(path);
                }
            }
        }
    }

    None
}

fn executable_names(candidate: &str) -> Vec<String> {
    #[cfg(windows)]
    {
        let candidate_path = std::path::Path::new(candidate);
        if candidate_path.extension().is_some() {
            return vec![candidate.to_owned()];
        }

        let pathext = env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_owned());
        pathext
            .split(';')
            .filter(|ext| !ext.is_empty())
            .map(|ext| format!("{candidate}{ext}"))
            .collect()
    }

    #[cfg(not(windows))]
    {
        vec![candidate.to_owned()]
    }
}

pub fn require_detected(adapter: &dyn AgentAdapter) -> Result<PathBuf> {
    match adapter.detect() {
        AdapterDetection::Available { executable } => Ok(executable),
        AdapterDetection::Missing { candidates } => Err(anyhow!(
            "{} is not installed or not on PATH; tried {}",
            adapter.display_name(),
            candidates.join(", ")
        ))
        .with_context(|| format!("detecting {}", adapter.display_name())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn with_permission(permission: PermissionMode) -> LaunchPolicy {
        LaunchPolicy {
            permission: Some(permission),
            sandbox: None,
        }
    }

    /// No sibling has claimed a native id in these scanner tests.
    fn claimed() -> BTreeSet<String> {
        BTreeSet::new()
    }

    #[test]
    fn cortex_new_command_applies_bypass_and_model() {
        let adapter = CortexAdapter;
        let ctx = LaunchContext {
            session_id: Uuid::new_v4(),
            cwd: PathBuf::from("/tmp/reverie"),
            launch_policy: with_permission(PermissionMode::Bypass),
            model: Some("gpt-test".to_owned()),
            executable_path: Some(PathBuf::from("/bin/cortex")),
            new_session_id: None,
        };

        let command = adapter.build_new_command(&ctx).unwrap();

        assert_eq!(command.program, PathBuf::from("/bin/cortex"));
        assert_eq!(
            command.args,
            vec!["--permission-mode", "bypass", "--model", "gpt-test"]
        );
        assert_eq!(command.cwd, PathBuf::from("/tmp/reverie"));

        let standard_context = LaunchContext {
            launch_policy: LaunchPolicy::default(),
            ..ctx
        };
        let command = adapter.build_new_command(&standard_context).unwrap();
        assert_eq!(
            command.args,
            vec!["--permission-mode", "ask", "--model", "gpt-test"]
        );
    }

    #[test]
    fn cortex_resume_command_requires_cortex_native_session_id() {
        let adapter = CortexAdapter;
        let ctx = LaunchContext {
            session_id: Uuid::new_v4(),
            cwd: PathBuf::from("/tmp/reverie"),
            launch_policy: LaunchPolicy::default(),
            model: None,
            executable_path: None,
            new_session_id: None,
        };
        let native = NativeSessionRef::cortex("session-123", None);

        let command = adapter.build_resume_command(&ctx, &native).unwrap();

        assert_eq!(command.program, PathBuf::from("cortex"));
        assert_eq!(
            command.args,
            vec!["--resume", "session-123", "--permission-mode", "ask"]
        );

        let bypass_context = LaunchContext {
            launch_policy: with_permission(PermissionMode::Bypass),
            ..ctx
        };
        let command = adapter
            .build_resume_command(&bypass_context, &native)
            .unwrap();
        assert_eq!(
            command.args,
            vec!["--resume", "session-123", "--permission-mode", "bypass"]
        );
    }

    #[test]
    fn auto_review_and_sandbox_are_applied_on_new_and_resumed_sessions() {
        let ctx = LaunchContext {
            session_id: Uuid::new_v4(),
            cwd: PathBuf::from("/tmp/reverie"),
            launch_policy: LaunchPolicy {
                permission: Some(PermissionMode::Auto),
                sandbox: Some(SandboxMode::Off),
            },
            model: None,
            executable_path: None,
            new_session_id: None,
        };
        for (adapter, native, flags) in [
            (
                &CortexAdapter as &dyn AgentAdapter,
                NativeSessionRef::cortex("native", None),
                &["--permission-mode", "auto", "--sandbox", "off"][..],
            ),
            (
                &ClaudeCodeAdapter as &dyn AgentAdapter,
                NativeSessionRef::claude("native", None),
                &[
                    "--permission-mode",
                    "auto",
                    "--settings",
                    r#"{"sandbox":{"enabled":false}}"#,
                ][..],
            ),
            (
                &CodexCliAdapter as &dyn AgentAdapter,
                NativeSessionRef::codex("native", None),
                &[
                    "--sandbox",
                    "danger-full-access",
                    "--ask-for-approval",
                    "on-request",
                    "-c",
                    "approvals_reviewer=auto_review",
                ][..],
            ),
        ] {
            let fresh = adapter.build_new_command(&ctx).unwrap();
            let resumed = adapter.build_resume_command(&ctx, &native).unwrap();
            assert_eq!(&fresh.args[fresh.args.len() - flags.len()..], flags);
            assert_eq!(&resumed.args[resumed.args.len() - flags.len()..], flags);
        }
    }

    #[test]
    fn codex_bypass_can_keep_the_workspace_sandbox_enabled() {
        let ctx = LaunchContext {
            session_id: Uuid::new_v4(),
            cwd: PathBuf::from("/tmp/reverie"),
            launch_policy: LaunchPolicy {
                permission: Some(PermissionMode::Bypass),
                sandbox: Some(SandboxMode::On),
            },
            model: None,
            executable_path: None,
            new_session_id: None,
        };
        let command = CodexCliAdapter.build_new_command(&ctx).unwrap();
        assert_eq!(
            &command.args[2..],
            [
                "--sandbox",
                "workspace-write",
                "--ask-for-approval",
                "never",
                "-c",
                "approvals_reviewer=user"
            ]
        );
    }

    #[test]
    fn claude_commands_use_documented_resume_and_permission_flags() {
        let adapter = ClaudeCodeAdapter;
        let ctx = LaunchContext {
            session_id: Uuid::new_v4(),
            cwd: PathBuf::from("/tmp/reverie"),
            launch_policy: with_permission(PermissionMode::Bypass),
            model: Some("sonnet".to_owned()),
            executable_path: Some(PathBuf::from("/bin/claude")),
            new_session_id: None,
        };

        let new_command = adapter.build_new_command(&ctx).unwrap();
        assert_eq!(new_command.program, PathBuf::from("/bin/claude"));
        assert_eq!(
            new_command.args,
            vec![
                "--permission-mode",
                "bypassPermissions",
                "--model",
                "sonnet"
            ]
        );

        let native = NativeSessionRef {
            kind: AgentKind::ClaudeCode,
            session_id: Some("37c6ba0c-e8a8-4cd3-8129-aa8ac289a9ca".to_owned()),
            metadata_path: Some(PathBuf::from(
                "/tmp/.claude/projects/-tmp-reverie/37c6ba0c-e8a8-4cd3-8129-aa8ac289a9ca.jsonl",
            )),
            adapter_payload: serde_json::json!({ "cwd": "/tmp/reverie" }),
        };

        let resume_command = adapter.build_resume_command(&ctx, &native).unwrap();
        assert_eq!(resume_command.program, PathBuf::from("/bin/claude"));
        assert_eq!(
            resume_command.args,
            vec![
                "--resume",
                "37c6ba0c-e8a8-4cd3-8129-aa8ac289a9ca",
                "--permission-mode",
                "bypassPermissions",
                "--model",
                "sonnet"
            ]
        );
    }

    #[test]
    fn claude_new_command_injects_minted_session_id_first() {
        let adapter = ClaudeCodeAdapter;
        let ctx = LaunchContext {
            session_id: Uuid::new_v4(),
            cwd: PathBuf::from("/tmp/reverie"),
            launch_policy: with_permission(PermissionMode::Bypass),
            model: Some("sonnet".to_owned()),
            executable_path: Some(PathBuf::from("/bin/claude")),
            new_session_id: Some("11111111-2222-4333-8444-555555555555".to_owned()),
        };

        let command = adapter.build_new_command(&ctx).unwrap();
        // The injected id leads so Reverie owns the pairing from t=0; the other
        // flags follow unchanged.
        assert_eq!(
            command.args,
            vec![
                "--session-id",
                "11111111-2222-4333-8444-555555555555",
                "--permission-mode",
                "bypassPermissions",
                "--model",
                "sonnet",
            ]
        );
    }

    #[test]
    fn only_claude_mints_a_new_session_id_and_others_ignore_an_injected_one() {
        assert!(ClaudeCodeAdapter.mints_new_session_id());
        assert!(!CodexCliAdapter.mints_new_session_id());
        assert!(!CortexAdapter.mints_new_session_id());

        // A non-minting adapter must never emit `--session-id` even if a caller
        // (incorrectly) threads one in: it cannot honor an injected id.
        let ctx = LaunchContext {
            session_id: Uuid::new_v4(),
            cwd: PathBuf::from("/tmp/reverie"),
            launch_policy: LaunchPolicy::default(),
            model: None,
            executable_path: Some(PathBuf::from("/bin/codex")),
            new_session_id: Some("should-be-ignored".to_owned()),
        };
        let codex = CodexCliAdapter.build_new_command(&ctx).unwrap();
        assert!(!codex.args.iter().any(|arg| arg == "--session-id"));
        assert!(!codex.args.iter().any(|arg| arg == "should-be-ignored"));
    }

    #[test]
    fn claude_adapter_no_longer_discovers_native_session_from_disk() {
        // Identity is injected + hook-captured now; the folder scan is retired so
        // a transcript written by a session started outside Reverie can never be
        // adopted. Even with a populated home, the adapter discovers nothing.
        let home = tempfile::TempDir::new().unwrap();
        let project = home.path().join("projects").join("-tmp-reverie");
        fs::create_dir_all(&project).unwrap();
        std::fs::write(
            project.join("outsider.jsonl"),
            "{\"cwd\":\"/tmp/reverie\",\"sessionId\":\"outsider\"}\n",
        )
        .unwrap();

        let discovered = ClaudeCodeAdapter
            .discover_native_session(&DiscoveryContext {
                cwd: PathBuf::from("/tmp/reverie"),
                launched_after_ms: None,
                agent_home: Some(home.path().to_path_buf()),
                ..Default::default()
            })
            .unwrap();
        assert!(discovered.is_none());
    }

    #[test]
    fn codex_adapter_never_discovers_native_session_from_disk() {
        // Identity comes from the token-bound SessionStart hook. Even a fresh,
        // cwd-matching rollout is ambiguous because it may be another root or a
        // subagent, so the adapter must not claim it.
        let home = tempfile::TempDir::new().unwrap();
        let day = home.path().join("sessions/2026/08/16");
        fs::create_dir_all(&day).unwrap();
        std::fs::write(
            day.join("rollout-2026-08-16T17-00-00-outsider.jsonl"),
            r#"{"type":"session_meta","payload":{"id":"outsider","cwd":"/tmp/reverie","source":"cli"}}"#,
        )
        .unwrap();

        let discovered = CodexCliAdapter
            .discover_native_session(&DiscoveryContext {
                cwd: PathBuf::from("/tmp/reverie"),
                launched_after_ms: None,
                agent_home: Some(home.path().to_path_buf()),
                ..Default::default()
            })
            .unwrap();
        assert!(discovered.is_none());
    }

    #[test]
    fn fullscreen_preference_is_expressed_per_cli_in_both_directions() {
        let ctx = LaunchContext {
            session_id: Uuid::new_v4(),
            cwd: PathBuf::from("/tmp/reverie"),
            launch_policy: LaunchPolicy::default(),
            model: None,
            executable_path: Some(PathBuf::from("/bin/codex")),
            new_session_id: None,
        };

        // Codex: appended after the subcommand, so it shares a scope with the
        // hook `-c` overrides (Codex drops root-level `-c` once `resume` has its own).
        for fullscreen in [true, false] {
            let mut resume = CodexCliAdapter
                .build_resume_command(&ctx, &NativeSessionRef::codex("native-1", None))
                .unwrap();
            CodexCliAdapter.apply_fullscreen_preference(&mut resume, fullscreen);
            assert_eq!(resume.args[0], "resume");
            assert_eq!(
                &resume.args[resume.args.len() - 2..],
                &[
                    "-c".to_owned(),
                    format!("tui.fullscreen_transcript={fullscreen}")
                ]
            );
        }

        // Claude: an env var either way, so Claude's own saved setting never wins.
        let mut claude = ClaudeCodeAdapter.build_new_command(&ctx).unwrap();
        ClaudeCodeAdapter.apply_fullscreen_preference(&mut claude, true);
        assert_eq!(
            claude.env.get("CLAUDE_CODE_NO_FLICKER").map(String::as_str),
            Some("1")
        );
        let mut claude = ClaudeCodeAdapter.build_new_command(&ctx).unwrap();
        ClaudeCodeAdapter.apply_fullscreen_preference(&mut claude, false);
        assert_eq!(
            claude
                .env
                .get("CLAUDE_CODE_DISABLE_ALTERNATE_SCREEN")
                .map(String::as_str),
            Some("1")
        );

        assert!(ClaudeCodeAdapter.supports_fullscreen_toggle());
        assert!(CodexCliAdapter.supports_fullscreen_toggle());
        assert!(CortexAdapter.supports_fullscreen_toggle());
        for (fullscreen, flag) in [(true, "--fullscreen"), (false, "--inline")] {
            let mut cortex = CortexAdapter.build_new_command(&ctx).unwrap();
            CortexAdapter.apply_fullscreen_preference(&mut cortex, fullscreen);
            assert_eq!(cortex.args.last().map(String::as_str), Some(flag));
        }
    }

    #[test]
    fn codex_resume_refuses_a_persisted_subagent_binding() {
        let dir = tempfile::TempDir::new().unwrap();
        let rollout = dir
            .path()
            .join("rollout-2026-08-16T17-00-00-child-native.jsonl");
        std::fs::write(
            &rollout,
            r#"{"type":"session_meta","payload":{"id":"child-native","cwd":"/tmp/reverie","source":{"subagent":{"thread_spawn":{"parent_thread_id":"parent-native","depth":1}}}}}"#,
        )
        .unwrap();
        let ctx = LaunchContext {
            session_id: Uuid::new_v4(),
            cwd: PathBuf::from("/tmp/reverie"),
            launch_policy: LaunchPolicy::default(),
            model: None,
            executable_path: Some(PathBuf::from("/bin/codex")),
            new_session_id: None,
        };
        let native = NativeSessionRef::codex("child-native", Some(rollout));

        let error = CodexCliAdapter
            .build_resume_command(&ctx, &native)
            .expect_err("subagent refs must fail closed");
        assert!(error.to_string().contains("subagent"));
    }

    #[test]
    fn codex_resume_accepts_a_verified_root_binding() {
        let dir = tempfile::TempDir::new().unwrap();
        let rollout = dir
            .path()
            .join("rollout-2026-08-16T17-00-00-root-native.jsonl");
        std::fs::write(
            &rollout,
            r#"{"type":"session_meta","payload":{"id":"root-native","cwd":"/tmp/reverie","source":"cli"}}"#,
        )
        .unwrap();
        let ctx = LaunchContext {
            session_id: Uuid::new_v4(),
            cwd: PathBuf::from("/tmp/reverie"),
            launch_policy: LaunchPolicy::default(),
            model: None,
            executable_path: Some(PathBuf::from("/bin/codex")),
            new_session_id: None,
        };
        let native = NativeSessionRef::codex("root-native", Some(rollout));

        let command = CodexCliAdapter
            .build_resume_command(&ctx, &native)
            .expect("root refs remain resumable");
        assert_eq!(
            command.args,
            vec![
                "resume",
                "root-native",
                "--cd",
                "/tmp/reverie",
                "--ask-for-approval",
                "on-request",
                "-c",
                "approvals_reviewer=user"
            ]
        );
    }

    #[test]
    fn claude_project_slug_matches_claude_encoding() {
        // `cwd.replace(/[^a-zA-Z0-9]/g, "-")`: every non-alphanumeric char (incl.
        // `/`, `.`, space, `_`, and an existing `-`) maps to `-`.
        assert_eq!(
            claude_project_slug(Path::new("/Users/dev/Code/proj")).as_deref(),
            Some("-Users-dev-Code-proj")
        );
        assert_eq!(
            claude_project_slug(Path::new("/Users/dev/Music Assistant")).as_deref(),
            Some("-Users-dev-Music-Assistant")
        );
        assert_eq!(
            claude_project_slug(Path::new("/a/.b_c-d.e")).as_deref(),
            Some("-a--b-c-d-e")
        );
        // Non-ASCII declines: we would diverge from Claude's UTF-16 slugging.
        assert_eq!(claude_project_slug(Path::new("/Users/dev/caf\u{e9}")), None);
        // Over-long declines rather than guess Claude's hashed directory name.
        let long = format!("/{}", "a".repeat(CLAUDE_PROJECT_SLUG_MAX_LEN));
        assert_eq!(claude_project_slug(Path::new(&long)), None);
    }

    #[test]
    fn ensure_claude_transcript_migrates_stranded_transcript() {
        use std::io::Write;
        let home = tempfile::TempDir::new().unwrap();
        // The session lived under the OLD path's slug (project since renamed).
        let old = home
            .path()
            .join("projects")
            .join("-Users-dev-Code-old-name");
        fs::create_dir_all(&old).unwrap();
        let mut f = fs::File::create(old.join("sess-777.jsonl")).unwrap();
        writeln!(
            f,
            r#"{{"sessionId":"sess-777","cwd":"/Users/dev/Code/old-name"}}"#
        )
        .unwrap();
        drop(f);
        // A per-session sidecar dir with state that should travel with it.
        let sidecar = old.join("sess-777").join("tool-results");
        fs::create_dir_all(&sidecar).unwrap();
        fs::write(sidecar.join("r1.json"), b"{}").unwrap();

        // Resume now runs in the NEW path.
        let new_cwd = Path::new("/Users/dev/Code/new-name");
        let outcome = ensure_claude_transcript_under_cwd(home.path(), new_cwd, "sess-777").unwrap();

        let dest_dir = home
            .path()
            .join("projects")
            .join("-Users-dev-Code-new-name");
        let dest = dest_dir.join("sess-777.jsonl");
        assert_eq!(
            outcome,
            ClaudeTranscriptMigration::Migrated {
                from: old.join("sess-777.jsonl"),
                to: dest.clone(),
            }
        );
        assert!(dest.is_file(), "transcript is now under the new cwd slug");
        assert!(
            dest_dir
                .join("sess-777")
                .join("tool-results")
                .join("r1.json")
                .is_file(),
            "sidecar state travelled with the transcript"
        );
        // The original is left in place (non-destructive copy).
        assert!(old.join("sess-777.jsonl").is_file());

        // Idempotent: a second call is a cheap no-op now that it is in place.
        let again = ensure_claude_transcript_under_cwd(home.path(), new_cwd, "sess-777").unwrap();
        assert_eq!(again, ClaudeTranscriptMigration::AlreadyPresent);
    }

    #[test]
    fn ensure_claude_transcript_reports_not_found_when_absent() {
        let home = tempfile::TempDir::new().unwrap();
        fs::create_dir_all(home.path().join("projects")).unwrap();
        let outcome = ensure_claude_transcript_under_cwd(
            home.path(),
            Path::new("/Users/dev/Code/ghost"),
            "sess-missing",
        )
        .unwrap();
        assert_eq!(outcome, ClaudeTranscriptMigration::NotFound);
    }

    #[test]
    fn ensure_claude_transcript_already_present_is_a_noop() {
        use std::io::Write;
        let home = tempfile::TempDir::new().unwrap();
        let dir = home.path().join("projects").join("-Users-dev-Code-here");
        fs::create_dir_all(&dir).unwrap();
        let mut f = fs::File::create(dir.join("sess-1.jsonl")).unwrap();
        writeln!(
            f,
            r#"{{"sessionId":"sess-1","cwd":"/Users/dev/Code/here"}}"#
        )
        .unwrap();
        drop(f);
        let outcome = ensure_claude_transcript_under_cwd(
            home.path(),
            Path::new("/Users/dev/Code/here"),
            "sess-1",
        )
        .unwrap();
        assert_eq!(outcome, ClaudeTranscriptMigration::AlreadyPresent);
    }

    #[test]
    fn ensure_claude_transcript_skips_non_ascii_cwd() {
        let home = tempfile::TempDir::new().unwrap();
        fs::create_dir_all(home.path().join("projects")).unwrap();
        let outcome = ensure_claude_transcript_under_cwd(
            home.path(),
            Path::new("/Users/dev/caf\u{e9}"),
            "sess-x",
        )
        .unwrap();
        assert_eq!(outcome, ClaudeTranscriptMigration::Skipped);
    }

    #[test]
    fn claude_transcript_scanner_captures_session_validated_by_cwd() {
        use std::io::Write;
        let home = tempfile::TempDir::new().unwrap();
        let cwd = "/Users/dev/Code/proj";

        // Lossy-encoded project dir for that cwd, with a transcript whose first
        // line is a mode record (no cwd) and a later line carries the identity.
        let project = home.path().join("projects").join("-Users-dev-Code-proj");
        fs::create_dir_all(&project).unwrap();
        let mut f = fs::File::create(project.join("sess-123.jsonl")).unwrap();
        writeln!(f, r#"{{"type":"mode","mode":"default"}}"#).unwrap();
        writeln!(
            f,
            r#"{{"type":"user","sessionId":"sess-123","cwd":"{cwd}","timestamp":"t"}}"#
        )
        .unwrap();
        drop(f);

        // Decoy under a different project/cwd: must be ignored even though it is
        // also a transcript under projects/.
        let other = home.path().join("projects").join("-Users-dev-Code-other");
        fs::create_dir_all(&other).unwrap();
        let mut g = fs::File::create(other.join("sess-999.jsonl")).unwrap();
        writeln!(
            g,
            r#"{{"sessionId":"sess-999","cwd":"/Users/dev/Code/other"}}"#
        )
        .unwrap();
        drop(g);

        let found = discover_latest_claude_transcript_for_cwd(home.path(), cwd, None, &claimed())
            .unwrap()
            .expect("cwd-matching transcript is found");
        assert_eq!(found.kind, AgentKind::ClaudeCode);
        assert_eq!(found.session_id.as_deref(), Some("sess-123"));
    }

    #[test]
    fn claude_reentry_reader_finds_by_id_and_distills_the_window() {
        use std::io::Write;
        let home = tempfile::TempDir::new().unwrap();
        let cwd = "/Users/dev/Code/proj";
        let project = home.path().join("projects").join("-Users-dev-Code-proj");
        fs::create_dir_all(&project).unwrap();
        let mut f = fs::File::create(project.join("sess-abc.jsonl")).unwrap();
        writeln!(f, r#"{{"type":"mode","mode":"default"}}"#).unwrap();
        writeln!(
            f,
            r#"{{"type":"user","sessionId":"sess-abc","cwd":"{cwd}","message":{{"role":"user","content":"Add a re-entry header"}}}}"#
        )
        .unwrap();
        writeln!(
            f,
            r#"{{"type":"assistant","message":{{"role":"assistant","content":[{{"type":"text","text":"Working on it"}},{{"type":"tool_use","name":"Edit","input":{{}}}}]}}}}"#
        )
        .unwrap();
        writeln!(
            f,
            r#"{{"type":"user","message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"x","content":[{{"type":"text","text":"file edited"}}]}}]}}}}"#
        )
        .unwrap();
        drop(f);

        let path = find_claude_transcript_by_native_id(home.path(), cwd, "sess-abc")
            .expect("transcript located by id");
        let context = read_claude_reentry_context(&path, ReentryBudget::default())
            .unwrap()
            .expect("reentry context");
        assert_eq!(context.entries.len(), 4);
        assert_eq!(context.entries[0].role, ReentryRole::User);
        assert_eq!(context.entries[0].text, "Add a re-entry header");
        assert_eq!(context.entries[1].role, ReentryRole::Assistant);
        assert_eq!(context.entries[1].text, "Working on it");
        assert_eq!(context.entries[2].role, ReentryRole::Tool);
        assert_eq!(context.entries[2].text, "Use Edit");
        assert_eq!(context.entries[3].role, ReentryRole::Tool);
        assert_eq!(context.entries[3].text, "file edited");
    }

    #[test]
    fn claude_reentry_reader_skips_mismatched_cwd() {
        use std::io::Write;
        let home = tempfile::TempDir::new().unwrap();
        let project = home.path().join("projects").join("-Users-dev-Code-proj");
        fs::create_dir_all(&project).unwrap();
        let mut f = fs::File::create(project.join("sess-zzz.jsonl")).unwrap();
        writeln!(
            f,
            r#"{{"type":"user","sessionId":"sess-zzz","cwd":"/Users/dev/Code/proj","message":{{"role":"user","content":"hi"}}}}"#
        )
        .unwrap();
        drop(f);

        assert!(
            find_claude_transcript_by_native_id(home.path(), "/some/other/dir", "sess-zzz")
                .is_none()
        );
    }

    #[test]
    fn claude_transcript_scanner_respects_launch_window() {
        use std::io::Write;
        let home = tempfile::TempDir::new().unwrap();
        let cwd = "/tmp/proj";
        let project = home.path().join("projects").join("-tmp-proj");
        fs::create_dir_all(&project).unwrap();
        let mut f = fs::File::create(project.join("s.jsonl")).unwrap();
        writeln!(f, r#"{{"sessionId":"s","cwd":"{cwd}"}}"#).unwrap();
        drop(f);

        // A launch window in the far future filters out the just-written file.
        let far_future_ms = 32_503_680_000_000; // ~year 3000
        assert!(
            discover_latest_claude_transcript_for_cwd(
                home.path(),
                cwd,
                Some(far_future_ms),
                &claimed(),
            )
            .unwrap()
            .is_none()
        );
        // With no window it is captured.
        assert!(
            discover_latest_claude_transcript_for_cwd(home.path(), cwd, None, &claimed())
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn cortex_metadata_becomes_native_session_ref() {
        let metadata = CortexSessionMetadata::from_json(
            r#"{
              "id": "session-123",
              "mode": "build",
              "provider": "openai-codex",
              "model": "gpt-5.5",
              "cwd": "/tmp/reverie",
              "createdAt": 1779664765667,
              "updatedAt": 1779665243918,
              "contextTokenCount": 162804
            }"#,
        )
        .unwrap();

        let native = metadata.into_native_ref("/tmp/.cortex/sessions/session-123/meta.json");

        assert_eq!(native.kind, AgentKind::CortexCode);
        assert_eq!(native.session_id.as_deref(), Some("session-123"));
        assert_eq!(
            native.metadata_path,
            Some(PathBuf::from("/tmp/.cortex/sessions/session-123/meta.json"))
        );
        assert_eq!(
            native.adapter_payload["cwd"],
            serde_json::json!("/tmp/reverie")
        );
        assert_eq!(
            native.adapter_payload["provider"],
            serde_json::json!("openai-codex")
        );
        assert_eq!(
            native.adapter_payload["contextTokenCount"],
            serde_json::json!(162804)
        );
    }

    #[test]
    fn discovers_latest_cortex_metadata_for_cwd_after_launch_window() {
        let root = temp_root("cortex-discovery");
        let cortex_home = root.join(".cortex");
        let cwd = root.join("project");
        let other_cwd = root.join("other-project");
        fs::create_dir_all(&cwd).unwrap();
        fs::create_dir_all(&other_cwd).unwrap();

        write_cortex_meta(&cortex_home, "old-match", &cwd, 1_000);
        write_cortex_meta(&cortex_home, "latest-match", &cwd, 2_000);
        write_cortex_meta(&cortex_home, "wrong-cwd", &other_cwd, 3_000);

        let discovered = CortexSessionMetadata::discover_latest_for_cwd(
            &cortex_home,
            &cwd,
            Some(1_500),
            &claimed(),
        )
        .unwrap()
        .expect("matching Cortex metadata should be discovered");

        assert_eq!(discovered.metadata.id, "latest-match");
        assert_eq!(
            discovered.metadata_path,
            cortex_home.join("sessions/latest-match/meta.json")
        );

        let too_late = CortexSessionMetadata::discover_latest_for_cwd(
            &cortex_home,
            &cwd,
            Some(2_500),
            &claimed(),
        )
        .unwrap();
        assert_eq!(too_late, None);

        let _ = fs::remove_dir_all(root);
    }

    fn write_cortex_meta(cortex_home: &Path, session_id: &str, cwd: &Path, updated_at: i64) {
        let metadata_dir = cortex_home.join("sessions").join(session_id);
        fs::create_dir_all(&metadata_dir).unwrap();
        let metadata = CortexSessionMetadata {
            id: session_id.to_owned(),
            mode: Some("build".to_owned()),
            provider: Some("openai-codex".to_owned()),
            model: None,
            cwd: cwd.to_path_buf(),
            created_at: Some(updated_at - 100),
            updated_at: Some(updated_at),
            adapter_payload: BTreeMap::new(),
        };
        fs::write(
            metadata_dir.join("meta.json"),
            serde_json::to_string(&metadata).unwrap(),
        )
        .unwrap();
    }

    fn temp_root(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock should be after unix epoch")
            .as_nanos();
        std::env::temp_dir().join(format!("reverie-{label}-{}-{nanos}", std::process::id()))
    }

    #[test]
    fn cortex_adapter_discovers_native_session_via_context() {
        let root = temp_root("cortex-adapter-discovery");
        let cortex_home = root.join(".cortex");
        let cwd = root.join("project");
        fs::create_dir_all(&cwd).unwrap();
        write_cortex_meta(&cortex_home, "sess-1", &cwd, 2_000);

        let adapter = CortexAdapter;
        let native = adapter
            .discover_native_session(&DiscoveryContext {
                cwd: cwd.clone(),
                launched_after_ms: Some(1_000),
                agent_home: Some(cortex_home),
                ..Default::default()
            })
            .unwrap()
            .expect("matching Cortex session is discovered");
        assert_eq!(native.kind, AgentKind::CortexCode);
        assert_eq!(native.session_id.as_deref(), Some("sess-1"));

        // No agent_home means no filesystem discovery.
        let none = adapter
            .discover_native_session(&DiscoveryContext {
                cwd,
                launched_after_ms: None,
                agent_home: None,
                ..Default::default()
            })
            .unwrap();
        assert!(none.is_none());

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn claude_title_strips_glyph_and_suppresses_default() {
        let adapter = ClaudeCodeAdapter;
        // Idle title is the product name behind the `✳` status glyph: suppressed.
        assert_eq!(adapter.normalize_title("✳ Claude Code", "reverie"), None);
        // While working, Claude animates a braille spinner (U+2800..) in front of
        // both its idle name and its task title. Both must be handled.
        assert_eq!(adapter.normalize_title("⠂ Claude Code", "reverie"), None);
        assert_eq!(adapter.normalize_title("⠐ Claude Code", "reverie"), None);
        assert_eq!(
            adapter.normalize_title("⠐ Write ocean haiku", "reverie"),
            Some("Write ocean haiku".to_owned())
        );
        // A real task title surfaces, with the `✳` glyph and spacing stripped.
        assert_eq!(
            adapter.normalize_title("✳ Fixing the parser", "reverie"),
            Some("Fixing the parser".to_owned())
        );
        // No glyph still works, and whitespace-only is suppressed.
        assert_eq!(
            adapter.normalize_title("Running tests", "reverie"),
            Some("Running tests".to_owned())
        );
        assert_eq!(adapter.normalize_title("   ", "reverie"), None);
    }

    #[test]
    fn claude_title_strips_half_moon_spinner_frames() {
        let adapter = ClaudeCodeAdapter;
        // Claude's current spinner animates a filled half-circle side to side in
        // front of the task title. Every frame must clean to the same label, or
        // the sidebar would flicker between four different names each second.
        for frame in ['◐', '◓', '◑', '◒'] {
            assert_eq!(
                adapter.normalize_title(&format!("{frame} Research plugin integration"), "reverie"),
                Some("Research plugin integration".to_owned()),
                "frame {frame} leaked into the label"
            );
            assert_eq!(
                adapter.normalize_title(&format!("{frame} Claude Code"), "reverie"),
                None
            );
        }
    }

    #[test]
    fn status_decoration_covers_common_spinner_families_without_eating_titles() {
        let adapter = ClaudeCodeAdapter;
        // Whole spinner families, not just the frames a CLI ships today: block
        // bars, quadrant circles, dingbat sparkles, moon phases, clock faces, and
        // an emoji frame carrying a variation selector.
        for raw in [
            "▂ Deploy the bridge",
            "◴ Deploy the bridge",
            "✻ Deploy the bridge",
            "· Deploy the bridge",
            "↻ Deploy the bridge",
            "🌘 Deploy the bridge",
            "🕒 Deploy the bridge",
            "⏳\u{FE0F} Deploy the bridge",
            "⠋ ◐ ✳  Deploy the bridge",
        ] {
            assert_eq!(
                adapter.normalize_title(raw, "reverie"),
                Some("Deploy the bridge".to_owned()),
                "failed to clean {raw:?}"
            );
        }

        // Only the leading run is decoration. Text after the first real character
        // is the title, glyphs included.
        assert_eq!(
            adapter.normalize_title("◐ Fix ✳ rendering · again", "reverie"),
            Some("Fix ✳ rendering · again".to_owned())
        );
        // A title that is nothing but spinner frames has no label to show.
        assert_eq!(adapter.normalize_title("◐ ⠋ ✳", "reverie"), None);
    }

    #[test]
    fn codex_title_strips_spinner_and_suppresses_folder() {
        let adapter = CodexCliAdapter;
        // Default title is the working folder, with or without a spinner frame.
        assert_eq!(adapter.normalize_title("pixa", "pixa"), None);
        assert_eq!(adapter.normalize_title("⠙ pixa", "pixa"), None);
        assert_eq!(adapter.normalize_title("⠹ Pixa", "pixa"), None);
        // A task-specific title surfaces with the braille spinner stripped.
        assert_eq!(
            adapter.normalize_title("⠼ refactor adapters", "pixa"),
            Some("refactor adapters".to_owned())
        );
    }

    #[test]
    fn derive_session_title_routes_to_adapter_and_tolerates_silent_clis() {
        // Routes through the registry to the matching adapter.
        assert_eq!(
            derive_session_title(AgentKind::ClaudeCode, "✳ Writing docs", "reverie"),
            Some("Writing docs".to_owned())
        );
        assert_eq!(
            derive_session_title(AgentKind::CodexCli, "⠙ reverie", "reverie"),
            None
        );
        // Cortex emits no title yet: an empty raw never fights the seeded label.
        assert_eq!(
            derive_session_title(AgentKind::CortexCode, "", "reverie"),
            None
        );
    }
}
