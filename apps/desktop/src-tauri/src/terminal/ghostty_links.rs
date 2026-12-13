// Collect OSC 8 targets from the same viewport snapshot as the visible cells.
// Only linked rows require extra cell checks. Limit the expansion of repeated URIs.
use libghostty_vt::{
    Terminal,
    terminal::{Point, PointCoordinate},
};
use reverie_core::terminal::TerminalHyperlink;

#[derive(Default)]
pub(super) struct Collector {
    scratch: Vec<u8>,
    row: Vec<TerminalHyperlink>,
    bytes: usize,
}

impl Collector {
    pub(super) fn push(&mut self, terminal: &Terminal<'_, '_>, row: u16, col: u16, width: u16) {
        if self.bytes >= 1024 * 1024 {
            return;
        }
        let Ok(cell) = terminal.grid_ref(Point::Viewport(PointCoordinate {
            x: col,
            y: row.into(),
        })) else {
            return;
        };
        self.scratch.resize(16384, 0);
        let Ok(len) = cell.hyperlink_uri(&mut self.scratch) else {
            return;
        };
        let Ok(href) = std::str::from_utf8(&self.scratch[..len]) else {
            return;
        };
        if href.is_empty() {
            return;
        }
        let end_col = col.saturating_add(width);
        if let Some(last) = self.row.last_mut()
            && last.end_col == col
            && last.href == href
        {
            last.end_col = end_col;
            return;
        }
        self.bytes += len;
        self.row.push(TerminalHyperlink {
            start_col: col,
            end_col,
            href: href.into(),
        });
    }

    pub(super) fn finish_row(&mut self) -> Vec<TerminalHyperlink> {
        std::mem::take(&mut self.row)
    }
}

#[cfg(test)]
mod tests {
    use super::super::GhosttyTerminalState;

    #[test]
    fn osc8_tracks_wide_cells_target_only_changes_and_history() {
        let mut t = GhosttyTerminalState::new(32, 3).unwrap();
        for uri in ["file:///a.md", "file:///b.md"] {
            t.write(format!("\r>\x1b]8;;{uri}\x1b\\a 文字\x1b]8;;\x1b\\!").as_bytes());
            let frame = t.frame().unwrap();
            let links = &frame.rows[0].hyperlinks;
            assert_eq!(links.len(), 1);
            assert_eq!((links[0].start_col, links[0].end_col), (1, 7));
            assert_eq!(links[0].href, uri);
        }
        t.write(b"\r\nnext\r\nnext\r\nnext");
        let history = t.read_rows(0, 2).unwrap();
        assert_eq!(history[0].hyperlinks[0].href, "file:///b.md");
        assert!(history[1].hyperlinks.is_empty());
    }
}
