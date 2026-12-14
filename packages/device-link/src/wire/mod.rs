//! Canonical, purpose-specific encodings for device-links-wire.md.
use crate::driver::{Error, Result};
use zeroize::Zeroizing;

pub(crate) type Bytes = Zeroizing<Vec<u8>>;
pub(crate) type Secret<const N: usize> = Zeroizing<[u8; N]>;

pub(crate) fn random<const N: usize>() -> Result<Secret<N>> {
    let mut buf = Zeroizing::new([0; N]);
    getrandom::fill(&mut *buf).map_err(|_| Error::Authentication)?;
    Ok(buf)
}

pub(crate) fn concat(parts: &[&[u8]]) -> Bytes {
    let mut out = Zeroizing::new(Vec::with_capacity(parts.iter().map(|v| v.len()).sum()));
    for part in parts {
        out.extend_from_slice(part);
    }
    out
}

struct Decoder<'a>(&'a [u8]);

impl<'a> Decoder<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (bytes, rest) = self.0.split_at_checked(n).ok_or(Error::Malformed)?;
        self.0 = rest;
        Ok(bytes)
    }

    fn fixed<const N: usize>(&mut self) -> Result<[u8; N]> {
        Ok(self.take(N)?.try_into().unwrap())
    }

    fn byte(&mut self) -> Result<u8> {
        Ok(self.fixed::<1>()?[0])
    }

    fn field(&mut self, size: usize, max: usize) -> Result<&'a [u8]> {
        if size > max {
            return Err(Error::Limit);
        }
        self.take(size)
    }

    fn short(&mut self, max: usize) -> Result<&'a [u8]> {
        let n = self.byte()? as usize;
        self.field(n, max)
    }

    fn long(&mut self, max: usize) -> Result<&'a [u8]> {
        let n = u16::from_be_bytes(self.fixed()?) as usize;
        self.field(n, max)
    }

    fn end(self) -> Result<()> {
        self.0.is_empty().then_some(()).ok_or(Error::Malformed)
    }
}

pub(crate) mod invite;
pub(crate) mod profile;
pub(crate) mod routes;
pub(crate) mod transcript;

pub(crate) fn opener(
    value: &[u8; 32],
    connection: crate::ConnectionId,
    kind: u8,
    from: crate::driver::policy::Direction,
) -> Bytes {
    let direction = match from {
        crate::driver::policy::Direction::Dial => 0,
        crate::driver::policy::Direction::Accept => 1,
    };
    concat(&[&[0x13], value, &connection.0, &[kind, direction]])
}

#[cfg(test)]
mod tests;
