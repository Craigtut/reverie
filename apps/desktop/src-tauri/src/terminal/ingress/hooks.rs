//! Only the host holds a CLI's HTTP request. Replay bounded lifecycle events
//! after a disconnect and re-present unanswered permission requests on the
//! new runtime, preserving the host's original monotonic deadline.
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::sync::{Arc, Condvar};
use std::thread;
use std::time::{Duration, Instant};

use super::SharedRoutes;
use anyhow::{Result, ensure};
use reverie_core::hook_server::{
    APPROVAL_BUDGET_HEADER, APPROVAL_DECISION_TIMEOUT, HookSource, MAX_HOOK_BODY_BYTES,
    requires_approval,
};
use tiny_http::{Method, Request, Response, Server};

const MAX_BACKLOG: usize = 64;
const MAX_WAITERS: usize = 8;
const SHORT_WAIT: Duration = Duration::from_secs(2);

pub(super) struct Dispatcher {
    server: Arc<Server>,
    owners: Arc<Condvar>,
}

impl Dispatcher {
    pub(super) fn start(server: Arc<Server>, routes: SharedRoutes) -> Result<Self> {
        let owners = Arc::new(Condvar::new());
        let dispatcher = Self {
            server: server.clone(),
            owners: owners.clone(),
        };
        thread::Builder::new()
            .name("host-hook".into())
            .spawn(move || {
                let mut backlog = VecDeque::<Fact>::new();
                let waiters = Arc::new(());
                loop {
                    // A transient upstream failure can leave the last lifecycle
                    // event queued indefinitely if the CLI goes quiet. Sleep
                    // indefinitely only while detached or caught up.
                    let retry =
                        !backlog.is_empty() && routes.lock().unwrap().targets.hook_port.is_some();
                    let request = if retry {
                        server.recv_timeout(Duration::from_secs(1)).ok().flatten()
                    } else {
                        server.recv().ok()
                    };
                    let received = Instant::now();
                    let (target, hook, epoch) = {
                        let state = routes.lock().unwrap();
                        if state.stopped {
                            return;
                        }
                        (
                            state.targets.hook_port,
                            state.registration.hook.clone(),
                            state.epoch,
                        )
                    };
                    if let Some(port) = target {
                        while let Some(fact) = backlog.front() {
                            if fact.post(port, None, &routes, epoch).is_err() {
                                break;
                            }
                            backlog.pop_front();
                        }
                        // Reinstall the current approval only after older
                        // activity has reached the new runtime.
                        let mut state = routes.lock().unwrap();
                        if state.epoch == epoch && !state.hooks_ready && backlog.is_empty() {
                            state.hooks_ready = true;
                            owners.notify_all();
                        }
                    }
                    let Some(mut request) = request else { continue };
                    let Some((source, _)) = hook.filter(|(source, token)| {
                        request.method() == &Method::Post
                            && request.url() == reverie_core::hook_config::hook_path(*source, token)
                    }) else {
                        let _ = request.respond(Response::empty(401));
                        continue;
                    };
                    let fact = match Fact::read(&mut request, source) {
                        Ok(fact) => fact,
                        Err(status) => {
                            let _ = request.respond(Response::empty(status));
                            continue;
                        }
                    };
                    if fact.requires_approval {
                        if Arc::strong_count(&waiters) > MAX_WAITERS {
                            finish(request, None);
                            continue;
                        }
                        let slot = waiters.clone();
                        let owners = owners.clone();
                        let routes = routes.clone();
                        let deadline = received + APPROVAL_DECISION_TIMEOUT;
                        let _ = thread::Builder::new().name("host-permission".into()).spawn(
                            move || {
                                let _slot = slot;
                                finish(request, fact.wait(&routes, &owners, deadline));
                            },
                        );
                        continue;
                    }
                    let response = target
                        .filter(|_| backlog.is_empty())
                        .and_then(|port| fact.post(port, None, &routes, epoch).ok());
                    if response.is_none() {
                        let mut state = routes.lock().unwrap();
                        if state.epoch == epoch {
                            state.hooks_ready = false;
                        }
                        drop(state);
                        if backlog.len() >= MAX_BACKLOG {
                            // Keep the most recent native identity across a burst.
                            let first = usize::from(backlog[0].boundary);
                            backlog.remove(first);
                            eprintln!("[host] detached hook backlog exceeded capacity");
                        }
                        if fact.boundary {
                            backlog.retain(|f| !f.boundary);
                        }
                        backlog.push_back(fact);
                    }
                    // A disconnected pre-turn helper must not wait for reconnection.
                    finish(request, response);
                }
            })?;
        Ok(dispatcher)
    }

    pub(super) fn changed(&self) {
        self.owners.notify_all();
        self.server.unblock();
    }
}

struct Fact {
    path: String,
    body: Vec<u8>,
    requires_approval: bool,
    boundary: bool,
}

impl Fact {
    fn read(request: &mut Request, source: HookSource) -> Result<Self, u16> {
        if request
            .body_length()
            .is_some_and(|n| n > MAX_HOOK_BODY_BYTES)
        {
            return Err(413);
        }
        let mut body = Vec::new();
        request
            .as_reader()
            .take(MAX_HOOK_BODY_BYTES as u64 + 1)
            .read_to_end(&mut body)
            .map_err(|_| 400u16)?;
        if body.len() > MAX_HOOK_BODY_BYTES {
            return Err(413);
        }
        let payload: serde_json::Value = serde_json::from_slice(&body).map_err(|_| 400u16)?;
        Ok(Self {
            path: request.url().to_owned(),
            body,
            requires_approval: requires_approval(source, &payload),
            boundary: payload["hook_event_name"] == "SessionStart",
        })
    }

    fn wait(&self, routes: &SharedRoutes, owners: &Condvar, deadline: Instant) -> Option<Vec<u8>> {
        let mut attempted = None;
        loop {
            let (state, _) = owners
                .wait_timeout_while(
                    routes.lock().unwrap(),
                    deadline.checked_duration_since(Instant::now())?,
                    |s| !s.stopped && (!s.hooks_ready || Some(s.epoch) == attempted),
                )
                .ok()?;
            if state.stopped || Instant::now() >= deadline {
                return None;
            }
            let port = state.targets.hook_port?;
            let epoch = state.epoch;
            drop(state);
            attempted = Some(epoch);
            // A lost upstream reply can never imply consent. Wait for another
            // supervisor before requesting a fresh decision.
            if let Ok(response) = self.post(port, Some(deadline), routes, epoch) {
                if routes.lock().unwrap().epoch == epoch && Instant::now() < deadline {
                    return Some(response);
                }
            }
        }
    }

    fn post(
        &self,
        port: u16,
        deadline: Option<Instant>,
        routes: &SharedRoutes,
        epoch: u64,
    ) -> Result<Vec<u8>> {
        let socket = Arc::new(TcpStream::connect_timeout(
            &(Ipv4Addr::LOCALHOST, port).into(),
            SHORT_WAIT,
        )?);
        {
            let mut state = routes.lock().unwrap();
            ensure!(state.epoch == epoch, "runtime changed");
            state.hook_streams.retain(|s| s.strong_count() > 0);
            state.hook_streams.push(Arc::downgrade(&socket));
        }
        let timeout = deadline
            .map(|d| d.saturating_duration_since(Instant::now()))
            .unwrap_or(SHORT_WAIT);
        socket.set_read_timeout(Some(timeout))?;
        socket.set_write_timeout(Some(timeout.min(SHORT_WAIT)))?;
        let mut stream = &*socket;
        write!(
            stream,
            "POST {} HTTP/1.0\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{APPROVAL_BUDGET_HEADER}: {}\r\nConnection: close\r\n\r\n",
            self.path,
            self.body.len(),
            timeout.as_millis()
        )?;
        stream.write_all(&self.body)?;
        let mut bytes = Vec::new();
        let mut response = stream.take(1024 * 1024);
        // On Windows, shutdown from another thread can leave an in-flight
        // recv blocked until the original approval expires. Check ownership
        // between reads so a replacement desktop can reissue the request.
        #[cfg(windows)]
        if let Some(deadline) = deadline {
            socket.set_nonblocking(true)?;
            loop {
                ensure!(Instant::now() < deadline, "approval timed out");
                ensure!(routes.lock().unwrap().epoch == epoch, "runtime changed");
                match response.read_to_end(&mut bytes) {
                    Ok(_) => break,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(80));
                    }
                    Err(e) => return Err(e.into()),
                }
            }
        } else {
            response.read_to_end(&mut bytes)?;
        }
        #[cfg(not(windows))]
        response.read_to_end(&mut bytes)?;
        ensure!(
            bytes.starts_with(b"HTTP/1.0 ") && bytes.windows(4).any(|w| w == b"\r\n\r\n"),
            "incomplete hook response"
        );
        ensure!(
            bytes.starts_with(b"HTTP/1.0 2"),
            "hook delivery was not acknowledged"
        );
        Ok(bytes)
    }
}

fn finish(request: Request, response: Option<Vec<u8>>) {
    if let Some(response) = response {
        let mut writer = request.into_writer();
        let _ = writer.write_all(&response);
        let _ = writer.flush();
    } else {
        let _ = request.respond(Response::empty(204));
    }
}
