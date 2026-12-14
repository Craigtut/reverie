//! Inspect only bytes whose signature the updater already verified. Release
//! feed metadata alone cannot promise compatibility with a live terminal.
use anyhow::{Context, Result, ensure};
use std::{
    collections::HashSet,
    io::Cursor,
    path::{Component, Path},
};

const HELPERS: [&str; 3] = [
    "reverie-bridge",
    "reverie-bridge-preturn-hook",
    "reverie-codex-hook",
];

pub(super) fn inspect(bytes: &[u8], identifier: &str, version: &str) -> Result<Option<u64>> {
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(bytes));
    let mut info = None;
    let mut root = None;
    let mut destinations = HashSet::new();
    let mut executables = HashSet::new();
    let mut ghostty = false;
    for entry in archive.entries()? {
        let mut entry = entry?;
        // Tauri strips the first component. Inspect exactly one app so
        // another entry can't replace a file we already checked.
        let full = entry.path()?;
        let mut parts = full.components();
        let Some(Component::Normal(app)) = parts.next() else {
            anyhow::bail!("Invalid update bundle path.");
        };
        let path = parts.as_path().to_owned();
        let kind = entry.header().entry_type();
        ensure!(
            root.get_or_insert_with(|| app.to_owned()) == app
                && Path::new(app).extension().is_some_and(|ext| ext == "app")
                && parts.all(|c| matches!(c, Component::Normal(_)))
                && (kind.is_dir() || (kind.is_file() && !path.as_os_str().is_empty()))
                && destinations.insert(path.as_os_str().to_ascii_lowercase()),
            "Unexpected or repeated path in the update bundle."
        );
        if kind.is_dir() || entry.size() == 0 {
            continue;
        }
        if path == Path::new("Contents/Info.plist") {
            ensure!(
                info.is_none() && entry.size() <= 1_048_576,
                "Invalid update bundle information."
            );
            let mut data = Vec::new();
            std::io::Read::read_to_end(&mut entry, &mut data)?;
            info = Some(plist::Value::from_reader(Cursor::new(data))?);
        } else if path == Path::new("Contents/Frameworks/libghostty-vt.dylib") {
            ghostty = true;
        } else if path.parent() == Some(Path::new("Contents/MacOS"))
            && entry.header().mode()? & 0o111 != 0
        {
            executables.insert(path);
        }
    }
    let info = info.context("Missing update bundle information.")?;
    let dict = info
        .as_dictionary()
        .context("Invalid update bundle information.")?;
    let text = |key: &str| dict.get(key).and_then(plist::Value::as_string);
    ensure!(
        text("CFBundleIdentifier") == Some(identifier)
            && text("CFBundleShortVersionString") == Some(version),
        "The downloaded app does not match this installation or the announced version."
    );
    let main = "reverie-desktop";
    ensure!(
        text("CFBundleExecutable") == Some(main),
        "Unexpected main executable in the update."
    );
    for name in HELPERS.into_iter().chain([main]) {
        ensure!(
            executables.contains(&Path::new("Contents/MacOS").join(name)),
            "The update is missing {name}."
        );
    }
    ensure!(ghostty, "The update is missing its terminal library.");
    Ok(dict
        .get("ReverieSessionHostProtocol")
        .and_then(plist::Value::as_unsigned_integer))
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::GzEncoder};

    fn update(omit: Option<&str>) -> Vec<u8> {
        let mut archive = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
        let mut file = |path: &str, bytes: &[u8]| {
            let mut header = tar::Header::new_gnu();
            header.set_size(bytes.len() as u64);
            header.set_mode(0o755);
            archive
                .append_data(&mut header, format!("Reverie.app/Contents/{path}"), bytes)
                .unwrap();
        };
        file(
            "Info.plist",
            br#"<plist version="1.0"><dict>
                <key>CFBundleIdentifier</key><string>trial</string>
                <key>CFBundleShortVersionString</key><string>0.0.1</string>
                <key>CFBundleExecutable</key><string>reverie-desktop</string>
                <key>ReverieSessionHostProtocol</key><integer>1</integer>
            </dict></plist>"#,
        );
        file("Frameworks/libghostty-vt.dylib", b"x");
        file("MacOS/reverie-desktop", b"x");
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
        let names = config["bundle"]["externalBin"].as_array().unwrap();
        assert_eq!(names.len(), 3);
        for path in names {
            let name = path.as_str().unwrap().strip_prefix("binaries/").unwrap();
            assert!(HELPERS.contains(&name));
            if Some(name) != omit {
                file(&format!("MacOS/{name}"), b"x");
            }
        }
        archive.into_inner().unwrap().finish().unwrap()
    }

    #[test]
    fn direct_link_update_requires_all_three_agent_helpers() {
        assert_eq!(inspect(&update(None), "trial", "0.0.1").unwrap(), Some(1));
        for helper in HELPERS {
            let error = inspect(&update(Some(helper)), "trial", "0.0.1").unwrap_err();
            assert!(error.to_string().contains(helper));
        }
    }

    #[test]
    fn reject_ambiguous_install_destinations() {
        let first = "Reverie.app/Contents/MacOS/reverie-codex-hook";
        for second in [
            "Other.app/Contents/MacOS/reverie-bridge",
            "Reverie.app/Contents/MacOS/Reverie-Codex-Hook",
        ] {
            let mut archive = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
            for name in [first, second] {
                let mut header = tar::Header::new_gnu();
                header.set_size(1);
                header.set_mode(0o755);
                archive.append_data(&mut header, name, &b"x"[..]).unwrap();
            }
            let bytes = archive.into_inner().unwrap().finish().unwrap();
            let error = inspect(&bytes, "trial", "0.0.1").unwrap_err();
            assert!(error.to_string().contains("repeated path"));
        }
    }
}
