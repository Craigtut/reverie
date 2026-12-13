//! Local Noise identity only. The installation ID selects a key independently
//! of workspace data. A missing key and an inaccessible vault are distinct.
use anyhow::{Result, ensure};
use std::path::Path;
use uuid::Uuid;

pub(super) trait Store {
    fn load(&self, root: &Path, id: Uuid) -> Result<Option<[u8; 32]>>;
    fn insert(&self, root: &Path, id: Uuid, key: &[u8; 32]) -> Result<()>;

    fn save(&self, root: &Path, id: Uuid, key: &[u8; 32]) -> Result<()> {
        if let Some(existing) = self.load(root, id)? {
            ensure!(&existing == key, "Device identity already exists");
            return Ok(());
        }
        // Creation must also be exclusive across concurrent desktop processes.
        self.insert(root, id, key)
    }
}

enum Backend {
    System,
    #[cfg(target_os = "macos")]
    Blocked,
    #[cfg(all(target_os = "macos", debug_assertions, feature = "agent-automation"))]
    Trial,
}

pub(super) fn select(identifier: &str) -> impl Store {
    #[cfg(target_os = "macos")]
    {
        mac_backend(
            identifier,
            std::env::var_os("REVERIE_DISPOSABLE_PEER_IDENTITY").as_deref(),
            std::env::var_os("REVERIE_AGENT_AUTOMATION").as_deref() == Some("1".as_ref()),
        )
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = identifier;
        Backend::System
    }
}

#[cfg(target_os = "macos")]
const TRIAL_ID: &str = "com.muselab.reverie.peer-trial.dev";

#[cfg(target_os = "macos")]
fn mac_backend(identifier: &str, flag: Option<&std::ffi::OsStr>, automation: bool) -> Backend {
    // Reserve this identifier even on builds that omit the automation feature.
    match (identifier, flag, automation) {
        #[cfg(all(debug_assertions, feature = "agent-automation"))]
        (TRIAL_ID, Some(value), true) if value == "1" => Backend::Trial,
        (TRIAL_ID, _, _) | (_, Some(_), _) => Backend::Blocked,
        _ => Backend::System,
    }
}

impl Store for Backend {
    fn load(&self, _root: &Path, id: Uuid) -> Result<Option<[u8; 32]>> {
        match self {
            Self::System => platform::load(id),
            #[cfg(target_os = "macos")]
            Self::Blocked => anyhow::bail!("Invalid device trial configuration"),
            #[cfg(all(target_os = "macos", debug_assertions, feature = "agent-automation"))]
            Self::Trial => trial::load(_root, id),
        }
    }

    fn insert(&self, _root: &Path, id: Uuid, key: &[u8; 32]) -> Result<()> {
        match self {
            Self::System => platform::insert(id, key),
            #[cfg(target_os = "macos")]
            Self::Blocked => anyhow::bail!("Invalid device trial configuration"),
            #[cfg(all(target_os = "macos", debug_assertions, feature = "agent-automation"))]
            Self::Trial => trial::insert(_root, id, key),
        }
    }
}

#[cfg(all(target_os = "macos", debug_assertions, feature = "agent-automation"))]
mod trial;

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

    const SERVICE: &str = "com.muselab.reverie.device-identity";

    pub(super) fn load(id: Uuid) -> Result<Option<[u8; 32]>> {
        let chain = SecKeychain::default()?;
        match chain.find_generic_password(SERVICE, &id.to_string()) {
            Ok((password, _)) => decode(password.as_ref()).map(Some),
            Err(error) if error.code() == errSecItemNotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    pub(super) fn insert(id: Uuid, key: &[u8; 32]) -> Result<()> {
        SecKeychain::default()?.add_generic_password(SERVICE, &id.to_string(), key)?;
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

    fn directory() -> Result<PathBuf> {
        let dir = dirs::data_local_dir()
            .context("Local app data unavailable")?
            .join("com.muselab.reverie.device-identity");
        reverie_core::local_ipc::private_directory(&dir)?;
        Ok(dir)
    }

    pub(super) fn load(id: Uuid) -> Result<Option<[u8; 32]>> {
        load_from(&directory()?, id)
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

    pub(super) fn insert(id: Uuid, key: &[u8; 32]) -> Result<()> {
        insert_into(&directory()?, id, key)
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

    pub(super) fn load(_: Uuid) -> Result<Option<[u8; 32]>> {
        anyhow::bail!("Device key storage unavailable on this platform")
    }

    pub(super) fn insert(_: Uuid, _: &[u8; 32]) -> Result<()> {
        anyhow::bail!("Device key storage unavailable on this platform")
    }
}

#[test]
fn rejects_truncated_or_extended_keys() {
    assert!(decode(&[42; 31]).is_err());
    assert!(decode(&[42; 33]).is_err());
    assert!(decode(&[42; 32]).unwrap() == [42; 32]);
}

#[cfg(target_os = "macos")]
#[test]
fn trial_misconfiguration_blocks_both_backends() {
    let enabled = Some("1".as_ref());
    for identifier in ["com.muselab.reverie", "com.muselab.reverie.dev"] {
        assert!(matches!(
            mac_backend(identifier, None, true),
            Backend::System
        ));
        assert!(matches!(
            mac_backend(identifier, enabled, true),
            Backend::Blocked
        ));
    }
    assert!(matches!(
        mac_backend(TRIAL_ID, None, true),
        Backend::Blocked
    ));
    assert!(matches!(
        mac_backend(TRIAL_ID, enabled, false),
        Backend::Blocked
    ));
    assert!(matches!(
        mac_backend(TRIAL_ID, Some("0".as_ref()), true),
        Backend::Blocked
    ));
    #[cfg(not(all(debug_assertions, feature = "agent-automation")))]
    assert!(matches!(
        mac_backend(TRIAL_ID, enabled, true),
        Backend::Blocked
    ));
}
