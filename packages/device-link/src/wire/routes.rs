//! Invitations and admitted peers share one canonical address encoding.
use super::{Bytes, Decoder, concat, transcript::verify};
use crate::{
    ConnectionId, Network,
    driver::{Error, Result},
};
use std::net::{IpAddr, SocketAddr};

pub(crate) const MAX: usize = 16;
pub(crate) const FRAME: usize = 1 + 32 + 16 + 1 + MAX * 19;

pub(super) fn append(out: &mut Bytes, routes: &[SocketAddr], network: Network) -> Result<()> {
    if routes.len() > MAX {
        return Err(Error::Limit);
    }
    out.push(routes.len() as u8);
    let mut seen = Vec::with_capacity(routes.len());
    for address in routes {
        let route = network.route(*address)?;
        if seen.contains(&route) {
            return Err(Error::Route);
        }
        seen.push(route);
        match route.ip() {
            IpAddr::V4(ip) => {
                out.push(4);
                out.extend_from_slice(&ip.octets());
            }
            IpAddr::V6(ip) => {
                out.push(6);
                out.extend_from_slice(&ip.octets());
            }
        }
        out.extend_from_slice(&route.port().to_be_bytes());
    }
    Ok(())
}
pub(super) fn read(
    mut input: Decoder<'_>,
    network: Network,
    range: std::ops::RangeInclusive<usize>,
) -> Result<Vec<SocketAddr>> {
    let count = input.byte()? as usize;
    if !range.contains(&count) {
        return Err(Error::Limit);
    }
    let mut routes = Vec::with_capacity(count);
    for _ in 0..count {
        let ip = match input.byte()? {
            4 => IpAddr::from(input.fixed::<4>()?),
            6 => IpAddr::from(input.fixed::<16>()?),
            _ => return Err(Error::Route),
        };
        let route = network.route(SocketAddr::new(ip, u16::from_be_bytes(input.fixed()?)))?;
        if route.ip() != ip || routes.contains(&route) {
            return Err(Error::Route);
        }
        routes.push(route);
    }
    input.end()?;
    Ok(routes)
}
pub(crate) fn report(
    value: &[u8; 32],
    id: ConnectionId,
    routes: &[SocketAddr],
    network: Network,
) -> Result<Bytes> {
    let mut out = concat(&[&[0x14], value, id.as_bytes()]);
    append(&mut out, routes, network)?;
    Ok(out)
}
pub(crate) fn parse(
    bytes: &[u8],
    value: &[u8; 32],
    id: ConnectionId,
    network: Network,
) -> Result<Vec<SocketAddr>> {
    let mut input = Decoder(bytes);
    if input.byte()? != 0x14 {
        return Err(Error::Protocol);
    }
    verify(input.take(32)?, value)?;
    verify(input.take(16)?, id.as_bytes())?;
    read(input, network, 0..=MAX)
}
