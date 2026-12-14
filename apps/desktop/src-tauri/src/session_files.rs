//! Durable records and locks inside the channel's private session directory.
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

fn options() -> OpenOptions {
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    options
}

pub fn read(path: &Path) -> io::Result<File> {
    let file = options().read(true).open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("invalid session record"));
    }
    Ok(file)
}

pub fn lock_file(path: &Path, create: bool) -> io::Result<File> {
    let file = options()
        .create(create)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("invalid lock file"));
    }
    Ok(file)
}

pub fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    stage(path, bytes)?.publish()
}

/// Only publication can affect a reader of the destination or its journal.
pub(crate) struct Staged<'a>(&'a Path, std::path::PathBuf);

pub(crate) fn stage<'a>(path: &'a Path, bytes: &[u8]) -> io::Result<Staged<'a>> {
    let temporary = path.with_extension("pending");
    let mut file = options()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&temporary)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(Staged(path, temporary))
}

impl Staged<'_> {
    pub(crate) fn publish(self) -> io::Result<()> {
        let Self(path, temporary) = self;
        fs::rename(temporary, path)?;
        #[cfg(unix)]
        File::open(path.parent().unwrap())?.sync_all()?;
        Ok(())
    }
}
