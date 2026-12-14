//! Validated actions delivered to an attached terminal by the stream handler.
pub const MAX_INPUT: usize = 128 * 1024;

pub enum TerminalAction {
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
}

pub fn valid_grid(cols: u16, rows: u16) -> bool {
    (1..=500).contains(&cols)
        && (1..=250).contains(&rows)
        && u32::from(cols) * u32::from(rows) <= 64000
}
