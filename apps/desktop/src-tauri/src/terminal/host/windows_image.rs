//! Run installed Windows session hosts from one private copy per desktop
//! lifetime. A mapped host image must not pin the installed exe or Ghostty.
//! The NSIS marker stays open across the entire handoff and host lifetime.
use anyhow::{Context, Result, ensure};
use reverie_core::local_ipc::private_directory;
use std::{
    fs::{self, File, OpenOptions},
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};
use uuid::Uuid;
use windows_sys::Win32::{
    Foundation::ERROR_SHARING_VIOLATION,
    Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE,
        FILE_SHARE_READ,
    },
};

const MARKER: &str = "reverie-hosts.lock";
const EXE: &str = "reverie-host.exe";
const DLL: &str = "ghostty-vt.dll";
const BRIDGE: &str = "reverie-bridge.exe";
const PREFIX: &str = "payload-";

fn hold(path: &Path) -> Result<File> {
    Ok(OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)?)
}

pub fn host_guard() -> Result<Option<File>> {
    let Some(marker) = std::env::args_os().nth(2).map(PathBuf::from) else {
        return Ok(None);
    };
    ensure!(
        marker.is_absolute() && marker.file_name() == Some(MARKER.as_ref()),
        "Invalid installer marker"
    );
    Ok(Some(hold(&marker)?))
}

struct Image {
    executable: PathBuf,
    _files: [File; 2],
}

fn payload_dir(root: &Path) -> Result<PathBuf> {
    let dir = root.join(format!("{PREFIX}{}", Uuid::new_v4()));
    private_directory(&dir)?;
    Ok(dir)
}

// CLIs launch the installed MCP path directly and can keep it mapped for
// days. Move the mapped image out of setup's way without breaking stdio.
// Leave an identical file for new clients and for a cancelled installation.
pub(crate) fn prepare_bridge(root: &Path, installed: &Path) -> Result<()> {
    use std::os::windows::fs::MetadataExt;
    let path = installed.with_file_name(BRIDGE);
    let writable = || OpenOptions::new().write(true).share_mode(0).open(&path);
    match writable() {
        Ok(_) => return Ok(()),
        Err(error) if error.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32) => {}
        Err(error) => return Err(error.into()),
    }
    let mut source = OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
        .open(&path)?;
    let meta = source.metadata()?;
    ensure!(
        meta.is_file() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
        "Invalid Windows bridge image"
    );
    let mut copy =
        tempfile::NamedTempFile::new_in(path.parent().context("Missing install directory")?)?;
    ensure!(
        meta.len() > 0 && std::io::copy(&mut source, &mut copy)? == meta.len(),
        "Incomplete Windows bridge image"
    );
    copy.as_file().sync_all()?;
    let copy = copy.into_temp_path();
    let dir = payload_dir(root)?;
    let retired = dir.join(BRIDGE);
    if let Err(error) = fs::rename(&path, &retired) {
        let _ = fs::remove_dir(dir);
        return Err(error.into());
    }
    if let Err(error) = copy.persist_noclobber(&path) {
        // Never replace a concurrent install. A hard link restores the
        // original name without clobbering a file that just appeared.
        if !path.try_exists()? {
            fs::hard_link(&retired, &path).context("Could not restore the Windows bridge")?;
        }
        return Err(error.into());
    }
    writable()?;
    Ok(())
}

fn stage(root: &Path, installed: &Path) -> Result<Image> {
    let dir = payload_dir(root)?;
    let executable = dir.join(EXE);
    let library = dir.join(DLL);
    for (source, target) in [
        (installed.to_owned(), &executable),
        (installed.with_file_name(DLL), &library),
    ] {
        let mut input = hold(&source)?;
        let len = input.metadata()?.len();
        let mut output = File::create_new(target)?;
        ensure!(
            len > 0 && std::io::copy(&mut input, &mut output)? == len,
            "Incomplete host image"
        );
        output.sync_all()?;
    }
    Ok(Image {
        _files: [hold(&executable)?, hold(&library)?],
        executable,
    })
}

pub fn command(root: &Path, installed: &Path, arg: &str) -> Result<(Command, Option<File>)> {
    static IMAGE: OnceLock<Image> = OnceLock::new();
    let marker = installed.with_file_name(MARKER);
    // Development builds and older installers retain their original lock behavior.
    if !marker.try_exists()? {
        let mut command = Command::new(installed);
        command.arg(arg);
        return Ok((command, None));
    }
    let guard = hold(&marker)?;
    // The owner serializes launches. Never trust files left by an earlier desktop.
    if IMAGE.get().is_none() {
        let copy = stage(root, installed).context("Unable to prepare the Windows session host")?;
        let _ = IMAGE.set(copy);
    }
    let mut command = Command::new(&IMAGE.get().unwrap().executable);
    command.arg(arg).arg(marker);
    Ok((command, Some(guard)))
}

// The workspace owner runs this before its first launch. Leave any directory
// with an in-use image alone, including when the prior desktop crashed.
pub fn reap(root: &Path) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(suffix) = name.to_str().and_then(|s| s.strip_prefix(PREFIX)) else {
            continue;
        };
        let dir = entry.path();
        if Uuid::parse_str(suffix).is_err() || private_directory(&dir).is_err() {
            continue;
        }
        let files = [dir.join(EXE), dir.join(DLL), dir.join(BRIDGE)];
        if files.iter().any(
            |path| match OpenOptions::new().write(true).share_mode(0).open(path) {
                Ok(_) => false,
                Err(error) => error.kind() != std::io::ErrorKind::NotFound,
            },
        ) {
            continue;
        }
        for path in files {
            let _ = fs::remove_file(path);
        }
        let _ = fs::remove_dir(dir);
    }
}
