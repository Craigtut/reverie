//! Local device credentials. The installation ID selects a key independently
//! of workspace data. A missing key and an inaccessible vault are distinct.
use anyhow::{Result, ensure};
use uuid::Uuid;

pub(super) trait Store {
    fn load(&self, id: Uuid) -> Result<Option<[u8; 32]>>;
    fn insert(&self, id: Uuid, key: &[u8; 32]) -> Result<()>;
}

pub(super) struct Item(&'static str);

impl Store for Item {
    fn load(&self, id: Uuid) -> Result<Option<[u8; 32]>> {
        platform::load(self.0, id)
    }
    fn insert(&self, id: Uuid, key: &[u8; 32]) -> Result<()> {
        platform::insert(self.0, id, key)
    }
}

pub(super) fn link_items(identifier: &str) -> Result<(Item, Item)> {
    // Never fall through to an installed vault from the disposable trial.
    ensure!(
        std::env::var_os("REVERIE_DISPOSABLE_PEER_IDENTITY").is_none(),
        "Invalid trial"
    );
    match identifier {
        #[cfg(all(debug_assertions, feature = "agent-automation"))]
        "com.muselab.reverie.link-trial.dev"
            if std::env::var_os("REVERIE_AGENT_AUTOMATION").as_deref() == Some("1".as_ref()) =>
        {
            Ok((
                Item("com.muselab.reverie.link-trial.dev.device-link"),
                Item("com.muselab.reverie.link-trial.dev.launch"),
            ))
        }
        "com.muselab.reverie.dev" => Ok((
            Item("com.muselab.reverie.dev.device-link"),
            Item("com.muselab.reverie.dev.launch"),
        )),
        "com.muselab.reverie" => Ok((
            Item("com.muselab.reverie.device-link"),
            Item("com.muselab.reverie.launch"),
        )),
        _ => anyhow::bail!("Unsupported device channel"),
    }
}

#[cfg(any(target_os = "macos", windows, test))]
fn decode(bytes: &[u8]) -> Result<[u8; 32]> {
    bytes
        .try_into()
        .map_err(|_| anyhow::anyhow!("Invalid device key length"))
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use security_framework::os::macos::keychain::SecKeychain;
    use security_framework_sys::base::errSecItemNotFound;

    pub(super) fn load(service: &str, id: Uuid) -> Result<Option<[u8; 32]>> {
        let chain = SecKeychain::default()?;
        match chain.find_generic_password(service, &id.to_string()) {
            Ok((password, _)) => decode(password.as_ref()).map(Some),
            Err(error) if error.code() == errSecItemNotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    pub(super) fn insert(service: &str, id: Uuid, key: &[u8; 32]) -> Result<()> {
        SecKeychain::default()?.add_generic_password(service, &id.to_string(), key)?;
        Ok(())
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use anyhow::Context;
    use std::{
        fs::File,
        io::{Error, ErrorKind, Read, Write},
        path::{Path, PathBuf},
        ptr::{null, null_mut},
    };
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    };
    use zeroize::Zeroize;

    fn directory(service: &str) -> Result<PathBuf> {
        let dir = dirs::data_local_dir()
            .context("Local app data unavailable")?
            .join(service);
        reverie_core::local_ipc::private_directory(&dir)?;
        Ok(dir)
    }

    pub(super) fn load(service: &str, id: Uuid) -> Result<Option<[u8; 32]>> {
        load_from(&directory(service)?, id)
    }

    fn load_from(dir: &Path, id: Uuid) -> Result<Option<[u8; 32]>> {
        let file = match File::open(dir.join(id.to_string())) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        const LIMIT: u64 = 64 * 1024;
        let mut encrypted = Vec::new();
        file.take(LIMIT + 1).read_to_end(&mut encrypted)?;
        ensure!(
            (1..=LIMIT).contains(&(encrypted.len() as u64)),
            "Invalid device key envelope"
        );
        let mut output = CRYPT_INTEGER_BLOB::default();
        // SAFETY: DPAPI reads both input slices synchronously. The installation
        // ID is required entropy so a different installation's blob fails.
        let ok = unsafe {
            CryptUnprotectData(
                &blob(&encrypted),
                null_mut(),
                &blob(id.as_bytes()),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 {
            return Err(Error::last_os_error().into());
        }
        consume(output, decode).map(Some)
    }

    pub(super) fn insert(service: &str, id: Uuid, key: &[u8; 32]) -> Result<()> {
        insert_into(&directory(service)?, id, key)
    }

    fn insert_into(dir: &Path, id: Uuid, key: &[u8; 32]) -> Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        let mut output = CRYPT_INTEGER_BLOB::default();
        // SAFETY: inputs live through the call. Omitting LOCAL_MACHINE
        // restricts decryption to the current user's DPAPI profile.
        let ok = unsafe {
            CryptProtectData(
                &blob(key),
                null(),
                &blob(id.as_bytes()),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 {
            return Err(Error::last_os_error().into());
        }
        consume(output, |bytes| Ok(file.write_all(bytes)?))?;
        file.as_file().sync_all()?;
        file.persist_noclobber(dir.join(id.to_string()))?;
        Ok(())
    }

    fn blob(bytes: &[u8]) -> CRYPT_INTEGER_BLOB {
        CRYPT_INTEGER_BLOB {
            cbData: bytes.len() as u32,
            pbData: bytes.as_ptr().cast_mut(),
        }
    }

    fn consume<T>(output: CRYPT_INTEGER_BLOB, read: impl FnOnce(&[u8]) -> Result<T>) -> Result<T> {
        ensure!(!output.pbData.is_null(), "Missing DPAPI output");
        // SAFETY: a successful DPAPI call transfers this LocalAlloc buffer
        // to us. Clear it and free it even if decoding or writing failed.
        unsafe {
            let bytes = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
            let result = read(bytes);
            bytes.zeroize();
            LocalFree(output.pbData.cast());
            result
        }
    }

    #[test]
    fn dpapi_binds_key_to_installation_and_rejects_replacement() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        let id = Uuid::new_v4();
        let other = Uuid::new_v4();
        let key = [42; 32];
        assert!(load_from(dir, id)?.is_none());
        insert_into(dir, id, &key)?;
        assert!(insert_into(dir, id, &[11; 32]).is_err());
        assert!(load_from(dir, id)? == Some(key));
        std::fs::copy(dir.join(id.to_string()), dir.join(other.to_string()))?;
        assert!(load_from(dir, other).is_err());
        Ok(())
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod platform {
    use super::*;

    pub(super) fn load(_: &str, _: Uuid) -> Result<Option<[u8; 32]>> {
        anyhow::bail!("Device key storage unavailable on this platform")
    }

    pub(super) fn insert(_: &str, _: Uuid, _: &[u8; 32]) -> Result<()> {
        anyhow::bail!("Device key storage unavailable on this platform")
    }
}

#[test]
fn rejects_truncated_or_extended_keys() {
    assert!(decode(&[42; 31]).is_err());
    assert!(decode(&[42; 33]).is_err());
    assert!(decode(&[42; 32]).unwrap() == [42; 32]);
}
