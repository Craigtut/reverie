//! The display response carries a monochrome grid, never markup or a URL.
//! Every row includes the quiet zone. Treat the grid like the invitation.
use qrcodegen::{QrCode, QrCodeEcc};

const BORDER: i32 = 4;

pub(super) fn rows(text: &str) -> Option<Vec<String>> {
    let code = QrCode::encode_text(text, QrCodeEcc::Medium).ok()?;
    let range = -BORDER..code.size() + BORDER;
    Some(
        range
            .clone()
            .map(|y| {
                range
                    .clone()
                    .map(|x| if code.get_module(x, y) { '1' } else { '0' })
                    .collect()
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn i7_i9_invitation_grid_fits_the_full_text_budget_and_keeps_a_clear_border() {
        // 512 bytes, base64url without padding. Synthetic display data only.
        let text = "aB_7-".repeat(137);
        for input in [&text[..160], &text[..683]] {
            let grid = rows(input).unwrap();
            let edge = grid.len();
            assert!(edge <= 185);
            for (y, row) in grid.iter().enumerate() {
                assert_eq!(row.len(), edge);
                for (x, cell) in row.bytes().enumerate() {
                    let border = x < 4 || x >= edge - 4 || y < 4 || y >= edge - 4;
                    assert!(cell == b'0' || (cell == b'1' && !border));
                }
            }
            assert_eq!(grid[4].as_bytes()[4], b'1');
        }
    }
}
