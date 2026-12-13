//! Fixed relay commands over existing trusted, noninteractive OpenSSH.
use crate::{
    Installation,
    wire::{self, Pipe},
};
use std::{
    io::{self, Write},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, SyncSender},
    thread,
    time::Duration,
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

pub struct Session {
    process: Child,
    io: SyncSender<Io>,
    received: Receiver<io::Result<Vec<u8>>>,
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
        if let Ok(config) = relay().arg("-G").args(remote).output()
            && config.status.success()
            && let Some(kex) = preferred_kex(&String::from_utf8_lossy(&config.stdout))
        {
            ssh.arg(format!("-oKexAlgorithms={kex}"));
        }
        let mut process = ssh
            .args(remote)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut input = process.stdin.take().unwrap();
        let mut output = process.stdout.take().unwrap();
        let (io, requests) = mpsc::sync_channel(1);
        let (responses, received) = mpsc::sync_channel(1);
        let session = Self {
            process,
            io,
            received,
        };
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
    fn exchange(&self, request: Io) -> io::Result<Vec<u8>> {
        self.io
            .try_send(request)
            .map_err(|_| io::ErrorKind::BrokenPipe)?;
        self.received
            .recv_timeout(Duration::from_secs(15))
            .map_err(|_| io::ErrorKind::TimedOut)?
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
