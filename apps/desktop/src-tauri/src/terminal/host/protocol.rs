//! Private, local protocol. Never expose the host command set to a peer or WebView.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::io::{Read, Write};

use super::super::engine::{EngineConfig, EngineEvent};
use super::super::ingress::{Endpoints, Registration, Targets};
use super::registry::Run;

// v2 retires the one-shot Claude hook. v1 sessions can still invoke it
// after a bundle replacement, so complete that upgrade on quit.
pub const VERSION: u32 = 2;
const LIMIT: usize = 32 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
pub struct Hello {
    pub version: u32,
    pub run: Run,
    pub endpoints: Endpoints,
    pub registration: Option<Registration>,
    pub title: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub enum Bind {
    Start(Box<EngineConfig>, Registration, Targets),
    Recover(Targets),
}

pub fn send(w: &mut impl Write, value: &impl Serialize) -> Result<()> {
    packet(w, 0, &[], &serde_json::to_vec(value)?)
}

pub fn receive<T: DeserializeOwned>(r: &mut impl Read) -> Result<T> {
    let (kind, bytes) = read_packet(r)?;
    ensure!(kind == 0, "expected a control message");
    Ok(serde_json::from_slice(&bytes)?)
}

// Keep terminal data binary. Writing prefix and body into a buffered writer
// avoids a syscall per field without forcing an extra copy of large frames.
fn packet(w: &mut impl Write, kind: u8, prefix: &[u8], body: &[u8]) -> Result<()> {
    let n = prefix.len() + body.len();
    ensure!(n <= LIMIT, "session host packet too large");
    w.write_all(&[kind])?;
    w.write_all(&(n as u32).to_le_bytes())?;
    w.write_all(prefix)?;
    w.write_all(body)?;
    w.flush()?;
    Ok(())
}
fn read_packet(r: &mut impl Read) -> Result<(u8, Vec<u8>)> {
    let mut header = [0; 5];
    r.read_exact(&mut header)?;
    let n = u32::from_le_bytes(header[1..].try_into()?) as usize;
    ensure!(n <= LIMIT, "invalid session host packet length");
    let mut bytes = vec![0; n];
    r.read_exact(&mut bytes)?;
    Ok((header[0], bytes))
}

pub fn send_event(w: &mut impl Write, event: &EngineEvent) -> Result<()> {
    match event {
        EngineEvent::Frame(bytes) => packet(w, 1, &[], bytes),
        EngineEvent::Rows { request_id, bytes } => packet(w, 2, &request_id.to_le_bytes(), bytes),
        _ => send(w, event),
    }
}

pub fn read_event(r: &mut impl Read) -> Result<EngineEvent> {
    let (kind, mut bytes) = read_packet(r)?;
    Ok(match kind {
        0 => serde_json::from_slice(&bytes)?,
        1 => EngineEvent::Frame(bytes),
        2 if bytes.len() >= 8 => {
            let request_id = u64::from_le_bytes(bytes[..8].try_into()?);
            bytes.drain(..8);
            EngineEvent::Rows { request_id, bytes }
        }
        _ => anyhow::bail!("invalid session host event"),
    })
}
