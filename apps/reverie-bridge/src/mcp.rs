//! rmcp owns stdio negotiation, framing and cancellation. Authenticated IPC
//! streams are leased per call so a waiting reader cannot hold up a reply.
use crate::{BridgeCallError, BridgeEnv, BridgeTransport, LocalBridgeTransport, handshake, tools};
use rmcp::{ErrorData, RoleServer, ServerHandler, model::*, service::RequestContext};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio::sync::Semaphore;

struct Runtime {
    env: BridgeEnv,
    idle: Mutex<Vec<LocalBridgeTransport>>,
    slots: Arc<Semaphore>,
}
impl Runtime {
    fn connect(env: &BridgeEnv) -> anyhow::Result<LocalBridgeTransport> {
        let mut link = LocalBridgeTransport::connect(&env.socket_path)?;
        handshake(&mut link, env.session_id, &env.secret)?;
        Ok(link)
    }
    fn call(&self, method: &str, args: &Value) -> anyhow::Result<Value> {
        let link = self.idle.lock().unwrap().pop();
        let mut link = match link {
            Some(link) => link,
            None => Self::connect(&self.env)?,
        };
        let result = link.call(method, args);
        if matches!(result, Ok(_) | Err(BridgeCallError::Server { .. })) {
            self.idle.lock().unwrap().push(link);
        }
        Ok(result?)
    }
}
pub struct Server {
    runtime: Option<Arc<Runtime>>,
    legacy: bool,
}
impl Server {
    pub fn start() -> Self {
        match Self::connected() {
            Ok(server) => server,
            Err(err) => {
                eprintln!("reverie-bridge unavailable: {err}");
                Self {
                    runtime: None,
                    legacy: false,
                }
            }
        }
    }
    fn connected() -> anyhow::Result<Self> {
        let env = crate::ensure_bridge_env()?;
        let mut link = Runtime::connect(&env)?;
        let legacy = match link.call::<_, Value>("mail.ready", &json!({})) {
            Err(BridgeCallError::Server { code: -32601, .. }) => true,
            // A detached session host can still recover on the next call.
            Err(BridgeCallError::Server { code: -32603, .. }) | Ok(_) => false,
            Err(e) => return Err(e.into()),
        };
        Ok(Self {
            runtime: Some(Arc::new(Runtime {
                env,
                idle: Mutex::new(vec![link]),
                slots: Arc::new(Semaphore::new(6)),
            })),
            legacy,
        })
    }
}

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        let info = ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(
                "reverie-bridge",
                env!("CARGO_PKG_VERSION"),
            ));
        if self.runtime.is_some() {
            info.with_instructions(tools::GUIDANCE)
        } else {
            info
        }
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let tools = if self.runtime.is_none() {
            vec![]
        } else if self.legacy {
            tools::legacy()
        } else {
            tools::catalog()
        };
        let mut result = ListToolsResult::default();
        result.tools = tools;
        Ok(result)
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let method = tools::method(&request.name)
            .ok_or_else(|| ErrorData::invalid_params("Unknown tool", None))?;
        let Some(runtime) = &self.runtime else {
            return Ok(
                CallToolResult::structured_error(json!({"error":"Bridge unavailable"})).into(),
            );
        };
        let mut args = Value::Object(request.arguments.unwrap_or_default());
        // Release the upstream IPC waiter within one second of cancellation.
        // Only repeat read operations, never a mutation or acknowledgement.
        let wait = if method == "mail.inbox" {
            args["waitMs"].as_u64().unwrap_or(0)
        } else {
            0
        };
        let deadline =
            std::time::Instant::now() + std::time::Duration::from_millis(wait.min(25_000));
        if wait > 25_000 {
            return Ok(CallToolResult::structured_error(
                json!({"error":"Maximum wait is 25000 ms"}),
            )
            .into());
        }
        loop {
            let runtime = runtime.clone();
            let Ok(permit) = runtime.slots.clone().try_acquire_owned() else {
                return Ok(CallToolResult::structured_error(
                    json!({"error":"Bridge busy. Retry later."}),
                )
                .into());
            };
            if wait > 0 {
                args["waitMs"] = json!(
                    deadline
                        .saturating_duration_since(std::time::Instant::now())
                        .as_millis()
                        .min(1000) as u64
                );
            }
            let params = args.clone();
            let result = tokio::select! {
                biased;
                _=context.ct.cancelled()=>return Err(ErrorData::internal_error("Cancelled",None)),
                r=tokio::task::spawn_blocking(move||{
                    let _permit=permit;
                    runtime.call(method,&params)
                })=>r.map_err(|_|ErrorData::internal_error("Bridge worker stopped",None))?,
            };
            match result {
                Ok(v)
                    if wait > 0
                        && v["messages"].as_array().is_some_and(Vec::is_empty)
                        && v["nextCursor"].is_null()
                        && std::time::Instant::now() < deadline =>
                {
                    args.as_object_mut().unwrap().remove("ack");
                }
                Ok(v) => return Ok(CallToolResult::structured(v).into()),
                Err(e) => {
                    return Ok(
                        CallToolResult::structured_error(json!({"error":e.to_string()})).into(),
                    );
                }
            }
        }
    }
}
