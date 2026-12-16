use super::{
    Invalid,
    codec::{decode, encode},
};
use crate::{
    Run,
    terminal::{MAX_INPUT, valid_grid},
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

// The only non-frame reply to an opening instruction. A screen starts with
// kind 1 and cannot be confused with this single-byte refusal.
pub const CONTROL_IN_USE: &[u8] = &[0];
pub const HISTORY_BYTES: usize = 1024 * 1024;
pub const HEADER_BYTES: usize = 512;
pub const TERMINAL_BYTES: usize = HEADER_BYTES + 2 + MAX_INPUT;

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Attachment {
    pub owner: Uuid,
    pub connection: Uuid,
    pub run: Run,
    pub id: Uuid,
}
impl Attachment {
    pub fn valid(self) -> bool {
        [
            self.owner,
            self.connection,
            self.run.session_id,
            self.run.terminal_id,
            self.id,
        ]
        .iter()
        .all(|v| !v.is_nil())
    }
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct History {
    pub attachment: Attachment,
    pub request: Uuid,
    pub generation: u32,
    pub start: u64,
    pub count: u32,
}

impl History {
    pub fn encode(&self) -> Result<Vec<u8>, Invalid> {
        if !self.attachment.valid()
            || self.request.is_nil()
            || !(1..=4096).contains(&self.count)
            || self.start.checked_add(self.count as u64).is_none()
        {
            return Err(Invalid);
        }
        encode(self, HEADER_BYTES)
    }
    pub fn decode(bytes: &[u8]) -> Result<Self, Invalid> {
        let value: Self = decode(bytes, HEADER_BYTES)?;
        value.encode()?;
        Ok(value)
    }
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", deny_unknown_fields)]
pub enum Operation {
    Attach { cols: u16, rows: u16 },
    TakeControl { cols: u16, rows: u16 },
    Applied,
    Input,
    Paste,
    Resize { cols: u16, rows: u16 },
    Renew,
    Release,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Instruction {
    pub attachment: Attachment,
    pub sequence: u64,
    pub generation: u32,
    pub op: Operation,
}

impl Instruction {
    fn check(self, text: &str) -> Result<(), Invalid> {
        use Operation::*;
        if !self.attachment.valid()
            || self.sequence == u64::MAX
            || (self.sequence == 0) != matches!(self.op, Attach { .. } | TakeControl { .. })
            || !match self.op {
                Input | Paste => (1..=MAX_INPUT).contains(&text.len()),
                Attach { cols, rows } | TakeControl { cols, rows } | Resize { cols, rows } => {
                    valid_grid(cols, rows) && text.is_empty()
                }
                _ => text.is_empty(),
            }
        {
            return Err(Invalid);
        }
        Ok(())
    }

    // Keep the UTF-8 payload out of JSON so the text budget does not depend
    // on escaping, and check it before allocating an input string.
    pub fn encode(self, text: &str) -> Result<Vec<u8>, Invalid> {
        self.check(text)?;
        let header = encode(&self, HEADER_BYTES)?;
        let mut bytes = Vec::with_capacity(2 + header.len() + text.len());
        bytes.extend_from_slice(&(header.len() as u16).to_be_bytes());
        bytes.extend_from_slice(&header);
        bytes.extend_from_slice(text.as_bytes());
        Ok(bytes)
    }

    pub fn decode(bytes: &[u8]) -> Result<(Self, &str), Invalid> {
        let [hi, lo, rest @ ..] = bytes else {
            return Err(Invalid);
        };
        let (header, body) = rest
            .split_at_checked(u16::from_be_bytes([*hi, *lo]) as usize)
            .ok_or(Invalid)?;
        if body.len() > MAX_INPUT {
            return Err(Invalid);
        }
        let cmd: Self = decode(header, HEADER_BYTES)?;
        let text = std::str::from_utf8(body).map_err(|_| Invalid)?;
        cmd.check(text)?;
        Ok((cmd, text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn i9_terminal_limits_are_in_bytes_and_history_ranges_cannot_wrap() {
        let attachment = Attachment {
            owner: Uuid::new_v4(),
            connection: Uuid::new_v4(),
            run: Run {
                session_id: Uuid::new_v4(),
                terminal_id: Uuid::new_v4(),
            },
            id: Uuid::new_v4(),
        };
        let history = History {
            attachment,
            request: Uuid::new_v4(),
            generation: 1,
            start: 8,
            count: 1,
        };
        let mut band = vec![2, 1, 0, 0, 0, 9, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0];
        assert!(history.validate_band(&band).is_ok());
        for (index, value) in [(1, 2), (5, 7), (13, 2)] {
            let old = band[index];
            band[index] = value;
            assert!(history.validate_band(&band).is_err());
            band[index] = old;
        }
        assert!(history.validate_band(&band[..18]).is_err());
        let cmd = Instruction {
            attachment,
            sequence: 1,
            generation: 2,
            op: Operation::Paste,
        };
        let text = "é".repeat(MAX_INPUT / 2);
        let mut bytes = cmd.encode(&text).unwrap();
        assert_eq!(Instruction::decode(&bytes).unwrap().1, text);
        bytes.push(1);
        assert!(Instruction::decode(&bytes).is_err());
        assert!(Instruction::decode(&[0, 5, 0]).is_err());
        assert!(
            History {
                attachment,
                request: Uuid::new_v4(),
                generation: 2,
                start: u64::MAX,
                count: 1
            }
            .encode()
            .is_err()
        );
    }
}
