//! Opt-in local transport for the SSH relay. The locator only selects a
//! listener. The owner authenticates the peer before sending workspace data.
use crate::local_ipc::{LocalListener, LocalStream};
use std::{io, path::PathBuf};
use uuid::Uuid;

#[cfg(unix)]
use std::{
    fs,
    os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt},
};

#[cfg(unix)]
fn directory(id: Uuid) -> PathBuf {
    // The SSH login and desktop may have different temporary directories.
    // SAFETY: geteuid has no preconditions.
    let uid = unsafe { libc::geteuid() };
    PathBuf::from(format!("/tmp/reverie-peer-{uid}-{}", id.simple()))
}

#[cfg(windows)]
fn pipe_key(id: Uuid) -> PathBuf {
    // local_ipc hashes this key and verifies the pipe owner's SID.
    PathBuf::from(format!("reverie-peer-{}", id.simple()))
}

pub struct Endpoint {
    listener: LocalListener,
    #[cfg(unix)]
    directory: PathBuf,
}

impl Endpoint {
    /// Only the installation holding the workspace owner lock calls this.
    /// A crash may leave its private Unix socket behind.
    pub(super) fn bind_owner(id: Uuid) -> io::Result<Self> {
        #[cfg(unix)]
        {
            let path = directory(id);
            if let Ok(meta) = fs::symlink_metadata(&path) {
                // SAFETY: geteuid has no preconditions.
                if !meta.is_dir()
                    || meta.uid() != unsafe { libc::geteuid() }
                    || meta.mode() & 0o777 != 0o700
                {
                    return Err(io::ErrorKind::PermissionDenied.into());
                }
                let socket = path.join("socket");
                if let Ok(info) = fs::symlink_metadata(&socket) {
                    if !info.file_type().is_socket() || connect(id).is_ok() {
                        return Err(io::ErrorKind::AddrInUse.into());
                    }
                    fs::remove_file(socket)?;
                }
                fs::remove_dir(path)?;
            }
        }
        Self::bind(id)
    }

    pub fn bind(id: Uuid) -> io::Result<Self> {
        #[cfg(unix)]
        let directory = directory(id);
        #[cfg(unix)]
        let listener = {
            fs::DirBuilder::new().mode(0o700).create(&directory)?;
            LocalListener::bind(directory.join("socket")).inspect_err(|_| {
                let _ = fs::remove_dir(&directory);
            })?
        };
        #[cfg(windows)]
        let listener = LocalListener::bind(pipe_key(id))?;
        let endpoint = Self {
            listener,
            #[cfg(unix)]
            directory,
        };
        endpoint.listener.set_nonblocking(true)?;
        Ok(endpoint)
    }

    pub fn accept(&self) -> io::Result<LocalStream> {
        let (stream, _) = self.listener.accept()?;
        stream.set_nonblocking(false)?;
        Ok(stream)
    }
}

#[cfg(unix)]
impl Drop for Endpoint {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.directory.join("socket"));
        let _ = fs::remove_dir(&self.directory);
    }
}

pub fn connect(id: Uuid) -> io::Result<LocalStream> {
    #[cfg(windows)]
    return LocalStream::connect(pipe_key(id));
    #[cfg(unix)]
    {
        let directory = directory(id);
        let metadata = fs::symlink_metadata(&directory)?;
        // SAFETY: geteuid has no preconditions.
        let uid = unsafe { libc::geteuid() };
        if !metadata.is_dir() || metadata.uid() != uid || metadata.mode() & 0o777 != 0o700 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let path = directory.join("socket");
        let socket = fs::symlink_metadata(&path)?;
        if !socket.file_type().is_socket() || socket.uid() != uid {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        LocalStream::connect(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn locator_is_exclusive_and_accept_is_nonblocking() -> io::Result<()> {
        let id = Uuid::new_v4();
        let endpoint = Endpoint::bind(id)?;
        assert!(Endpoint::bind(id).is_err());
        assert!(
            endpoint
                .accept()
                .is_err_and(|e| e.kind() == io::ErrorKind::WouldBlock)
        );
        assert!(connect(Uuid::new_v4()).is_err());
        let mut client = connect(id)?;
        let mut server = endpoint.accept()?;
        client.write_all(b"peer")?;
        let mut bytes = [0; 4];
        server.read_exact(&mut bytes)?;
        assert_eq!(bytes, *b"peer");
        drop((server, client, endpoint));
        assert!(connect(id).is_err());
        #[cfg(unix)]
        assert!(!directory(id).exists());
        Ok(())
    }
}
