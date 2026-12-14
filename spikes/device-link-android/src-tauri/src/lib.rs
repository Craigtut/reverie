//! A single disposable pairing. No workspace, terminal or agent operations.
use device_link::{
    Binding, Channel, Config, Discovery, Enrollment, Error, Identity, Kind, Link, List, Network,
    Outcome, PairedNode, PeerId, Phase, Rejected, ReleaseChannel, Review, Role, StoreError,
    TrustStore, Validator,
};
use std::sync::{Arc, Mutex};

#[cfg(target_os = "android")]
mod phone;
#[cfg(target_os = "android")]
mod vault;

const PROFILE: &[u8] = b"android-probe/1";

#[derive(Default)]
struct Memory(Mutex<List>);

impl TrustStore for Memory {
    fn load(&self) -> Result<List, StoreError> {
        Ok(self.0.lock().unwrap().clone())
    }

    fn commit(&self, revision: u64, next: &List, permit: device_link::CommitPermit<'_>) -> Outcome {
        let mut list = self.0.lock().unwrap();
        if list.revision != revision {
            return Outcome::Failed;
        }
        permit.write(|| {
            *list = next.clone();
            Outcome::Committed
        })
    }
}

fn name(role: Role) -> Result<&'static str, Rejected> {
    match role {
        Role::DialOnly => Ok("Android probe"),
        Role::AcceptOnly => Ok("Desktop probe"),
        _ => Err(Rejected::Policy),
    }
}

struct Profile(Role);
impl Validator for Profile {
    fn enroll(&self, peer: PeerId, input: &Enrollment) -> Result<Binding, Rejected> {
        if input.role != self.0 || input.name != name(self.0)? || input.data != PROFILE {
            return Err(Rejected::Policy);
        }
        Ok(Binding {
            unique: peer.as_bytes().to_vec(),
            data: PROFILE.to_vec(),
        })
    }

    fn preface(&self, _: PeerId, binding: &Binding, input: &[u8]) -> Result<(), Rejected> {
        if input == PROFILE && input == binding.data {
            Ok(())
        } else {
            Err(Rejected::Policy)
        }
    }
}

pub fn config(role: Role, identity: Identity) -> Result<Config, Error> {
    let remote = match role {
        Role::DialOnly => Role::AcceptOnly,
        Role::AcceptOnly => Role::DialOnly,
        _ => return Err(Error::Policy),
    };
    Ok(Config {
        app: "probe.example".into(),
        channel: ReleaseChannel::Development,
        network: Network::Direct,
        discovery: Discovery::Local,
        identity,
        store: Arc::new(Memory::default()),
        enrollment: Enrollment {
            role,
            name: name(role).map_err(|_| Error::Policy)?.into(),
            data: PROFILE.to_vec(),
        },
        preface: PROFILE.to_vec(),
        validators: Arc::new(Profile(remote)),
    })
}

pub async fn review(node: &PairedNode) -> Result<Review, Error> {
    let mut status = node.status();
    loop {
        match status.snapshot().attempt.phase {
            Phase::Reviewing => return node.review().await,
            Phase::Expired | Phase::Failed | Phase::Cancelled => return Err(Error::Cancelled),
            _ => {
                status.changed().await?;
            }
        }
    }
}

pub async fn echo(link: &Link) -> Result<(), Error> {
    let mut channel = link.accept().await?;
    if channel.kind() != Kind::Control {
        return Err(Error::Direction);
    }
    loop {
        let frame = channel.read(8).await?;
        if frame.bytes().len() != 8 {
            return Err(Error::Policy);
        }
        channel
            .write(frame.bytes())
            .await
            .map_err(|_| Error::Offline)?;
    }
}

pub async fn ping(channel: &mut Channel, sequence: u64) -> Result<(), Error> {
    let bytes = sequence.to_be_bytes();
    channel.write(&bytes).await.map_err(|_| Error::Offline)?;
    if channel.read(8).await?.bytes() != bytes {
        return Err(Error::Policy);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use tokio::{runtime::Handle, time::timeout};

    #[test]
    fn only_the_displayed_counterpart_can_enter_review() {
        for (local, remote) in [
            (Role::DialOnly, Role::AcceptOnly),
            (Role::AcceptOnly, Role::DialOnly),
        ] {
            let cfg = config(local, Identity::disposable().unwrap()).unwrap();
            let other = config(remote, Identity::disposable().unwrap()).unwrap();
            let id = other.identity.peer();
            let mut input = other.enrollment;
            assert!(cfg.validators.enroll(id, &input).is_ok());
            input.name = "Other".into();
            assert!(cfg.validators.enroll(id, &input).is_err());
            input.name = name(remote).unwrap().into();
            input.role = local;
            assert!(cfg.validators.enroll(id, &input).is_err());
            input.role = remote;
            input.data.push(1);
            assert!(cfg.validators.enroll(id, &input).is_err());
        }
    }

    #[tokio::test]
    async fn phone_joins_and_exchanges_before_and_after_wake_and_reconnect() {
        timeout(Duration::from_secs(40), async {
            let start = |role| {
                let mut cfg = config(role, Identity::disposable().unwrap()).unwrap();
                cfg.network = Network::Loopback;
                cfg.discovery = Discovery::Off;
                cfg
            };
            let runtime = Handle::current();
            let (host, mut incoming) = PairedNode::start(&runtime, start(Role::AcceptOnly))
                .await
                .unwrap();
            let (phone, mut outgoing) = PairedNode::start(&runtime, start(Role::DialOnly))
                .await
                .unwrap();
            assert!(!phone.status().snapshot().listening);
            assert!(phone.host().await.is_err());
            let invite = host.host().await.unwrap();
            invite.display(|s| phone.join(s)).unwrap().await.unwrap();
            let (a, b) = tokio::try_join!(review(&host), review(&phone)).unwrap();
            assert_eq!(a.number, b.number);
            tokio::try_join!(host.approve(a), phone.approve(b)).unwrap();
            for n in [1, 3] {
                let (a, b) = tokio::join!(incoming.recv(), outgoing.recv());
                let (a, b) = (a.unwrap(), b.unwrap());
                let task = tokio::spawn(async move { echo(&a).await });
                let mut channel = b.open(Kind::Control).await.unwrap();
                ping(&mut channel, n).await.unwrap();
                phone.wake();
                ping(&mut channel, n + 1).await.unwrap();
                b.context().disconnect();
                let _ = task.await.unwrap();
            }
            tokio::try_join!(host.shutdown(), phone.shutdown()).unwrap();
        })
        .await
        .unwrap();
    }
}
