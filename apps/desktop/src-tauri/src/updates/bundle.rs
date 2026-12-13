//! Inspect only bytes whose signature the updater already verified. Release
//! feed metadata alone cannot promise compatibility with a live terminal.
use anyhow::{Context, Result, ensure};
use std::{
    collections::HashSet,
    io::Cursor,
    path::{Path, PathBuf},
};

const HELPERS: [&str; 4] = [
    "reverie-bridge",
    "reverie-bridge-preturn-hook",
    "reverie-codex-hook",
    "reverie-peer",
];

pub(super) fn inspect(bytes: &[u8], identifier: &str, version: &str) -> Result<Option<u64>> {
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(bytes));
    let mut info = None;
    let mut executables = HashSet::new();
    let mut ghostty = false;
    for entry in archive.entries()? {
        let mut entry = entry?;
        if !entry.header().entry_type().is_file() || entry.size() == 0 {
            continue;
        }
        // Tauri's installer strips the first component of the app archive.
        let path: PathBuf = entry.path()?.iter().skip(1).collect();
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
    let main = text("CFBundleExecutable").context("The update has no main executable.")?;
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
    #[test]
    fn advertised_contract_matches_host() {
        let contract = format!(
            "!define REVERIE_HOST_PROTOCOL {}",
            crate::terminal::host::VERSION
        );
        assert!(
            include_str!("../../native/installer.nsh")
                .lines()
                .any(|line| line == contract)
        );
        let info =
            plist::Value::from_reader(std::io::Cursor::new(include_bytes!("../../Info.plist")))
                .unwrap();
        assert_eq!(
            info.as_dictionary().unwrap()["ReverieSessionHostProtocol"].as_unsigned_integer(),
            Some(crate::terminal::host::VERSION as u64)
        );
    }
}
