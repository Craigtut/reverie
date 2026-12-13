use super::*;
use crate::agents::CommandSpec;
use std::process::Command;
use std::time::{Duration, Instant};

const ARGS: [&str; 4] = [
    "--exact",
    "pty::windows::tests::fixture",
    "--ignored",
    "--nocapture",
];
const ROLE: &str = "REVERIE_TEST_CONPTY_ROLE";

#[test]
#[ignore = "launched by the Windows job tests"]
fn fixture() {
    match std::env::var(ROLE).as_deref() {
        Ok("leader") => {
            let mut descendant = Command::new(std::env::current_exe().unwrap())
                .args(ARGS)
                .env(ROLE, "descendant")
                .spawn()
                .unwrap();
            let _ = descendant.wait();
        }
        Ok("descendant") => {
            std::fs::write("started", b"1").unwrap();
            std::thread::sleep(Duration::from_secs(15));
        }
        Ok("echo") => {
            std::fs::write("started", b"1").unwrap();
            let mut line = String::new();
            io::stdin().read_line(&mut line).unwrap();
            println!("accepted [{}]", line.trim_end());
        }
        _ => {}
    }
}

fn spec(dir: &std::path::Path, role: &str) -> TerminalSpawnSpec {
    let mut command = CommandSpec::new(std::env::current_exe().unwrap(), dir).with_args(ARGS);
    command.env.insert(ROLE.into(), role.into());
    TerminalSpawnSpec::new(command)
}

fn eventually(mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !condition() {
        assert!(
            Instant::now() < deadline,
            "timed out awaiting ConPTY fixture"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn failed_record_never_releases_the_primary_thread() {
    let root = tempfile::tempdir().unwrap();
    let id = TerminalId::new_v4();
    let result = spawn(id, &spec(root.path(), "descendant"), |pid, birth| {
        assert_eq!(process_birth(pid).as_ref(), Some(&birth));
        assert!(!job_empty(id));
        anyhow::bail!("simulated failed commit")
    });
    assert!(matches!(result, Err(ref err) if err.to_string().contains("simulated")));
    eventually(|| job_empty(id));
    assert!(!root.path().join("started").exists());
}

#[test]
fn job_contains_descendants_across_explicit_stop_and_owner_loss() {
    for explicit in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let id = TerminalId::new_v4();
        let mut process = PtyProcess::spawn(id, &spec(root.path(), "leader")).unwrap();
        eventually(|| root.path().join("started").is_file());
        assert!(!job_empty(id));
        if explicit {
            process.terminate().unwrap();
            assert!(!process.wait().unwrap().success());
        }
        drop(process);
        eventually(|| job_empty(id));
    }
}

#[test]
fn conpty_resizes_reads_input_and_drains_until_exit() {
    let root = tempfile::Builder::new().prefix("PTY ø ").tempdir().unwrap();
    let id = TerminalId::new_v4();
    let (mut reader, control) = PtyProcess::spawn(id, &spec(root.path(), "echo"))
        .unwrap()
        .split();
    let (send, recv) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = [0; 1024];
        let mut output = Vec::new();
        loop {
            let n = reader.read_chunk(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            output.extend_from_slice(&buf[..n]);
        }
        send.send((output, reader.wait().unwrap())).unwrap();
    });
    eventually(|| root.path().join("started").is_file());
    control.resize(100, 24).unwrap();
    control.write_input(b"blue bicycle\r").unwrap();
    let result = recv.recv_timeout(Duration::from_secs(5));
    if result.is_err() {
        let _ = control.terminate_now();
    }
    let (output, status) = result.unwrap();
    assert!(status.success());
    assert!(String::from_utf8_lossy(&output).contains("accepted [blue bicycle]"));
    assert!(job_empty(id));
}
