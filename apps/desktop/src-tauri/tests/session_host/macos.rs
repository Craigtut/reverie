//! The updater uses the real plugin with a temporary executable path. No feed,
//! WebView, release key or installed app is needed for this replacement.
use super::*;
use anyhow::Context;
use tauri::test::{mock_builder, mock_context, noop_assets};
use tauri_plugin_updater::UpdaterExt;

#[path = "../../src/updates/bundle.rs"]
mod bundle;

const ID: &str = "com.muselab.reverie.update-trial.dev";
const APP: &str = "Reverie Update Trial.app";

fn check_install(app: &Path, version: &str) -> Result<()> {
    let info = plist::Value::from_file(app.join("Contents/Info.plist"))?;
    let dict = info.as_dictionary().context("Missing app information")?;
    ensure!(dict["CFBundleIdentifier"].as_string() == Some(ID));
    ensure!(dict["CFBundleShortVersionString"].as_string() == Some(version));
    ensure!(
        Command::new("/usr/bin/codesign")
            .args(["--verify", "--deep", "--strict"])
            .arg(app)
            .status()?
            .success()
    );
    Ok(())
}

#[test]
#[ignore = "driven by scripts/macos-update.sh"]
fn signed_replacement() -> Result<()> {
    let source = PathBuf::from(
        std::env::var_os("REVERIE_UPDATE_TRIAL").context("Use scripts/macos-update.sh")?,
    );
    let key = fs::read_to_string(source.join("key.pub"))?;
    let signature = fs::read_to_string(source.join("next.app.tar.gz.sig"))?;
    let mut archive = fs::read(source.join("next.app.tar.gz"))?;

    // Never target a caller-supplied installation. Only replace our own copy.
    let temp = tempfile::tempdir()?;
    let installed = temp.path().join(APP);
    ensure!(
        Command::new("/bin/cp")
            .arg("-cR")
            .arg(source.join("0.0.1").join(APP))
            .arg(&installed)
            .status()?
            .success()
    );
    check_install(&installed, "0.0.1")?;
    let bin = installed.join("Contents/MacOS");
    let executable = bin.join("reverie-desktop");

    let mut context = mock_context(noop_assets());
    context.package_info_mut().version = "0.0.1".parse()?;
    context.config_mut().plugins.0.insert(
        "updater".into(),
        json!({
            "pubkey": key.trim(), "requireSignedVersion": true,
            "endpoints": ["https://update.invalid/unused"]
        }),
    );
    let app = mock_builder()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .build(context)?;
    let updater = app.updater_builder().executable_path(&executable).build()?;
    let offer = |version: &str| {
        updater.restore_update(json!({
            "version":version, "platforms":{"darwin-aarch64":{
                "signature": signature.trim(), "url":"https://update.invalid/next.app.tar.gz"
            }}
        }))
    };
    ensure!(offer("0.0.1")?.is_none());
    let update = offer("0.0.2")?.context("Update was not offered")?;
    ensure!(offer("0.0.3")?.unwrap().verify(&archive).is_err());
    archive[0] ^= 1;
    ensure!(update.install(&archive).is_err());
    archive[0] ^= 1;
    check_install(&installed, "0.0.1")?;
    update.verify(&archive)?;
    let protocol = bundle::inspect(&archive, ID, &update.version)?;
    let contract =
        plist::Value::from_reader(std::io::Cursor::new(include_bytes!("../../Info.plist")))?;
    ensure!(
        protocol.is_some()
            && protocol
                == contract.as_dictionary().unwrap()["ReverieSessionHostProtocol"]
                    .as_unsigned_integer()
    );

    exercise_session(&executable, Some(&bin.join("reverie-codex-hook")), || {
        update.install(&archive)?;
        check_install(&installed, "0.0.2")
    })
}
