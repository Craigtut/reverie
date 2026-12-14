use device_link::{Binding, Enrollment, Link, PeerId, Rejected, Role, Validator};
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DeviceKind {
    Desktop,
    Phone,
}

impl DeviceKind {
    pub fn role(self) -> Role {
        match self {
            Self::Desktop => Role::Both,
            Self::Phone => Role::Viewer,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Machine {
    pub id: Uuid,
    pub kind: DeviceKind,
}

impl Machine {
    pub const MAX_NAME_BYTES: usize = 64;

    fn check_name(name: &str) -> Result<(), Rejected> {
        if name.is_empty()
            || name.len() > Self::MAX_NAME_BYTES
            || name.chars().any(char::is_control)
        {
            return Err(Rejected::Policy);
        }
        Ok(())
    }

    fn decode(bytes: &[u8]) -> Result<Self, Rejected> {
        let [tag, id @ ..] = bytes else {
            return Err(Rejected::Policy);
        };
        let id = Uuid::from_slice(id).map_err(|_| Rejected::Policy)?;
        if id.is_nil() {
            return Err(Rejected::Policy);
        }
        let kind = match tag {
            1 => DeviceKind::Desktop,
            2 => DeviceKind::Phone,
            _ => return Err(Rejected::Policy),
        };
        Ok(Self { id, kind })
    }

    fn data(self) -> Vec<u8> {
        let mut bytes = vec![match self.kind {
            DeviceKind::Desktop => 1,
            DeviceKind::Phone => 2,
        }];
        bytes.extend_from_slice(self.id.as_bytes());
        bytes
    }

    pub fn enrollment(self, name: String) -> Enrollment {
        Enrollment {
            role: self.kind.role(),
            name,
            data: self.data(),
        }
    }

    pub fn preface_bytes(self) -> Vec<u8> {
        let mut bytes = self.data();
        bytes.extend_from_slice(env!("CARGO_PKG_VERSION").as_bytes());
        bytes
    }

    pub fn remote(link: &Link) -> Result<Self, Rejected> {
        let context = link.context();
        let (remote, _) = Self::approved(context.binding())?;
        if link.remote_role() != remote.kind.role() {
            return Err(Rejected::Policy);
        }
        Ok(remote)
    }

    /// The reviewed name lives only in local trust storage. A new connection
    /// proves the same machine and version without supplying a replacement name.
    pub fn approved(binding: &Binding) -> Result<(Self, &str), Rejected> {
        let (identity, name) = binding.data.split_at_checked(17).ok_or(Rejected::Policy)?;
        let machine = Self::decode(identity)?;
        if binding.unique != machine.id.as_bytes() {
            return Err(Rejected::Policy);
        }
        let name = std::str::from_utf8(name).map_err(|_| Rejected::Policy)?;
        Self::check_name(name)?;
        Ok((machine, name))
    }
}

impl Validator for Machine {
    fn enroll(&self, _: PeerId, profile: &Enrollment) -> Result<Binding, Rejected> {
        let remote = Self::decode(&profile.data)?;
        if self.id.is_nil()
            || remote.id == self.id
            || remote.kind.role() != profile.role
            || (self.kind == DeviceKind::Phone && remote.kind == DeviceKind::Phone)
        {
            return Err(Rejected::Policy);
        }
        Self::check_name(&profile.name)?;
        let mut data = remote.data();
        data.extend_from_slice(profile.name.as_bytes());
        Ok(Binding {
            unique: remote.id.as_bytes().to_vec(),
            data,
        })
    }

    fn preface(&self, _: PeerId, binding: &Binding, received: &[u8]) -> Result<(), Rejected> {
        let (remote, _) = Self::approved(binding)?;
        if self.id.is_nil()
            || self.id == remote.id
            || (self.kind == DeviceKind::Phone && remote.kind == DeviceKind::Phone)
        {
            return Err(Rejected::Policy);
        }
        let version = received
            .strip_prefix(remote.data().as_slice())
            .ok_or(Rejected::Policy)?;
        if version != env!("CARGO_PKG_VERSION").as_bytes() {
            let value = std::str::from_utf8(version).map_err(|_| Rejected::Policy)?;
            semver::Version::parse(value).map_err(|_| Rejected::Policy)?;
            return Err(Rejected::VersionMismatch);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reviewed_name_is_local_and_does_not_change_machine_uniqueness() {
        let peer = device_link::Identity::disposable().unwrap().peer();
        let owner = Machine {
            id: Uuid::new_v4(),
            kind: DeviceKind::Desktop,
        };
        let remote = Machine {
            id: Uuid::new_v4(),
            kind: DeviceKind::Desktop,
        };
        let name = "é".repeat(32);
        let profile = remote.enrollment(name.clone());
        let saved = owner.enroll(peer, &profile).unwrap();
        let other = owner
            .enroll(peer, &remote.enrollment("Other".into()))
            .unwrap();
        assert_eq!(profile.data.len(), 17);
        assert_eq!(saved.unique, remote.id.as_bytes());
        assert_eq!(saved.unique, other.unique);
        let preface = remote.preface_bytes();
        for (binding, expected) in [(&saved, name.as_str()), (&other, "Other")] {
            assert_eq!(binding.data[..17], profile.data);
            owner.preface(peer, binding, &preface).unwrap();
            let (approved, label) = Machine::approved(binding).unwrap();
            assert!(approved == remote);
            assert_eq!(label, expected);
        }
        for invalid in [String::new(), "x\ny".into(), format!("{name}x")] {
            assert!(
                owner
                    .enroll(peer, &remote.enrollment(invalid.clone()))
                    .is_err()
            );
            let mut binding = saved.clone();
            binding.data.truncate(17);
            binding.data.extend_from_slice(invalid.as_bytes());
            assert!(Machine::approved(&binding).is_err());
        }
        let mut damaged = saved.clone();
        damaged.unique[0] ^= 1;
        assert!(Machine::approved(&damaged).is_err());
        damaged = saved;
        damaged.data[17] = 0xff;
        assert!(Machine::approved(&damaged).is_err());
        damaged.data.truncate(16);
        assert!(Machine::approved(&damaged).is_err());
    }

    #[test]
    fn i1_i4_i10_exact_version_identity_and_enrolled_kind() {
        let peer = device_link::Identity::disposable().unwrap().peer();
        let owner = Machine {
            id: Uuid::new_v4(),
            kind: DeviceKind::Desktop,
        };
        let phone = Machine {
            id: Uuid::new_v4(),
            kind: DeviceKind::Phone,
        };
        let mut enroll = phone.enrollment("Phone".into());
        let saved = owner.enroll(peer, &enroll).unwrap();
        let mut bytes = phone.preface_bytes();
        owner.preface(peer, &saved, &bytes).unwrap();
        for end in 0..bytes.len() {
            assert!(owner.preface(peer, &saved, &bytes[..end]).is_err());
        }
        for at in 0..bytes.len() {
            bytes[at] ^= 1;
            assert!(owner.preface(peer, &saved, &bytes).is_err());
            bytes[at] ^= 1;
        }
        bytes.push(1);
        assert_eq!(owner.preface(peer, &saved, &bytes), Err(Rejected::Policy));
        let mut different = phone.data();
        different.extend_from_slice(b"97.3.1-dev");
        assert_eq!(
            owner.preface(peer, &saved, &different),
            Err(Rejected::VersionMismatch)
        );
        different[1] ^= 1;
        assert_eq!(
            owner.preface(peer, &saved, &different),
            Err(Rejected::Policy)
        );
        assert!(phone.enroll(peer, &enroll).is_err());
        enroll.role = Role::Both;
        assert!(owner.enroll(peer, &enroll).is_err());
        enroll.data[0] = 3;
        assert!(owner.enroll(peer, &enroll).is_err());
    }
}

#[test]
fn i10_viewer_can_receive_links_without_becoming_an_owner() {
    assert_eq!(DeviceKind::Phone.role(), Role::Viewer);
}
