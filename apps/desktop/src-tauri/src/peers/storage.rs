//! Only the runtime owner reads or replaces the roster, outside workspace backups.
use super::vault;
use crate::session_files;
use anyhow::{Result, ensure};
use reverie_core::peer::{Roster, Saved};
use std::{
    io,
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub(super) struct DeviceFile {
    root: PathBuf,
}

pub(super) enum Installation {
    Idle,
    MissingKey(MissingKey),
    Ready {
        id: Uuid,
        private_key: [u8; 32],
        saved: Vec<Saved>,
    },
}

pub(super) struct MissingKey {
    pub token: Uuid,
    id: Uuid,
    roster: Vec<u8>,
}

impl Roster for DeviceFile {
    fn save(&self, devices: &[Saved]) -> io::Result<()> {
        session_files::replace(&self.root.join("devices.v2"), &serde_json::to_vec(devices)?)
    }
}

impl DeviceFile {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_owned(),
        }
    }

    pub fn inspect(&self, initiated: bool, store: impl vault::Store) -> Result<Installation> {
        let saved: Vec<Saved> = match session_files::read(&self.root.join("devices.v2")) {
            Ok(reader) => {
                ensure!(
                    reader.metadata()?.len() < 1024 * 1024,
                    "Invalid device list"
                );
                serde_json::from_reader(reader)?
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => vec![],
            Err(e) => return Err(e.into()),
        };
        if !initiated && saved.is_empty() {
            return Ok(Installation::Idle);
        }
        let id = machine_id(&self.root, saved.is_empty())?;
        let private_key = match store.load(&self.root, id)? {
            Some(key) => key,
            None if saved.is_empty() => {
                let key = reverie_peer::wire::generate_key()?;
                store.save(&self.root, id, &key)?;
                key
            }
            None => {
                return Ok(Installation::MissingKey(MissingKey {
                    id,
                    roster: serde_json::to_vec(&saved)?,
                    token: Uuid::new_v4(),
                }));
            }
        };
        Ok(Installation::Ready {
            id,
            private_key,
            saved,
        })
    }

    pub fn reset(&self, missing: &MissingKey, token: Uuid, store: impl vault::Store) -> Result<()> {
        ensure!(missing.token == token, "Expired confirmation");
        let Installation::MissingKey(current) = self.inspect(false, store)? else {
            anyhow::bail!("Device key or roster changed");
        };
        ensure!(
            current.id == missing.id && current.roster == missing.roster,
            "Saved devices changed"
        );
        self.save(&[])?;
        Ok(())
    }
}

fn machine_id(root: &Path, create: bool) -> io::Result<Uuid> {
    let path = root.join("machine.id");
    match session_files::read(&path) {
        Ok(mut file) => {
            use std::io::Read;
            let mut bytes = [0; 16];
            if file.metadata()?.len() != 16 {
                return Err(io::ErrorKind::InvalidData.into());
            }
            file.read_exact(&mut bytes)?;
            let id = Uuid::from_bytes(bytes);
            if id.is_nil() {
                return Err(io::ErrorKind::InvalidData.into());
            }
            Ok(id)
        }
        Err(e) if create && e.kind() == io::ErrorKind::NotFound => {
            let id = Uuid::new_v4();
            session_files::replace(&path, id.as_bytes())?;
            Ok(id)
        }
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    impl<F: Fn(Uuid) -> Result<Option<[u8; 32]>>> vault::Store for F {
        fn load(&self, _: &Path, id: Uuid) -> Result<Option<[u8; 32]>> {
            self(id)
        }

        fn insert(&self, _: &Path, _: Uuid, _: &[u8; 32]) -> Result<()> {
            panic!("unexpected key creation")
        }
    }

    fn roster() -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!([{
            "id": Uuid::new_v4(), "name": "Laptop", "grant": Uuid::new_v4(),
            "key": vec![7; 32], "route": null
        }]))
        .unwrap()
    }

    #[test]
    fn confirmed_loss_clears_only_pairings_and_defers_key_creation() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let file = DeviceFile::new(root);
        let id = machine_id(root, true)?;
        let saved = roster();
        fs::write(root.join("devices.v2"), &saved)?;
        fs::write(root.join("session"), b"running")?;
        let Installation::MissingKey(missing) = file.inspect(true, |_| Ok(None))? else {
            panic!("missing key must block pairing");
        };
        assert_eq!(fs::read(root.join("devices.v2"))?, saved);
        file.reset(&missing, missing.token, |actual| {
            assert_eq!(id, actual);
            Ok(None)
        })?;
        assert_eq!(fs::read(root.join("devices.v2"))?, b"[]");
        assert_eq!(fs::read(root.join("session"))?, b"running");
        assert_eq!(machine_id(root, false)?, id);
        assert!(matches!(
            file.inspect(false, |_| panic!())?,
            Installation::Idle
        ));
        Ok(())
    }

    #[test]
    fn transient_errors_restored_keys_and_stale_confirmations_never_reset() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let file = DeviceFile::new(root);
        let path = root.join("devices.v2");
        let saved = roster();
        fs::write(&path, &saved)?;
        assert!(file.inspect(false, |_| panic!()).is_err());
        assert!(!root.join("machine.id").exists());
        let id = machine_id(root, true)?;
        assert!(file.inspect(false, |_| anyhow::bail!("locked")).is_err());
        let Installation::MissingKey(missing) = file.inspect(false, |_| Ok(None))? else {
            panic!("expected missing key");
        };
        let token = missing.token;
        assert!(file.reset(&missing, Uuid::new_v4(), |_| panic!()).is_err());
        assert!(
            file.reset(&missing, token, |_| anyhow::bail!("locked"))
                .is_err()
        );
        assert!(file.reset(&missing, token, |_| Ok(Some([9; 32]))).is_err());
        fs::write(root.join("machine.id"), Uuid::new_v4().as_bytes())?;
        assert!(file.reset(&missing, token, |_| Ok(None)).is_err());
        assert_eq!(fs::read(&path)?, saved);
        fs::write(root.join("machine.id"), id.as_bytes())?;
        let changed = roster();
        fs::write(&path, &changed)?;
        assert!(file.reset(&missing, token, |_| Ok(None)).is_err());
        assert_eq!(fs::read(&path)?, changed);
        Ok(())
    }
}
