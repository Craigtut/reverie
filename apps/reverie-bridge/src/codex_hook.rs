//! `reverie-codex-hook`: the Codex CLI lifecycle-hook forwarder.
//!
//! Codex runs this both as a `type="command"` hook (installed per-session via
//! `-c`, see `reverie_core::codex_hooks`) and as its external `notify` command.
//! Hook JSON arrives on stdin; `agent-turn-complete` notification JSON arrives
//! as the first argument. The helper POSTs either form verbatim to Reverie's
//! localhost hook server at
//! `/hooks/codex/<token>`, where `translate_codex` turns it into an
//! `ActivityState`.
//!
//! The per-session token and port arrive in the environment
//! (`REVERIE_HOOK_TOKEN` / `REVERIE_HOOK_PORT`), never in the command string, so
//! the command string stays byte-identical across launches: its bytes are what
//! Codex's hook trust hash is computed over, and a stable string keeps the
//! pre-seeded trust valid.
//!
//! Codex runs hooks SYNCHRONOUSLY INLINE in the turn, so the lifecycle events
//! (SessionStart / UserPromptSubmit) must be fast and must never fail the
//! turn: those paths exit 0 with a tightly bounded socket budget, and a missing
//! server or env is a silent no-op. The rollout watcher still supplies tool and
//! interruption detail, and process exit remains the final backstop.
//!
//! `PermissionRequest` is the deliberate exception. There the turn is *already*
//! blocked on the user, so this hook is allowed to block: the server holds the
//! connection open until the user answers Reverie's native approval card, then
//! replies with the decision body. We read that body and relay it verbatim to our
//! stdout, which Codex parses as this hook's PermissionRequest decision (allow /
//! deny), short-circuiting Codex's own prompt. If the server times out and
//! replies with no body, we print nothing and Codex shows its own prompt
//! (deny-safe).

use std::env;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::process::{Command, ExitCode};
use std::time::Duration;

/// Localhost connect/write budget, and the read budget for the fast lifecycle
/// events. Generous for a healthy local server, tight enough that a downed server
/// can never stall the agent's turn.
const SHORT_TIMEOUT: Duration = Duration::from_millis(750);

/// Read budget for a `PermissionRequest`: the server parks the connection while
/// the user answers the card. Sits above the server's own decision wait (570s)
/// and just under Codex's 600s hook ceiling, so we relay either the decision or
/// the server's no-decision reply before Codex abandons the hook.
const APPROVAL_READ_TIMEOUT: Duration = Duration::from_secs(595);

fn main() -> ExitCode {
    // Best-effort: the agent's turn must never fail because of us, so we always
    // exit 0 regardless of what happened.
    if let Ok((body, is_notification)) = read_payload() {
        let _ = forward(&body);
        if is_notification {
            let _ = run_chained_notifier(&body);
        }
    }
    ExitCode::SUCCESS
}

/// Read Codex's two invocation forms. External notifications append one JSON
/// argument; lifecycle command hooks write their JSON to stdin.
fn read_payload() -> std::io::Result<(Vec<u8>, bool)> {
    if let Some(argument) = env::args_os().nth(1) {
        return Ok((argument.to_string_lossy().into_owned().into_bytes(), true));
    }

    let mut body = Vec::new();
    std::io::stdin().read_to_end(&mut body)?;
    Ok((body, false))
}

fn forward(body: &[u8]) -> std::io::Result<()> {
    // No token/port means Reverie is not listening for this session: nothing to
    // do. (Reverie always injects both for the sessions it instruments.)
    let (Ok(port), Ok(token)) = (
        env::var("REVERIE_HOOK_PORT"),
        env::var("REVERIE_HOOK_TOKEN"),
    ) else {
        return Ok(());
    };

    let payload: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
    let event = payload["hook_event_name"].as_str().unwrap_or_default();
    let is_permission = event == "PermissionRequest";

    let Ok(addr) = format!("127.0.0.1:{port}").parse::<SocketAddr>() else {
        return Ok(());
    };
    let mut stream = TcpStream::connect_timeout(&addr, SHORT_TIMEOUT)?;
    stream.set_write_timeout(Some(SHORT_TIMEOUT))?;
    stream.set_read_timeout(Some(if is_permission {
        APPROVAL_READ_TIMEOUT
    } else {
        SHORT_TIMEOUT
    }))?;

    let header = format!(
        "POST /hooks/codex/{token} HTTP/1.1\r\n\
         Host: 127.0.0.1:{port}\r\n\
         Content-Type: application/json\r\n\
         Content-Length: {len}\r\n\
         Connection: close\r\n\
         \r\n",
        len = body.len(),
    );
    stream.write_all(header.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()?;

    if is_permission || event == "UserPromptSubmit" {
        const MAX_REPLY: u64 = 64 * 1024;
        let mut reply = Vec::new();
        stream.take(MAX_REPLY + 1).read_to_end(&mut reply)?;
        if reply.len() <= MAX_REPLY as usize
            && let Some(json) = hook_response(&reply, event)
        {
            std::io::stdout().write_all(json)?;
        }
    } else {
        let _ = stream.read(&mut [0u8; 256]);
    }
    Ok(())
}

/// Invoke the notifier Codex would have run without Reverie's per-process
/// override. The shell serializes the original argv as JSON in the environment.
/// We execute it directly, without a shell, and append the untouched Codex JSON
/// argument just as Codex does.
fn run_chained_notifier(body: &[u8]) -> std::io::Result<()> {
    let Ok(encoded) = env::var("REVERIE_CODEX_NOTIFY_CHAIN") else {
        return Ok(());
    };
    let Ok(command) = serde_json::from_str::<Vec<String>>(&encoded) else {
        return Ok(());
    };
    let Some(program) = command.first() else {
        return Ok(());
    };
    let payload = String::from_utf8_lossy(body);
    let _ = Command::new(program)
        .args(&command[1..])
        .arg(payload.as_ref())
        .status()?;
    Ok(())
}

// Only relay complete, successful replies for this exact event. Hook errors
// and malformed permission responses must leave the decision to Codex.
fn hook_response<'a>(response: &'a [u8], event: &str) -> Option<&'a [u8]> {
    let split = response.windows(4).position(|w| w == b"\r\n\r\n")?;
    let mut lines = std::str::from_utf8(&response[..split]).ok()?.lines();
    if lines.next()?.split_whitespace().nth(1)? != "200" {
        return None;
    }
    let body = &response[split + 4..];
    let length = lines
        .filter_map(|s| s.split_once(':'))
        .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))?
        .1
        .trim()
        .parse::<usize>()
        .ok()?;
    let result: serde_json::Value = serde_json::from_slice(body).ok()?;
    (body.len() == length && result["hookSpecificOutput"]["hookEventName"] == event).then_some(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_complete_matching_successes() {
        let body = r#"{"hookSpecificOutput":{"hookEventName":"UserPromptSubmit","additionalContext":"notice"}}"#;
        let reply = format!(
            "HTTP/1.0 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let parse = |s: &str| hook_response(s.as_bytes(), "UserPromptSubmit").is_some();
        assert!(parse(&reply));
        assert!(!parse(&reply.replace("200", "204")));
        assert!(!parse(&reply.replace("200", "500")));
        assert!(!parse(&reply[..reply.len() - 1]));
        assert!(!parse(&format!("{reply} ")));
        assert!(hook_response(reply.as_bytes(), "PermissionRequest").is_none());
    }
}
