//! A generic password per installation, readable after the first unlock so
//! the app can reconnect when it returns to the foreground, and bound to
//! this device: it never syncs to iCloud or restores onto another phone.
use anyhow::{Context, Result};
use reverie_link::KeyStore;
use security_framework::{
    access_control::{ProtectionMode, SecAccessControl},
    passwords::{PasswordOptions, generic_password, set_generic_password_options},
};
use uuid::Uuid;
use zeroize::Zeroize;

const NOT_FOUND: i32 = -25300;

#[derive(Clone)]
pub struct Vault {
    service: String,
}

impl Vault {
    pub fn new(identifier: &str) -> Self {
        Self {
            service: format!("{identifier}.device-link"),
        }
    }

    fn options(&self, id: Uuid) -> PasswordOptions {
        let mut options = PasswordOptions::new_generic_password(&self.service, &id.to_string());
        options.set_access_synchronized(Some(false));
        options
    }
}

impl KeyStore for Vault {
    fn load(&self, id: Uuid) -> Result<Option<[u8; 32]>> {
        match generic_password(self.options(id)) {
            Ok(mut bytes) => {
                let key = <[u8; 32]>::try_from(bytes.as_slice()).ok();
                bytes.zeroize();
                key.map(Some).context("Invalid device key length")
            }
            Err(error) if error.code() == NOT_FOUND => Ok(None),
            Err(error) => Err(error).context("Keychain unavailable"),
        }
    }

    fn insert(&self, id: Uuid, key: &[u8; 32]) -> Result<()> {
        anyhow::ensure!(self.load(id)?.is_none(), "Device key already exists");
        let mut options = self.options(id);
        options.set_access_control(SecAccessControl::create_with_protection(
            Some(ProtectionMode::AccessibleAfterFirstUnlockThisDeviceOnly),
            0,
        )?);
        options.set_label("Reverie device link");
        set_generic_password_options(key, options).context("Keychain write failed")
    }
}
