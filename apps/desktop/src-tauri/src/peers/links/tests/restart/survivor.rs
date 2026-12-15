//! A private socket pair stands in for the two local users. Neither the
//! invitation nor the numbers go through arguments, logs or files.
use super::*;
use std::{
    io::{self, Read, Write},
    os::{
        fd::{AsFd, OwnedFd},
        unix::net::UnixStream,
    },
};

async fn approve(links: &DesktopLinks, host: bool, mut user: UnixStream) {
    user.set_read_timeout(Some(Duration::from_secs(8))).unwrap();
    user.set_write_timeout(Some(Duration::from_secs(8)))
        .unwrap();
    let operation = if host {
        let Reply::Invitation {
            operation, text, ..
        } = links.perform(Action::Host).await.unwrap()
        else {
            panic!("missing invitation")
        };
        user.write_all(&u16::try_from(text.len()).unwrap().to_be_bytes())
            .unwrap();
        user.write_all(text.as_bytes()).unwrap();
        operation
    } else {
        let mut length = [0; 2];
        user.read_exact(&mut length).unwrap();
        let mut bytes = vec![0; usize::from(u16::from_be_bytes(length))];
        user.read_exact(&mut bytes).unwrap();
        let Reply::Started { operation } = links
            .perform(Action::Join {
                invitation: String::from_utf8(bytes).ok().unwrap(),
            })
            .await
            .unwrap()
        else {
            panic!("join did not start")
        };
        operation
    };
    wait(links, Phase::Reviewing).await;
    let (decision, number) = displayed(links, operation).await;
    user.write_all(number.as_bytes()).unwrap();
    let mut other = [0; 6];
    user.read_exact(&mut other).unwrap();
    assert!(other == number.as_bytes());
    links.perform(Action::Approve { decision }).await.unwrap();
}

async fn participant(case: usize, host: bool) {
    let step = case / 2;
    let pipe = UnixStream::from(io::stdin().as_fd().try_clone_to_owned().unwrap());
    let name = if host { "host" } else { "joiner" };
    let (links, _incoming) = start(name, host, step, !case.is_multiple_of(2)).await;
    approve(&links, host, pipe).await;
    let mut status = links.node().status();
    let snapshot = loop {
        let now = status.snapshot();
        if matches!(
            now.attempt.phase,
            Phase::Done | Phase::Failed | Phase::Expired
        ) {
            break now;
        }
        status.changed().await.unwrap();
    };
    // The selected writer must have exited. The other side keeps only
    // grants it had already activated at the time of that write.
    assert_ne!(host, step.is_multiple_of(2));
    let active = step >= 4;
    assert_eq!(
        snapshot.attempt.phase,
        if active { Phase::Done } else { Phase::Failed }
    );
    assert_eq!(snapshot.connected, 0);
    assert_eq!(snapshot.attempt.saved.is_some(), active);
    assert_eq!(snapshot.attempt.peer_confirmed, step == 5);
    assert_eq!(snapshot.trust.active, usize::from(active));
    assert_eq!(snapshot.trust.grants.len(), usize::from(active));
    links.node().shutdown().await.unwrap();
}

const TEST: &str = concat!(
    "peers::links::tests::restart::survivor::",
    "i3_i4_i7_other_desktop_survives_each_writer_exit"
);

fn run(case: usize) {
    let root = tempdir().unwrap();
    let (left, right) = UnixStream::pair().unwrap();
    let launch = |host: bool, pipe: UnixStream| {
        Worker::spawn(
            root.path(),
            TEST,
            2 * case + usize::from(host),
            process::Stdio::from(OwnedFd::from(pipe)),
        )
    };
    let host = launch(true, left);
    let joiner = launch(false, right);
    let step = case / 2;
    let (stopped, survivor) = if step.is_multiple_of(2) {
        (host, joiner)
    } else {
        (joiner, host)
    };
    stopped.expect(case, EXIT);
    survivor.expect(case, 0);

    Worker::verify(root.path(), TEST, case);
}

fn verify_survivor(case: usize) {
    let step = case / 2;
    let host = Path::new("host");
    let joiner = Path::new("joiner");
    let (crashed, live) = if step.is_multiple_of(2) {
        (host, joiner)
    } else {
        (joiner, host)
    };
    let saved = store::FileStore::open(live, public_id(live))
        .unwrap()
        .load()
        .unwrap();
    assert_eq!(saved.revision, [0, 2, 2, 3, 2, 3][step]);
    assert_eq!(saved.retired.len(), usize::from((1..=3).contains(&step)));
    assert_eq!(saved.entries.len(), usize::from(step >= 4));
    let revision = (step / 2 + case % 2) as u64;
    let state = match revision {
        0 => None,
        1 => Some(State::Pending),
        2 if step.is_multiple_of(2) => Some(State::Committed),
        _ => Some(State::Active),
    };
    let runtime = crate::crash_log::device_link::runtime().unwrap();
    let before = runtime.block_on(inspect(
        crashed,
        public_id(live),
        revision,
        state,
        revision == 3,
    ));
    if let Some(row) = saved.entries.first() {
        assert_eq!(row.state, State::Active);
        assert_eq!(row.peer_confirmed, step == 5);
        assert!(row.peer == public_id(crashed));
        let other = &before.entries[0];
        assert!(
            row.pairing == other.pairing
                && row.attempt == other.attempt
                && row.digest == other.digest
        );
    } else if let Some(row) = before.entries.first()
        && step != 0
    {
        assert!(saved.retired.contains(&row.pairing));
    }
}

#[test]
fn i3_i4_i7_other_desktop_survives_each_writer_exit() {
    if let Ok(value) = std::env::var(CHILD) {
        if let Some(case) = value.strip_prefix("verify-") {
            return verify_survivor(case.parse().unwrap());
        }
        let index: usize = value.parse().unwrap();
        assert!(index < 24);
        let runtime = crate::crash_log::device_link::runtime().unwrap();
        runtime.block_on(async {
            timeout(
                Duration::from_secs(26),
                participant(index / 2, index % 2 == 1),
            )
            .await
            .unwrap()
        });
        return;
    }
    // Bound the number of concurrent endpoints while allowing the transport
    // time to notice an abrupt exit without a graceful close.
    for batch in (0..12).step_by(3) {
        std::thread::scope(|scope| {
            for case in batch..batch + 3 {
                scope.spawn(move || run(case));
            }
        });
    }
}
