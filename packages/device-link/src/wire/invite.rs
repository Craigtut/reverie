use std::net::SocketAddr;

use base64ct::{Base64UrlUnpadded as Base64, Encoding};
use zeroize::Zeroizing;

use super::{Bytes, Decoder, Secret};
use crate::{
    AttemptId, PeerId,
    driver::{
        Error, Result,
        policy::{Network, Protocols, Purpose},
    },
};

const MAX_SIZE: usize = 512;
pub(crate) const MAX_TEXT: usize = (MAX_SIZE * 8).div_ceil(6);
const MAX_ROUTES: usize = 8;
pub(crate) const LIFETIME: u64 = 120;

pub(crate) struct Invitation {
    pub(crate) host: PeerId,
    pub(crate) attempt: AttemptId,
    pub(crate) secret: Secret<16>,
    pub(crate) expires: u64,
    pub(crate) routes: Vec<SocketAddr>,
}

impl Invitation {
    pub(crate) fn encode(&self, protocols: &Protocols, network: Network) -> Result<Bytes> {
        if !(1..=MAX_ROUTES).contains(&self.routes.len()) {
            return Err(Error::Limit);
        }
        let alpn = protocols.alpn(Purpose::Pair);
        let mut out = Zeroizing::new(Vec::with_capacity(MAX_SIZE));
        out.extend_from_slice(b"DL\x02");
        out.push(alpn.len() as u8);
        out.extend_from_slice(alpn);
        out.extend_from_slice(self.host.as_bytes());
        out.extend_from_slice(&self.attempt.0);
        out.extend_from_slice(&*self.secret);
        out.extend_from_slice(&self.expires.to_be_bytes());
        super::routes::append(&mut out, &self.routes, network)?;
        Ok(out)
    }

    pub(crate) fn display(
        &self,
        protocols: &Protocols,
        network: Network,
    ) -> Result<Zeroizing<String>> {
        Ok(Zeroizing::new(Base64::encode_string(
            &self.encode(protocols, network)?,
        )))
    }

    pub(crate) fn import(
        text: &str,
        protocols: &Protocols,
        network: Network,
        local: PeerId,
        now: u64,
    ) -> Result<Self> {
        if text.len() > MAX_TEXT {
            return Err(Error::Limit);
        }
        let mut buf = Zeroizing::new([0; MAX_SIZE]);
        let bytes = Base64::decode(text, &mut buf[..]).map_err(|_| Error::Malformed)?;
        Self::decode(bytes, protocols, network, local, now)
    }

    fn decode(
        bytes: &[u8],
        protocols: &Protocols,
        network: Network,
        local: PeerId,
        now: u64,
    ) -> Result<Self> {
        if bytes.len() > MAX_SIZE {
            return Err(Error::Limit);
        }
        let mut input = Decoder(bytes);
        if input.take(3)? != b"DL\x02" || input.short(64)? != protocols.alpn(Purpose::Pair) {
            return Err(Error::Protocol);
        }
        let host = PeerId::from_bytes(input.fixed()?).map_err(Error::Identity)?;
        if host == local {
            return Err(Error::Policy);
        }
        let attempt = AttemptId(input.fixed()?);
        let mut secret = Zeroizing::new([0; 16]);
        secret.copy_from_slice(input.take(16)?);
        let expires = u64::from_be_bytes(input.fixed()?);
        if !(1..=LIFETIME).contains(&expires.saturating_sub(now)) {
            return Err(Error::Timeout);
        }
        let routes = super::routes::read(input, network, 1..=MAX_ROUTES)?;
        Ok(Self {
            host,
            attempt,
            secret,
            expires,
            routes,
        })
    }
}
