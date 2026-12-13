//! Compiled into the two disposable NSIS trial builds only. A mock WebView
//! keeps the installed desktop out of the user's workspace. The updater,
//! installer, launch paths and exit/restart behavior are real.
use super::windows;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{fs, path::Path, time::Duration};
use tauri::test::{mock_builder, mock_context, noop_assets};
use tauri_plugin_updater::UpdaterExt;

pub(crate) fn run(trial: &str) -> Result<()> {
    let config: Value = serde_json::from_str(trial)?;
    let exe = std::env::current_exe()?;
    let dir = exe.parent().unwrap();
    ensure!(windows::installed(&exe));
    ensure!(dir.file_name().unwrap() == config["product"].as_str().unwrap());
    if config["version"] == "0.0.2" {
        fs::write(dir.join("reopened"), "0.0.2")?;
        return Ok(());
    }
    let result = handoff(dir, &exe, &config);
    fs::write(dir.join("failed"), format!("{result:?}"))?;
    result
}

fn handoff(dir: &Path, exe: &Path, config: &Value) -> Result<()> {
    let package = Path::new(config["installer"].as_str().unwrap());
    let bytes = fs::read(package)?;
    let signature = fs::read_to_string(package.with_extension("exe.sig"))?;
    let server = tiny_http::Server::http("127.0.0.1:0").map_err(anyhow::Error::from_boxed)?;
    let base = format!("http://{}", server.server_addr().to_ip().unwrap());
    let feed = json!({
        "version":"0.0.2",
        "platforms":{"windows-x86_64-nsis":{
            "signature":signature.trim(), "url":format!("{base}/installer.exe")
        }}
    });
    let mut wrong = feed.clone();
    wrong["version"] = json!("0.0.3");
    let mut context = mock_context(noop_assets());
    context.package_info_mut().version = "0.0.1".parse()?;
    context.package_info_mut().name = config["product"].as_str().unwrap().into();
    context.config_mut().plugins.0.insert(
        "updater".into(),
        json!({
            "pubkey":config["publicKey"], "requireSignedVersion":true,
            "endpoints":[format!("{base}/latest.json")], "dangerousInsecureTransportProtocol":true,
            "windows":{"installMode":"quiet"}
        }),
    );
    let app = mock_builder()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .build(context)?;
    let updater = app.updater_builder().on_before_exit(|| {}).build()?;
    let wrong = updater
        .restore_update(wrong)?
        .context("Missing version check")?;
    ensure!(windows::inspect(&wrong, &bytes).is_err());
    let serve = std::thread::spawn(move || -> Result<()> {
        for (path, data) in [
            ("/latest.json", feed.to_string().into_bytes()),
            ("/installer.exe", bytes),
        ] {
            let request = server
                .recv_timeout(Duration::from_secs(10))?
                .context("No update request")?;
            ensure!(request.url() == path);
            request.respond(tiny_http::Response::from_data(data))?;
        }
        Ok(())
    });
    let (update, mut data) = tauri::async_runtime::block_on(async {
        let update = updater.check().await?.context("Missing Windows update")?;
        let data = update.download(|_, _| {}, || {}).await?;
        anyhow::Ok((update, data))
    })?;
    serve.join().unwrap()?;
    data[100] ^= 1;
    ensure!(windows::inspect(&update, &data).is_err());
    data[100] ^= 1;
    ensure!(windows::inspect(&update, &data)? == crate::terminal::host::VERSION as u64);
    let root = package.parent().unwrap();
    crate::terminal::host::windows_image::reap(root);
    windows::check_helpers(root, exe)?;
    windows::install(&update, &data, !dir.join("quit").exists())
}
