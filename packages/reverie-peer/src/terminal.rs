//! A single ordered terminal exchange. Replies carry binary frame and row
//! data separately from the small control envelope.
use crate::Run;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const MAX_BINARY: usize = 3 * 1024 * 1024;
pub const MAX_INPUT: usize = 128 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TerminalRequest {
    pub owner: Uuid,
    pub connection: Uuid,
    pub run: Run,
    pub attachment: Uuid,
    pub sequence: u64,
    pub action: TerminalAction,
}

#[derive(Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum TerminalAction {
    Attach {
        cols: u16,
        rows: u16,
    },
    Poll,
    Input {
        input: String,
    },
    Paste {
        text: String,
    },
    Resize {
        cols: u16,
        rows: u16,
    },
    History {
        start_id: u64,
        count: u32,
        generation: u32,
    },
    Release,
}

pub fn valid_grid(cols: u16, rows: u16) -> bool {
    (1..=500).contains(&cols)
        && (1..=250).contains(&rows)
        && u32::from(cols) * u32::from(rows) <= 64000
}

impl TerminalRequest {
    pub fn valid(&self) -> bool {
        use TerminalAction::*;
        !self.attachment.is_nil()
            && !self.run.session_id.is_nil()
            && !self.run.terminal_id.is_nil()
            && (self.sequence == 0) == matches!(self.action, Attach { .. })
            && self.sequence < u64::MAX
            && match &self.action {
                Attach { cols, rows } | Resize { cols, rows } => valid_grid(*cols, *rows),
                History {
                    count, start_id, ..
                } => {
                    (1..=4096).contains(count) && start_id.checked_add(u64::from(*count)).is_some()
                }
                Input { input } | Paste { text: input } => (1..=MAX_INPUT).contains(&input.len()),
                Poll | Release => true,
            }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerminalReply {
    pub attachment: Uuid,
    pub sequence: u64,
    pub status: TerminalStatus,
    pub binary: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy)]
pub enum TerminalStatus {
    Ok,
    Unavailable,
    Interrupted,
    TooLarge,
}
