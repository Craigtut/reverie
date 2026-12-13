//! A run's public-to-the-CLI endpoints live until the host exits. Only the
//! authenticated supervisor can replace their private upstream destinations.

mod bridge;
mod hooks;
mod registration;

use reverie_core::local_ipc::{LocalListener, LocalStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;

use anyhow::{Result, anyhow};
use serde::{Deserialize, Serialize};
use tiny_http::Server;

pub(crate) use registration::Registration;

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Endpoints {
    pub hook_port: u16,
    pub bridge_socket: PathBuf,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct Targets {
    hook_port: Option<u16>,
    bridge_socket: Option<PathBuf>,
}

#[derive(Default)]
struct Routes {
    registration: Registration,
    targets: Targets,
    epoch: u64,
    hooks_ready: bool,
    stopped: bool,
    hook_streams: Vec<std::sync::Weak<std::net::TcpStream>>,
}

impl Routes {
    fn advance(&mut self) {
        self.epoch += 1;
        self.hooks_ready = false;
        for socket in self.hook_streams.drain(..).filter_map(|s| s.upgrade()) {
            let _ = socket.shutdown(std::net::Shutdown::Both);
        }
    }
}

type SharedRoutes = Arc<Mutex<Routes>>;

pub(crate) struct HostIngress {
    endpoints: Endpoints,
    routes: SharedRoutes,
    hooks: hooks::Dispatcher,
}

impl HostIngress {
    pub fn bind(private_run_dir: &Path) -> Result<Self> {
        let server = Arc::new(Server::http("127.0.0.1:0").map_err(|e| anyhow!("{e}"))?);
        let hook_port = server
            .server_addr()
            .to_ip()
            .ok_or_else(|| anyhow!("invalid hook address"))?
            .port();
        let routes = SharedRoutes::default();
        let bridge_socket = private_run_dir.join("bridge");
        let hooks = hooks::Dispatcher::start(server.clone(), routes.clone())?;
        let listener = LocalListener::bind(&bridge_socket)?;
        let ingress = Self {
            endpoints: Endpoints {
                hook_port,
                bridge_socket,
            },
            routes: routes.clone(),
            hooks,
        };
        thread::Builder::new()
            .name("host-bridge".into())
            .spawn(move || bridge::listen(listener, routes))?;
        Ok(ingress)
    }

    pub fn endpoints(&self) -> Endpoints {
        self.endpoints.clone()
    }

    pub fn attach(&self, registration: Registration, targets: Targets) {
        let mut routes = self.routes.lock().unwrap();
        routes.registration = registration;
        routes.targets = targets;
        routes.advance();
        drop(routes);
        self.hooks.changed();
    }

    pub fn detach(&self) {
        let mut routes = self.routes.lock().unwrap();
        routes.targets = Targets::default();
        routes.advance();
        drop(routes);
        self.hooks.changed();
    }
}

impl Drop for HostIngress {
    fn drop(&mut self) {
        self.routes.lock().unwrap().stopped = true;
        self.detach();
        // Wake accept without polling. The host owns this private directory.
        let _ = LocalStream::connect(&self.endpoints.bridge_socket);
        #[cfg(unix)]
        let _ = std::fs::remove_file(&self.endpoints.bridge_socket);
    }
}

#[cfg(test)]
mod tests;
