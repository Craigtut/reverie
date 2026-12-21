//! Keep the MCP helper's stream open across desktop replacements. Each
//! synchronous call gets one freshly authenticated upstream connection.
//! Never retry a mutation after losing the response.
use reverie_core::local_ipc::{LocalListener, LocalStream};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use anyhow::{Result, ensure};
use reverie_core::PROTOCOL_VERSION;
use reverie_core::bridge_protocol::{
    BridgeError, BridgeRequest, BridgeResponse, DEFAULT_MAX_LINE_BYTES, HandshakeParams,
    HandshakeResult, error_codes, methods,
};

use super::SharedRoutes;

pub(super) fn listen(listener: LocalListener, routes: SharedRoutes) {
    let clients = Arc::new(());
    for stream in listener.incoming().flatten() {
        if routes.lock().unwrap().stopped {
            return;
        }
        if Arc::strong_count(&clients) > 16 {
            continue;
        }
        let slot = clients.clone();
        let routes = routes.clone();
        let _ = thread::Builder::new()
            .name("host-helper".into())
            .spawn(move || {
                let _slot = slot;
                let _ = serve(stream, routes);
            });
    }
}

fn read_frame<T: serde::de::DeserializeOwned>(reader: &mut BufReader<LocalStream>) -> Result<T> {
    let mut bytes = Vec::new();
    reader
        .take(DEFAULT_MAX_LINE_BYTES as u64)
        .read_until(b'\n', &mut bytes)?;
    ensure!(bytes.last() == Some(&b'\n'), "incomplete bridge frame");
    Ok(serde_json::from_slice(&bytes)?)
}

fn write_frame(stream: &mut LocalStream, value: &impl serde::Serialize) -> Result<()> {
    let mut bytes = serde_json::to_vec(value)?;
    bytes.push(b'\n');
    stream.write_all(&bytes)?;
    Ok(())
}

fn serve(stream: LocalStream, routes: SharedRoutes) -> Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let mut helper = BufReader::new(stream);
    let handshake: BridgeRequest = read_frame(&mut helper)?;
    let params: HandshakeParams = serde_json::from_value(handshake.params.clone())?;
    let registered = routes.lock().unwrap().registration.bridge.clone();
    let Some(session) = registered.filter(|s| {
        handshake.method == methods::HANDSHAKE
            && s.session_id == params.session_id
            && s.matches_secret(&params.secret)
    }) else {
        return write_frame(
            helper.get_mut(),
            &BridgeResponse::err(
                handshake.id,
                BridgeError::new(error_codes::AUTH_FAILED, "invalid session credentials"),
            ),
        );
    };
    write_frame(
        helper.get_mut(),
        &BridgeResponse::ok(
            handshake.id,
            &HandshakeResult {
                address: session.address,
                protocol_version: PROTOCOL_VERSION,
            },
        ),
    )?;
    helper.get_mut().set_read_timeout(None)?;
    loop {
        let request: BridgeRequest = read_frame(&mut helper)?;
        let (path, epoch) = {
            let state = routes.lock().unwrap();
            // On reattach, replay any interruption or permission hooks before
            // a monitor can claim a batch for the restored session.
            let blocked = request.method == "mail.take" && !state.hooks_ready;
            (
                state.targets.bridge_socket.clone().filter(|_| !blocked),
                state.epoch,
            )
        };
        let response = match path {
            Some(path) => {
                forward(&path, &handshake, &request, &routes, epoch).unwrap_or_else(|_| {
                    unavailable(request.id, "runtime connection lost, call outcome unknown")
                })
            }
            None => unavailable(request.id, "runtime temporarily unavailable"),
        };
        write_frame(helper.get_mut(), &response)?;
    }
}

fn unavailable(id: i64, message: &str) -> BridgeResponse {
    BridgeResponse::err(id, BridgeError::new(error_codes::INTERNAL_ERROR, message))
}

fn forward(
    path: &Path,
    handshake: &BridgeRequest,
    request: &BridgeRequest,
    routes: &SharedRoutes,
    epoch: u64,
) -> Result<BridgeResponse> {
    let stream = LocalStream::connect(path)?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let mut runtime = BufReader::new(stream);
    write_frame(runtime.get_mut(), handshake)?;
    let auth: BridgeResponse = read_frame(&mut runtime)?;
    ensure!(
        auth.id == handshake.id && auth.is_ok(),
        "runtime rejected helper"
    );
    if routes.lock().unwrap().epoch != epoch {
        return Ok(unavailable(request.id, "runtime temporarily unavailable"));
    }
    runtime
        .get_mut()
        .set_read_timeout(Some(Duration::from_secs(680)))?;
    write_frame(runtime.get_mut(), request)?;
    let response: BridgeResponse = read_frame(&mut runtime)?;
    ensure!(response.id == request.id, "unexpected bridge reply");
    Ok(response)
}
