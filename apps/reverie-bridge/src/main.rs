//! Keep global registrations outside Reverie quiet with an empty catalog.
mod monitor;
use rmcp::ServiceExt;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    if std::env::args().nth(1).as_deref() == Some("--monitor") {
        return monitor::run();
    }
    let server = reverie_bridge::mcp::Server::start();
    match server.serve(rmcp::transport::stdio()).await {
        Ok(service) => {
            let _ = service.waiting().await;
        }
        Err(error) => eprintln!("reverie-bridge: {error}"),
    }
}
