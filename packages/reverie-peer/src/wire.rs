//! One authenticated channel inside SSH. Noise binds a saved installation
//! key to the live stream, including when a different account shares the host.
use crate::{Command, Receipt, Workspace};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::io::{self, Read, Write};
use uuid::Uuid;

pub const VERSION: u16 = 4;
pub const MAX_ROWS: usize = 50_000;
const LIMIT: usize = 8 * 1024 * 1024;
const CHUNK: usize = 60 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(tag = "op", deny_unknown_fields)]
pub enum Request {
    Observe {},
    Command {
        request: Command,
    },
    GetOperation {
        owner: Uuid,
        connection: Uuid,
        operation_id: Uuid,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Update {
    pub agents: Option<crate::agents::Exchange>,
    pub workspace: Option<Workspace>,
    pub request: Request,
    pub receipt: Option<Receipt>,
    pub terminal: Option<crate::terminal::TerminalRequest>,
    pub reply: Option<crate::terminal::TerminalReply>,
}

fn invalid(_: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid device message")
}

pub trait Pipe {
    fn send(&mut self, data: &[u8]) -> io::Result<()>;
    fn receive(&mut self) -> io::Result<Vec<u8>>;
}
impl<T: Read + Write> Pipe for T {
    fn send(&mut self, data: &[u8]) -> io::Result<()> {
        write_packet(self, data)
    }
    fn receive(&mut self) -> io::Result<Vec<u8>> {
        read_packet(self)
    }
}
pub(crate) fn write_packet(w: &mut impl Write, data: &[u8]) -> io::Result<()> {
    w.write_all(&u16::try_from(data.len()).map_err(invalid)?.to_be_bytes())?;
    w.write_all(data)?;
    w.flush()
}
pub(crate) fn read_packet(r: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut len = [0; 2];
    r.read_exact(&mut len)?;
    let mut data = vec![0; usize::from(u16::from_be_bytes(len))];
    r.read_exact(&mut data)?;
    Ok(data)
}

fn builder<'a>() -> snow::Builder<'a> {
    snow::Builder::new(
        "Noise_XX_25519_ChaChaPoly_SHA256"
            .parse()
            .expect("static Noise pattern"),
    )
}

pub fn generate_key() -> io::Result<[u8; 32]> {
    let pair = builder().generate_keypair().map_err(invalid)?;
    pair.private.as_slice().try_into().map_err(invalid)
}

pub struct Channel<P> {
    pipe: P,
    cipher: snow::TransportState,
    pub remote_key: [u8; 32],
    pub connection: Uuid,
    pub comparison: String,
}
impl<P: Pipe> Channel<P> {
    pub fn open(mut pipe: P, key: &[u8; 32], dialer: bool) -> io::Result<Self> {
        let builder = builder()
            .local_private_key(key)
            .map_err(invalid)?
            .prologue(b"Reverie paired devices v2")
            .map_err(invalid)?;
        let mut state = if dialer {
            builder.build_initiator()
        } else {
            builder.build_responder()
        }
        .map_err(invalid)?;
        let mut scratch = [0; 256];
        for send in [dialer, !dialer, dialer] {
            if send {
                let n = state.write_message(&[], &mut scratch).map_err(invalid)?;
                pipe.send(&scratch[..n])?;
            } else {
                let packet = pipe.receive()?;
                if packet.len() > 256
                    || state.read_message(&packet, &mut scratch).map_err(invalid)? != 0
                {
                    return Err(invalid("handshake"));
                }
            }
        }
        let hash = state.get_handshake_hash();
        let connection = Uuid::from_slice(&hash[..16]).map_err(invalid)?;
        let digits = u32::from_be_bytes(hash[16..20].try_into().map_err(invalid)?) % 1_000_000;
        let remote_key = state
            .get_remote_static()
            .ok_or_else(|| invalid("identity"))?
            .try_into()
            .map_err(invalid)?;
        Ok(Self {
            pipe,
            cipher: state.into_transport_mode().map_err(invalid)?,
            remote_key,
            connection,
            comparison: format!("{digits:06}"),
        })
    }

    pub fn send(&mut self, value: &impl Serialize) -> io::Result<()> {
        let bytes = serde_json::to_vec(value).map_err(invalid)?;
        self.send_bytes(&bytes)
    }

    pub fn send_bytes(&mut self, bytes: &[u8]) -> io::Result<()> {
        if bytes.is_empty() || bytes.len() > LIMIT {
            return Err(invalid("size"));
        }
        for (i, part) in bytes.chunks(CHUNK).enumerate() {
            let mut plain = Vec::with_capacity(part.len() + 1);
            plain.push(u8::from((i + 1) * CHUNK < bytes.len()));
            plain.extend_from_slice(part);
            let mut packet = vec![0; plain.len() + 16];
            let n = self
                .cipher
                .write_message(&plain, &mut packet)
                .map_err(invalid)?;
            self.pipe.send(&packet[..n])?;
        }
        Ok(())
    }

    pub fn receive<T: DeserializeOwned>(&mut self, max: usize) -> io::Result<T> {
        serde_json::from_slice(&self.receive_bytes(max)?).map_err(invalid)
    }

    pub fn receive_bytes(&mut self, max: usize) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        loop {
            let packet = self.pipe.receive()?;
            if packet.len() > CHUNK + 17 {
                return Err(invalid("chunk"));
            }
            let mut plain = vec![0; packet.len()];
            let n = self
                .cipher
                .read_message(&packet, &mut plain)
                .map_err(invalid)?;
            if n < 2 || bytes.len() + n - 1 > max.min(LIMIT) {
                return Err(invalid("size"));
            }
            bytes.extend_from_slice(&plain[1..n]);
            match plain[0] {
                0 => return Ok(bytes),
                1 if n == CHUNK + 1 => (),
                _ => return Err(invalid("chunk")),
            }
        }
    }
}
