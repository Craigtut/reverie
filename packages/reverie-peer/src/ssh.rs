//! Fixed relay commands over existing trusted, noninteractive OpenSSH.
use crate::{
    Installation,
    wire::{self, Pipe},
};
use std::{
    io::{self, Read, Write},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, SyncSender},
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;

pub fn validate(destination: &str) -> bool {
    fn component(s: &str) -> bool {
        !s.is_empty()
            && !s.starts_with('-')
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    }
    destination.len() <= 255
        && match destination.split_once('@') {
            Some((user, host)) => component(user) && component(host),
            None => component(destination),
        }
}

fn command(target: Installation) -> &'static str {
    match target {
        Installation::Mac => "exec '/Applications/Reverie.app/Contents/MacOS/reverie-peer'",
        Installation::MacDev => "exec '/Applications/Reverie Dev.app/Contents/MacOS/reverie-peer'",
        // A Windows OpenSSH login can start either cmd or PowerShell. Use
        // literal paths inside a fixed invocation understood by both shells.
        Installation::Windows => {
            r#"powershell.exe -NoLogo -NoProfile -NonInteractive -Command "& (Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Reverie\reverie-peer.exe')""#
        }
        Installation::WindowsDev => {
            r#"powershell.exe -NoLogo -NoProfile -NonInteractive -Command "& (Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Reverie Dev\reverie-peer.exe')""#
        }
    }
}

#[cfg(windows)]
fn openssh() -> Command {
    use std::os::windows::process::CommandExt;
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let mut command = Command::new(std::path::PathBuf::from(root).join("System32/OpenSSH/ssh.exe"));
    command.creation_flags(0x0800_0000);
    command
}
#[cfg(not(windows))]
fn openssh() -> Command {
    Command::new("/usr/bin/ssh")
}

// Only reorder the effective host policy. A "^" prefix would start from
// OpenSSH defaults and could re-enable algorithms excluded for this host.
fn preferred_kex(config: &str) -> Option<String> {
    let enabled = config
        .lines()
        .find_map(|line| line.strip_prefix("kexalgorithms "))?;
    let mut algorithms: Vec<_> = enabled.split(',').collect();
    algorithms.sort_by_key(|name| match *name {
        "mlkem768x25519-sha256" => 0,
        "sntrup761x25519-sha512" | "sntrup761x25519-sha512@openssh.com" => 1,
        _ => 2,
    });
    let preferred = algorithms.join(",");
    (preferred != enabled).then_some(preferred)
}

// Match exec and proxy commands can keep a pipe open beyond the lifetime
// of ssh itself. Only apply the preference after a complete, successful -G.
fn effective_kex(mut command: Command) -> Option<String> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + Duration::from_secs(2);
    let output = child.stdout.take()?;
    let (tx, rx) = mpsc::sync_channel(1);
    let result = (|| {
        thread::Builder::new()
            .name("peer-ssh-policy".into())
            .spawn(move || {
                const LIMIT: u64 = 1024 * 1024;
                let mut config = Vec::new();
                if let Ok(size) = output.take(LIMIT + 1).read_to_end(&mut config)
                    && size <= LIMIT as usize
                {
                    let _ = tx.send(preferred_kex(&String::from_utf8_lossy(&config)));
                }
            })
            .ok()?;
        let kex = rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .ok()?;
        while Instant::now() < deadline {
            if let Some(status) = child.try_wait().ok()? {
                return status.success().then_some(kex).flatten();
            }
            thread::sleep(Duration::from_millis(10));
        }
        None
    })();
    if result.is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

// Keep only a typed reason. OpenSSH diagnostics may include hostnames,
// paths, account names and arbitrary remote text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    Login,
    HostKey,
    Network,
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SSH failure ({self:?})")
    }
}

impl std::error::Error for Failure {}

fn classify(message: &str) -> Option<Failure> {
    if message.contains("host key verification failed")
        || message.contains("remote host identification has changed")
        || message.contains("host key is known for") && message.contains("strict checking")
    {
        Some(Failure::HostKey)
    } else if message.contains("permission denied (")
        || message.contains("no supported authentication methods")
        || message.contains("too many authentication failures")
        || message.contains("sign_and_send_pubkey: signing failed")
    {
        Some(Failure::Login)
    } else if [
        "could not resolve hostname",
        "connection timed out",
        "operation timed out",
        "connection refused",
        "no route to host",
        "network is unreachable",
        "connection reset by peer",
        "connection timeout",
    ]
    .iter()
    .any(|text| message.contains(text))
    {
        Some(Failure::Network)
    } else {
        None
    }
}

fn drain_diagnostics(mut source: impl Read, tx: SyncSender<Failure>) {
    // Retain enough overlap for a phrase split across two reads. After
    // classification or the byte budget, drain without parsing more text.
    const OVERLAP: usize = 96;
    let mut buf = [0; 4096];
    let mut keep = 0;
    let mut remaining: usize = 64 * 1024;
    while remaining > 0 {
        let n = match source.read(&mut buf[keep..]) {
            Ok(0) => return,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return,
        };
        remaining = remaining.saturating_sub(n);
        let end = keep + n;
        buf[..end].make_ascii_lowercase();
        if let Some(reason) = classify(&String::from_utf8_lossy(&buf[..end])) {
            let _ = tx.try_send(reason);
            break;
        }
        keep = end.min(OVERLAP);
        buf.copy_within(end - keep..end, 0);
    }
    drop(tx);
    let _ = io::copy(&mut source, &mut io::sink());
}

pub struct Session {
    process: Child,
    io: SyncSender<Io>,
    received: Receiver<io::Result<Vec<u8>>>,
    diagnostic: Receiver<Failure>,
}

enum Io {
    Send(Vec<u8>),
    Read,
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

impl Session {
    pub fn open(destination: &str, target: Installation, endpoint: Uuid) -> io::Result<Self> {
        if !validate(destination) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let relay = || {
            let mut ssh = openssh();
            ssh.args([
                "-T",
                "-a",
                "-x",
                "-S",
                "none",
                "-oBatchMode=yes",
                "-oStrictHostKeyChecking=yes",
                "-oUpdateHostKeys=no",
                "-oClearAllForwardings=yes",
                "-oPermitLocalCommand=no",
                "-oConnectTimeout=8",
                "-oServerAliveInterval=5",
                "-oServerAliveCountMax=2",
                "-oPreferredAuthentications=publickey",
            ]);
            ssh
        };
        let remote = ["--", destination, command(target)];
        let mut ssh = relay();
        // Evaluate Host and Match rules with the same destination and command.
        // Leave negotiation to the client if it cannot report its policy.
        let mut query = relay();
        query.arg("-G").args(remote);
        if let Some(kex) = effective_kex(query) {
            ssh.arg(format!("-oKexAlgorithms={kex}"));
        }
        let mut process = ssh
            .args(remote)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let stderr = process.stderr.take().unwrap();
        let mut input = process.stdin.take().unwrap();
        let mut output = process.stdout.take().unwrap();
        let (io, requests) = mpsc::sync_channel(1);
        let (responses, received) = mpsc::sync_channel(1);
        let (report, diagnostic) = mpsc::sync_channel(1);
        let session = Self {
            process,
            io,
            received,
            diagnostic,
        };
        thread::Builder::new()
            .name("peer-ssh-status".into())
            .spawn(move || drain_diagnostics(stderr, report))?;
        // A stalled pipe cannot hold the device worker forever. Dropping
        // the session closes the child and wakes blocked stdio.
        thread::Builder::new()
            .name("peer-stdio".into())
            .spawn(move || {
                if input.write_all(endpoint.as_bytes()).is_err() {
                    return;
                }
                for request in requests {
                    let result = match request {
                        Io::Send(data) => wire::write_packet(&mut input, &data).map(|_| vec![]),
                        Io::Read => wire::read_packet(&mut output),
                    };
                    let done = result.is_err();
                    if responses.send(result).is_err() || done {
                        return;
                    }
                }
            })?;
        Ok(session)
    }
    fn exchange(&mut self, request: Io) -> io::Result<Vec<u8>> {
        if self.io.try_send(request).is_err() {
            return Err(self.transport_error(io::ErrorKind::BrokenPipe));
        }
        match self.received.recv_timeout(Duration::from_secs(15)) {
            Ok(Ok(bytes)) => Ok(bytes),
            Ok(Err(error)) => Err(self.transport_error(error.kind())),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                Err(self.transport_error(io::ErrorKind::TimedOut))
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                Err(self.transport_error(io::ErrorKind::BrokenPipe))
            }
        }
    }

    fn transport_error(&mut self, kind: io::ErrorKind) -> io::Error {
        // EOF can race the last diagnostic. Never join a reader whose
        // pipe might still be held by a proxy. Keep transport failures
        // distinct from the peer protocol's identity refusal.
        match self.diagnostic.recv_timeout(Duration::from_millis(150)) {
            Ok(reason) => io::Error::other(reason),
            Err(_) if kind == io::ErrorKind::TimedOut => io::Error::other(Failure::Network),
            // Only a remote command that exited without a response is
            // eligible for another relay path. OpenSSH reserves 255 for
            // transport failures, including rejected logins and host keys.
            Err(_)
                if matches!(
                    kind,
                    io::ErrorKind::UnexpectedEof | io::ErrorKind::BrokenPipe
                ) && self.remote_exited() =>
            {
                io::ErrorKind::UnexpectedEof.into()
            }
            Err(_) => io::Error::other("SSH connection interrupted"),
        }
    }

    fn remote_exited(&mut self) -> bool {
        // The child can close stderr just before its exit status is ready.
        let deadline = Instant::now() + Duration::from_millis(150);
        loop {
            match self.process.try_wait() {
                Ok(Some(status)) => return status.code().is_some_and(|code| code != 255),
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
                _ => return false,
            }
        }
    }
}
impl Pipe for Session {
    fn send(&mut self, data: &[u8]) -> io::Result<()> {
        self.exchange(Io::Send(data.to_vec())).map(|_| ())
    }
    fn receive(&mut self) -> io::Result<Vec<u8>> {
        self.exchange(Io::Read)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn prefer_enabled_hybrids_and_keep_the_hosts_fallback_order() {
        let classical = "curve25519-sha256,ecdh-sha2-nistp256";
        let sntrup = "sntrup761x25519-sha512@openssh.com";
        let mlkem = "mlkem768x25519-sha256";
        for (enabled, expected) in [
            (
                format!("{classical},{sntrup},{mlkem}"),
                format!("{mlkem},{sntrup},{classical}"),
            ),
            (
                format!("{classical},{sntrup}"),
                format!("{sntrup},{classical}"),
            ),
        ] {
            let config = format!("host example\r\nkexalgorithms {enabled}\r\n");
            assert_eq!(super::preferred_kex(&config), Some(expected));
        }
        for enabled in [
            classical.to_owned(),
            format!("{mlkem},{sntrup},{classical}"),
        ] {
            assert_eq!(
                super::preferred_kex(&format!("kexalgorithms {enabled}")),
                None
            );
        }
    }

    #[test]
    fn diagnostics_cross_reads_without_exposing_text_or_blocking_redial() {
        use super::*;
        for (text, expected) in [
            ("Permission denied (publickey).", Failure::Login),
            ("Host key verification failed.", Failure::HostKey),
            ("Could not resolve hostname", Failure::Network),
        ] {
            let mut input = vec![b' '; 4090];
            input.extend_from_slice(text.as_bytes());
            input.extend_from_slice(b" private diagnostic");
            let (tx, rx) = mpsc::sync_channel(1);
            drain_diagnostics(&input[..], tx);
            let error = io::Error::other(rx.recv().unwrap());
            assert_eq!(error.kind(), io::ErrorKind::Other);
            assert_eq!(
                error.get_ref().unwrap().downcast_ref::<Failure>(),
                Some(&expected)
            );
            assert!(!error.to_string().contains("private diagnostic"));
        }
        let (tx, rx) = mpsc::sync_channel(1);
        drain_diagnostics(&b"unrecognized output"[..], tx);
        assert!(rx.recv().is_err());
    }

    #[test]
    fn destination_is_one_alias_or_user_and_host() {
        for text in [
            "",
            "-Fconfig",
            "me@-x",
            "one@two@three",
            "host:22",
            "host\ncmd",
            "host -R port",
        ] {
            assert!(!super::validate(text));
        }
        assert!(super::validate("person@work-pc.example"));
    }
}
