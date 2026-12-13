// Optional sparse trailer shared by live frames and history. Older readers
// stop after the last cell. Row ordinals also work for noncontiguous diffs.
use super::{Reader, TerminalRow, WireDecodeError};
use reverie_core::terminal::TerminalHyperlink;

pub(super) fn encode(out: &mut Vec<u8>, rows: &[TerminalRow]) {
    let start = out.len();
    for (i, row) in rows.iter().enumerate() {
        for link in &row.hyperlinks {
            if out.len() - start >= 1024 * 1024 {
                return;
            }
            let Ok(len) = u16::try_from(link.href.len()) else {
                continue;
            };
            out.extend_from_slice(&(i as u32).to_le_bytes());
            out.extend_from_slice(&link.start_col.to_le_bytes());
            out.extend_from_slice(&link.end_col.to_le_bytes());
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(link.href.as_bytes());
        }
    }
}

pub(super) fn decode(
    reader: &mut Reader<'_>,
    rows: &mut [TerminalRow],
) -> Result<(), WireDecodeError> {
    while reader.pos < reader.bytes.len() {
        let value = reader.u32("link.row")?;
        let row = rows
            .get_mut(value as usize)
            .ok_or(WireDecodeError::InvalidEnum {
                field: "link.row",
                value,
            })?;
        let start_col = reader.u16("link.start")?;
        let end_col = reader.u16("link.end")?;
        let len = reader.u16("link.length")? as usize;
        let href = std::str::from_utf8(reader.take(len, "link.href")?)
            .map_err(|_| WireDecodeError::InvalidUtf8 { field: "link.href" })?;
        row.hyperlinks.push(TerminalHyperlink {
            start_col,
            end_col,
            href: href.into(),
        });
    }
    Ok(())
}
