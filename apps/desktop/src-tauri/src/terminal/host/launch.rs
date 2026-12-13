//! portable-pty closes extra file descriptors. Run the bundled executable
//! inside the PTY first, then send the real command over a private socket
//! only after recording the group leader. exec keeps the same pid and PTY.
use super::protocol::{receive, send};
use anyhow::{Context, Result, ensure};
use reverie_core::{TerminalSpawnSpec, pty::PtyProcess, terminal::TerminalId};
use std::io::{self, Read, Write};
use std::os::unix::{
    net::{UnixListener, UnixStream},
    process::CommandExt,
};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

pub(crate) const GATE_ARG: &str = "--reverie-pty-exec";
const TIMEOUT: Duration = Duration::from_secs(4);

pub(super) fn verify_peer(stream: &UnixStream, expected: u32) -> Result<()> {
    use std::os::fd::AsRawFd;
    let mut pid: libc::pid_t = 0;
    let mut len = std::mem::size_of_val(&pid) as libc::socklen_t;
    // SAFETY: pid and len are writable for their reported sizes.
    let result = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_LOCAL,
            libc::LOCAL_PEERPID,
            (&mut pid as *mut libc::pid_t).cast(),
            &mut len,
        )
    };
    ensure!(
        result == 0 && pid > 1 && pid as u32 == expected,
        "unexpected local peer"
    );
    Ok(())
}

pub(crate) fn exec_after_release() -> Result<()> {
    let path = std::env::args_os()
        .nth(2)
        .context("missing launch socket")?;
    let mut socket = UnixStream::connect(path)?;
    // SAFETY: getppid has no preconditions. A lost parent cannot release us.
    verify_peer(&socket, unsafe { libc::getppid() } as u32)?;
    socket.set_read_timeout(Some(TIMEOUT))?;
    let (program, args): (PathBuf, Vec<String>) = receive(&mut socket)?;
    // Rust's UnixStream is close-on-exec. Only a failed exec returns here.
    let err = Command::new(program).args(args).exec();
    let _ = socket.write_all(&err.raw_os_error().unwrap_or(libc::EIO).to_ne_bytes());
    Err(err.into())
}

pub(super) fn spawn(
    id: TerminalId,
    spec: &TerminalSpawnSpec,
    directory: &Path,
    record: impl FnOnce(u32, String) -> Result<()>,
) -> Result<PtyProcess> {
    let path = directory.join("launch");
    let listener = UnixListener::bind(&path)?;
    listener.set_nonblocking(true)?;
    let mut gate = spec.clone();
    gate.command.program = std::env::current_exe()?;
    gate.command.args = vec![
        GATE_ARG.into(),
        path.to_str().context("invalid launch path")?.into(),
    ];
    let mut child = PtyProcess::spawn(id, &gate)?;
    let result = (|| {
        let pid = child.pid().context("no PTY process id")?;
        let deadline = Instant::now() + TIMEOUT;
        let mut socket = loop {
            match listener.accept() {
                Ok((socket, _)) => break socket,
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                    ensure!(
                        Instant::now() < deadline && child.try_wait()?.is_none(),
                        "PTY launch helper unavailable"
                    );
                    std::thread::sleep(Duration::from_millis(3));
                }
                Err(err) => return Err(err.into()),
            }
        };
        socket.set_nonblocking(false)?;
        socket.set_read_timeout(Some(TIMEOUT))?;
        socket.set_write_timeout(Some(TIMEOUT))?;
        verify_peer(&socket, pid)?;
        let birth =
            super::registry::group_identity(pid).context("cannot verify PTY process group")?;
        record(pid, birth)?;
        send(&mut socket, &(&spec.command.program, &spec.command.args))?;
        let mut error = [0; 4];
        let n = socket.read(&mut error)?;
        if n != 0 {
            socket.read_exact(&mut error[n..])?;
            return Err(io::Error::from_raw_os_error(i32::from_ne_bytes(error)).into());
        }
        Ok(())
    })();
    drop(listener);
    let _ = std::fs::remove_file(path);
    if let Err(err) = result {
        if !matches!(child.try_wait(), Ok(Some(_))) {
            let _ = child.terminate();
        }
        return Err(err);
    }
    Ok(child)
}
