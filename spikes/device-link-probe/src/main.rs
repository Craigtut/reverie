//! Standalone WP0 experiments. No persisted state or product dependencies.
mod driver;
mod retention;

use anyhow::Result;
use std::time::Duration;
use tokio::time::timeout;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    match std::env::args().nth(1).as_deref() {
        Some("clients") => timeout(Duration::from_secs(180), retention::clients()).await?,
        Some("retention") => timeout(Duration::from_secs(180), retention::measure()).await?,
        _ => anyhow::bail!("run with retention or use cargo test"),
    }
}

#[cfg(test)]
mod tls;

#[cfg(test)]
mod listener;

#[cfg(test)]
mod sockets;

#[cfg(test)]
mod frames;

#[test]
fn q8_i8_mdns_keeps_port_mapping_out() -> Result<()> {
    let graph = std::process::Command::new(env!("CARGO"))
        .args([
            "tree",
            "--offline",
            "--locked",
            "--prefix",
            "none",
            "--format",
            "{p} [{f}]",
        ])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()?;
    anyhow::ensure!(graph.status.success());
    let tree = std::str::from_utf8(&graph.stdout)?;
    anyhow::ensure!(!tree.contains("portmapper"));
    for package in [
        "iroh v1.7.0 [tls-ring,tls-ring-ml-kem]",
        "noq v1.7.0 [ring,ring-ml-kem,runtime-tokio,rustls]",
        "iroh-mdns-address-lookup v0.6.1 []",
    ] {
        anyhow::ensure!(tree.lines().any(|line| line == package));
    }
    Ok(())
}
