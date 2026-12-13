//! Disposable plaintext identity inside the runtime owner's private directory.
use super::*;
use std::{
    fs::OpenOptions,
    io::{ErrorKind, Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::PathBuf,
};

fn path(root: &Path, id: Uuid) -> PathBuf {
    root.join(format!("{id}.trial-key"))
}

pub(super) fn load(root: &Path, id: Uuid) -> Result<Option<[u8; 32]>> {
    let mut file = match crate::session_files::read(&path(root, id)) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let metadata = file.metadata()?;
    ensure!(
        metadata.mode() & 0o077 == 0 && metadata.nlink() == 1 && metadata.len() == 32,
        "Invalid trial identity"
    );
    let mut key = [0; 32];
    file.read_exact(&mut key)?;
    Ok(Some(key))
}

pub(super) fn insert(root: &Path, id: Uuid, key: &[u8; 32]) -> Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path(root, id))?;
    file.write_all(key)?;
    file.sync_all()?;
    Ok(())
}

#[test]
fn trial_identity_survives_reopen_and_rejects_replacement() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let id = Uuid::new_v4();
    let open = || mac_backend(TRIAL_ID, Some("1".as_ref()), true);
    assert!(matches!(open(), Backend::Trial));
    assert!(open().load(root, id)?.is_none());
    open().save(root, id, &[7; 32])?;
    assert!(open().insert(root, id, &[8; 32]).is_err());
    assert!(open().load(root, id)? == Some([7; 32]));
    assert!(open().load(root, Uuid::new_v4())?.is_none());
    std::fs::write(path(root, id), [7; 31])?;
    assert!(open().load(root, id).is_err());
    Ok(())
}
