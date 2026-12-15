//! This phone's device key. It never leaves the platform's protected store
//! except to start the link node, never syncs, never moves to another
//! device, and is never shown to the WebView. iOS keeps it in the Keychain
//! for this device only (a backup can restore it to the same device, never to
//! another); Android keeps it in a file wrapped by an Android Keystore key, in
//! the no-backup directory.
#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "ios")]
mod ios;

#[cfg(target_os = "android")]
pub use android::Vault;
#[cfg(target_os = "ios")]
pub use ios::Vault;

/// A build for the computer it was compiled on (`cargo check`, tests) has
/// no protected store, so it never provisions a key.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
#[derive(Clone)]
pub struct Vault;

#[cfg(not(any(target_os = "android", target_os = "ios")))]
impl reverie_link::KeyStore for Vault {
    fn load(&self, _: uuid::Uuid) -> anyhow::Result<Option<[u8; 32]>> {
        anyhow::bail!("No device key store on this platform")
    }
    fn insert(&self, _: uuid::Uuid, _: &[u8; 32]) -> anyhow::Result<()> {
        anyhow::bail!("No device key store on this platform")
    }
}
