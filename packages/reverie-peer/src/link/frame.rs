//! Validate the host's little-endian terminal wire without allocating rows.
//! Keep in sync with terminal/wire.rs and its sparse hyperlink trailer.
use super::{HISTORY_BYTES, History, Invalid};
use crate::terminal::valid_grid;

struct Reader<'a>(&'a [u8]);
impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], Invalid> {
        let (head, tail) = self.0.split_at_checked(n).ok_or(Invalid)?;
        self.0 = tail;
        Ok(head)
    }
    fn byte(&mut self, max: u8) -> Result<u8, Invalid> {
        let n = self.take(1)?[0];
        (n <= max).then_some(n).ok_or(Invalid)
    }
    fn word(&mut self) -> Result<u16, Invalid> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn count(&mut self) -> Result<u32, Invalid> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn text(&mut self) -> Result<(), Invalid> {
        let len = self.word()?;
        std::str::from_utf8(self.take(len as usize)?).map_err(|_| Invalid)?;
        Ok(())
    }
    fn rows(&mut self, count: u32, viewport: Option<u16>, cols: u16) -> Result<(), Invalid> {
        for _ in 0..count {
            if let Some(height) = viewport {
                if self.word()? >= height {
                    return Err(Invalid);
                }
                self.byte(1)?;
            }
            let cells = self.word()?;
            if cells > cols {
                return Err(Invalid);
            }
            for _ in 0..cells {
                if self.word()? >= cols {
                    return Err(Invalid);
                }
                self.take(2)?;
                if self.word()? >> 8 > 5 {
                    return Err(Invalid);
                }
                let colors = self.byte(3)?;
                self.take(3 * colors.count_ones() as usize)?;
                self.text()?;
            }
        }
        while !self.0.is_empty() {
            if self.count()? >= count {
                return Err(Invalid);
            }
            self.take(4)?;
            self.text()?;
        }
        Ok(())
    }
}

pub fn frame_header(bytes: &[u8]) -> Result<(u32, bool), Invalid> {
    let mut r = Reader(bytes);
    if bytes.len() > HISTORY_BYTES || r.byte(1)? != 1 {
        return Err(Invalid);
    }
    let generation = r.count()?;
    let full = r.byte(2)? == 2;
    let cols = r.word()?;
    let height = r.word()?;
    if !valid_grid(cols, height) {
        return Err(Invalid);
    }
    let flags = r.byte(7)?;
    r.byte(3)?;
    if flags & 4 != 0 {
        r.take(4)?;
    }
    r.take(9)?; // modes, foreground and background
    if r.byte(1)? == 1 {
        r.take(3)?;
    }
    r.take(12)?;
    if r.count()? != u32::from(height) {
        return Err(Invalid);
    }
    r.byte(1)?;
    r.take(8)?;
    let count = r.count()?;
    if count > u32::from(height) {
        return Err(Invalid);
    }
    r.rows(count, Some(height), cols)?;
    Ok((generation, full))
}

impl History {
    pub fn validate_band(&self, bytes: &[u8]) -> Result<(), Invalid> {
        let mut r = Reader(bytes);
        if bytes.len() > HISTORY_BYTES || r.byte(2)? != 2 || r.count()? != self.generation {
            return Err(Invalid);
        }
        let start = u64::from_le_bytes(r.take(8)?.try_into().unwrap());
        let count = r.count()?;
        // The host clamps the start to the eviction floor and keeps the
        // requested count. A forward shift can exceed the original end.
        if start < self.start || count > self.count || start.checked_add(count.into()).is_none() {
            return Err(Invalid);
        }
        r.rows(count, None, 500)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn truncated_frame_and_impossible_row_counts_fail_before_rendering() {
        let mut frame = vec![1, 1, 0, 0, 0, 2, 80, 0, 24, 0];
        frame.resize(51, 0);
        frame[34] = 24;
        assert!(frame_header(&frame).is_ok());
        for end in 0..frame.len() {
            assert!(frame_header(&frame[..end]).is_err());
        }
        frame[47] = 25;
        assert!(frame_header(&frame).is_err());
    }
}
