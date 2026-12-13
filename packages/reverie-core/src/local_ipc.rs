//! Local byte streams for run control and agent connections. Paths identify
//! an endpoint on this machine. No network transport is exposed.
#[cfg(unix)]
pub use std::os::unix::net::{UnixListener as LocalListener, UnixStream as LocalStream};

#[cfg(windows)]
mod pipe;
#[cfg(windows)]
mod security;
#[cfg(windows)]
pub use pipe::{LocalListener, LocalStream};
#[cfg(windows)]
pub use security::private_directory;

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{self, ErrorKind, Read, Write};
    use std::net::Shutdown;
    use std::time::Duration;

    #[test]
    fn accepts_repeated_connections_and_cancels_timed_out_reads() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("control");
        let listener = LocalListener::bind(&path)?;
        assert!(LocalListener::bind(&path).is_err());
        listener.set_nonblocking(true)?;
        assert!(
            listener
                .accept()
                .is_err_and(|e| e.kind() == ErrorKind::WouldBlock)
        );
        listener.set_nonblocking(false)?;
        for _ in 0..2 {
            let client = LocalStream::connect(&path)?;
            let (server, _) = listener.accept()?;
            #[cfg(windows)]
            {
                assert_eq!(client.peer_pid()?, std::process::id());
                assert_eq!(server.peer_pid()?, std::process::id());
            }
            let mut byte = [0];
            server.set_read_timeout(Some(Duration::from_millis(30)))?;
            let error = (&server).read(&mut byte).unwrap_err();
            assert!(matches!(
                error.kind(),
                ErrorKind::WouldBlock | ErrorKind::TimedOut
            ));
            server.set_read_timeout(Some(Duration::from_secs(2)))?;
            (&client).write_all(b"x")?;
            (&server).read_exact(&mut byte)?;
            assert_eq!(byte, *b"x");
            server.try_clone()?.shutdown(Shutdown::Both)?;
            client.set_read_timeout(Some(Duration::from_secs(2)))?;
            assert_eq!((&client).read(&mut byte)?, 0);
        }
        Ok(())
    }
}
