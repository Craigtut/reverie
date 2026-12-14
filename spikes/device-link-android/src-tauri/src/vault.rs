use std::{sync::Arc, time::Duration};

use device_link::{Identity, IdentityError, IdentitySource};
use jni::{
    JNIEnv, JavaVM,
    objects::{GlobalRef, JByteArray, JObject},
};
use tauri::WebviewWindow;
use tokio::{sync::oneshot, time::timeout};
use zeroize::Zeroizing;

struct Vault(JavaVM, GlobalRef);

impl Vault {
    fn capture(env: &mut JNIEnv<'_>, activity: &JObject<'_>) -> jni::errors::Result<Option<Self>> {
        let object = env
            .call_method(activity, "probeVault", "()Ljava/lang/Object;", &[])?
            .l()?;
        if object.is_null() {
            return Ok(None);
        }
        Ok(Some(Self(env.get_java_vm()?, env.new_global_ref(object)?)))
    }

    fn worker<T>(
        &self,
        op: impl FnOnce(&mut JNIEnv<'_>) -> jni::errors::Result<T>,
    ) -> Result<T, IdentityError> {
        let mut env = self
            .0
            .attach_current_thread()
            .map_err(|_| IdentityError::Unavailable)?;
        let result = env.with_local_frame(8, op);
        if result.is_err() {
            let _ = env.exception_clear();
        }
        result.map_err(|_| IdentityError::Unavailable)
    }
}

impl IdentitySource for Vault {
    fn load_into(&self, destination: &mut [u8; 32]) -> Result<(), IdentityError> {
        let seed = self.worker(|env| {
            let bytes = JByteArray::from(env.call_method(&self.1, "readSeed", "()[B", &[])?.l()?);
            let result = env.convert_byte_array(&bytes).map(Zeroizing::new);
            env.set_byte_array_region(&bytes, 0, &[0; 32])?;
            result
        })?;
        *destination = seed
            .as_slice()
            .try_into()
            .map_err(|_| IdentityError::Corrupt)?;
        Ok(())
    }
}

pub(super) async fn identity(window: WebviewWindow) -> Result<Identity, &'static str> {
    let (send, receive) = oneshot::channel();
    window
        .with_webview(move |view| {
            view.jni_handle().exec(move |env, activity, _| {
                let result = Vault::capture(env, activity);
                if result.is_err() {
                    let _ = env.exception_clear();
                }
                let _ = send.send(result);
            });
        })
        .map_err(|_| "WebView unavailable")?;
    let vault = timeout(Duration::from_secs(5), receive)
        .await
        .map_err(|_| "Activity timed out")?
        .map_err(|_| "Activity closed")?
        .map_err(|_| "Vault unavailable")?
        .ok_or("Allow local network access, then start again")?;
    tokio::task::spawn_blocking(move || {
        vault
            .worker(|env| env.call_method(&vault.1, "prepare", "()V", &[])?.v())
            .map_err(|_| "Cannot open the probe vault")?;
        Identity::resolve(Arc::new(vault)).map_err(|_| "Cannot read the probe identity")
    })
    .await
    .map_err(|_| "Vault worker stopped")?
}
