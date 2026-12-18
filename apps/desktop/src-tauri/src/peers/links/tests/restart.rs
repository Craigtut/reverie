//! Exit inside the file writer before cleanup. Exercise both a simultaneous
//! exit and, on Unix, a second process that stays up through the disconnect.
#[cfg(unix)]
mod survivor;
use super::*;
use device_link::{CommitPermit, IdentityError, IdentitySource, List, PeerId, State, StoreError};
use std::{
    fs, process,
    sync::atomic::{AtomicUsize, Ordering},
};

const CHILD: &str = "REVERIE_TEST_LINK_SAVE_BOUNDARY";
const EXIT: i32 = 82;

struct StopAtSave {
    file: store::FileStore,
    host: bool,
    step: usize,
    after: bool,
}

impl TrustStore for StopAtSave {
    fn load(&self) -> Result<List, StoreError> {
        self.file.load()
    }

    fn commit(&self, expected: u64, next: &List, permit: CommitPermit<'_>) -> Outcome {
        let stop = self.host == self.step.is_multiple_of(2)
            && expected == (self.step / 2) as u64
            && next.entries.len() == 1;
        if stop && !self.after {
            process::exit(EXIT);
        }
        let outcome = self.file.commit(expected, next, permit);
        if stop {
            assert_eq!(outcome, Outcome::Committed);
            process::exit(EXIT);
        }
        outcome
    }
}

async fn start(name: &str, host: bool, step: usize, after: bool) -> (DesktopLinks, LinkReceiver) {
    fs::create_dir(name).unwrap();
    let dir = Path::new(name);
    let id = Identity::disposable().unwrap();
    // Public fixture ID only. Neither seed is saved or sent to the parent.
    fs::write(dir.join("fixture-id"), id.peer().as_bytes()).unwrap();
    let file = store::FileStore::open(dir, id.peer()).unwrap();
    let machine = machine();
    DesktopLinks::start_with_store(
        PreviewCache::new(dir.to_owned()),
        id,
        machine,
        name.into(),
        machine.preface_bytes(),
        Arc::new(StopAtSave {
            file,
            host,
            step,
            after,
        }),
    )
    .await
    .unwrap()
}

async fn child(case: usize) {
    let step = case / 2;
    let after = !case.is_multiple_of(2);
    let (host, _left) = start("host", true, step, after).await;
    let (joiner, _right) = start("joiner", false, step, after).await;
    authorize(&host, &joiner).await;
    panic!("pairing finished without reaching the selected write");
}

struct Absent(AtomicUsize);
impl IdentitySource for Absent {
    fn load_into(&self, _: &mut [u8; 32]) -> Result<(), IdentityError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Err(IdentityError::Missing)
    }
}

fn public_id(dir: &Path) -> PeerId {
    let bytes = fs::read(dir.join("fixture-id")).unwrap();
    PeerId::from_bytes(bytes.try_into().unwrap()).unwrap()
}

async fn inspect(
    dir: &Path,
    other: PeerId,
    revision: u64,
    expected: Option<State>,
    confirmed: bool,
) -> List {
    let local = public_id(dir);
    let read = || store::FileStore::open(dir, local).unwrap().load().unwrap();
    let before = read();
    assert_eq!(before.revision, revision);
    assert_eq!(before.entries.len(), usize::from(expected.is_some()));
    assert!(before.retired.is_empty());
    if let Some(row) = before.entries.first() {
        assert!(row.local == local && row.peer == other);
        assert_eq!(Some(row.state), expected);
        assert_eq!(row.peer_confirmed, confirmed);
    }

    // Trust recovery precedes binding. No identity is available after exit.
    // Incomplete rows must retire without asking for one. An active grant
    // needs its original identity and must never provision a replacement.
    let source = Arc::new(Absent(AtomicUsize::new(0)));
    let restored = DesktopLinks::start(
        dir,
        Identity::from_source(local, source.clone()),
        machine(),
        "Restart".into(),
    )
    .await;
    if expected == Some(State::Active) {
        assert!(matches!(
            restored,
            Err(Error::Identity(IdentityError::Missing))
        ));
        assert_eq!(source.0.load(Ordering::SeqCst), 1);
        let after = read();
        assert_eq!(after.revision, revision);
        assert!(after.entries == before.entries);
    } else {
        let (reopened, _incoming) = restored.unwrap();
        let snapshot = reopened.node().status().snapshot();
        assert_eq!(snapshot.attempt.phase, Phase::Idle);
        assert!(!snapshot.listening && snapshot.trust.grants.is_empty());
        reopened.node().shutdown().await.unwrap();
        assert_eq!(source.0.load(Ordering::SeqCst), 0);
        let after = read();
        assert_eq!(after.revision, revision + u64::from(expected.is_some()));
        assert!(after.entries.is_empty());
        if let Some(row) = before.entries.first() {
            assert!(after.retired.contains(&row.pairing));
        }
    }
    before
}

struct Worker {
    process: process::Child,
    started: std::time::Instant,
}

impl Worker {
    fn spawn(root: &Path, test: &str, case: impl ToString, stdin: process::Stdio) -> Self {
        let process = process::Command::new(std::env::current_exe().unwrap())
            .current_dir(root)
            .env(CHILD, case.to_string())
            .args(["--exact", test])
            .stdin(stdin)
            .stdout(process::Stdio::null())
            .stderr(process::Stdio::null())
            .spawn()
            .unwrap();
        Self {
            process,
            started: std::time::Instant::now(),
        }
    }

    // Reopening a file can block in the OS just like a write. Run the
    // recovery assertions in a fresh process under the same deadline.
    fn verify(root: &Path, test: &str, case: usize) {
        Self::spawn(root, test, format!("verify-{case}"), process::Stdio::null()).expect(case, 0);
    }

    fn expect(mut self, case: usize, code: i32) {
        loop {
            if let Some(status) = self.process.try_wait().unwrap() {
                assert_eq!(status.code(), Some(code), "save boundary {case}");
                return;
            }
            assert!(
                self.started.elapsed() < Duration::from_secs(30),
                "timed out at save boundary {case}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

// A runtime deadline cannot interrupt a blocked file writer. The parent
// owns its fixture children even if another assertion fails first.
impl Drop for Worker {
    fn drop(&mut self) {
        if !matches!(self.process.try_wait(), Ok(Some(_))) {
            let _ = self.process.kill();
            let _ = self.process.wait();
        }
    }
}

#[test]
fn i3_i4_i7_file_recovery_after_exit_at_each_pairing_write() {
    const TEST: &str = concat!(
        "peers::links::tests::restart::",
        "i3_i4_i7_file_recovery_after_exit_at_each_pairing_write"
    );
    if let Ok(value) = std::env::var(CHILD) {
        let runtime = crate::crash_log::device_link::runtime().unwrap();
        if let Some(case) = value.strip_prefix("verify-") {
            return runtime.block_on(verify_both(case.parse().unwrap()));
        }
        let case: usize = value.parse().unwrap();
        assert!(case < 12);
        runtime.block_on(async {
            timeout(Duration::from_secs(18), child(case)).await.unwrap();
        });
        unreachable!();
    }
    for case in 0..12usize {
        let root = tempdir().unwrap();
        Worker::spawn(root.path(), TEST, case, process::Stdio::null()).expect(case, EXIT);
        Worker::verify(root.path(), TEST, case);
    }
}

async fn verify_both(case: usize) {
    use State::*;
    let states = [
        (None, None),
        (Some(Pending), None),
        (Some(Pending), Some(Pending)),
        (Some(Committed), Some(Pending)),
        (Some(Committed), Some(Active)),
        (Some(Active), Some(Active)),
        (Some(Active), Some(Active)),
    ];
    let saved = case.div_ceil(2);
    let (a, b) = states[saved];
    let host = Path::new(".").join("host");
    let joiner = Path::new(".").join("joiner");

    let left = inspect(
        &host,
        public_id(&joiner),
        saved.div_ceil(2) as u64,
        a,
        saved >= 5,
    )
    .await;
    let right = inspect(&joiner, public_id(&host), (saved / 2) as u64, b, saved == 6).await;
    if let (Some(l), Some(r)) = (left.entries.first(), right.entries.first()) {
        assert!(l.attempt == r.attempt && l.pairing == r.pairing && l.digest == r.digest);
    }
}
