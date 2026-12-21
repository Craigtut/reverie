//! Claude runs this command for the life of its terminal. Only event lines
//! belong on stdout. A broken desktop connection is safe to reconnect, but
//! the bridge never hands out a claimed batch twice.
use reverie_bridge::{BridgeCallError, BridgeTransport, LocalBridgeTransport, handshake};
use reverie_core::bridge_protocol::{MonitorBatch, error_codes};
use serde_json::json;
use std::{
    io::{self, Write},
    time::Duration,
};

pub fn run() {
    let Ok(env) = reverie_bridge::ensure_bridge_env() else {
        return;
    };
    let mut backoff = 1;
    loop {
        // The longest watch is 15 seconds. Reconnect before the listener
        // heartbeat expires even when a proxy stalls without closing.
        if let Ok(mut link) =
            LocalBridgeTransport::connect_with_timeout(&env.socket_path, Duration::from_secs(25))
        {
            match watch(&mut link, &env, &mut backoff) {
                Ok(())
                | Err(BridgeCallError::Server {
                    code: error_codes::AUTH_FAILED | error_codes::METHOD_NOT_FOUND,
                    ..
                }) => return,
                Err(_) => {}
            }
        }
        std::thread::sleep(Duration::from_secs(backoff));
        backoff = (backoff * 2).min(15);
    }
}

fn watch(
    link: &mut impl BridgeTransport,
    env: &reverie_bridge::BridgeEnv,
    backoff: &mut u64,
) -> Result<(), BridgeCallError> {
    handshake(link, env.session_id, &env.secret)?;
    loop {
        let ready: bool = link.call("mail.watch", &json!({}))?;
        *backoff = 1;
        if !ready {
            continue;
        }
        let batch: MonitorBatch = link.call("mail.take", &json!({}))?;
        let Some(event) = batch.event else {
            continue;
        };
        let mut out = io::stdout().lock();
        if event.line.contains(['\r', '\n'])
            || writeln!(out, "{}", event.line)
                .and_then(|_| out.flush())
                .is_err()
        {
            return Ok(());
        }
        let _: bool = link.call("mail.confirm", &json!({"attempt":event.attempt}))?;
    }
}
