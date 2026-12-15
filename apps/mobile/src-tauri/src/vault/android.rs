//! The key lives in a file under `noBackupFilesDir`, encrypted with an
//! AES-GCM key that never leaves the Android Keystore (`DeviceVault.kt`).
//! The activity hands Rust its vault once; calls run on blocking workers.
use anyhow::{Context, Result};
use jni::{
    JNIEnv, JavaVM,
    objects::{GlobalRef, JByteArray, JObject, JValue},
};
use reverie_link::KeyStore;
use std::sync::Arc;
use uuid::Uuid;
use zeroize::Zeroizing;

#[derive(Clone)]
pub struct Vault(Arc<(JavaVM, GlobalRef)>);

impl Vault {
    /// Called on the activity's thread with the activity object.
    pub fn capture(env: &mut JNIEnv<'_>, activity: &JObject<'_>) -> jni::errors::Result<Self> {
        let object = env
            .call_method(activity, "deviceVault", "()Ljava/lang/Object;", &[])?
            .l()?;
        Ok(Self(Arc::new((
            env.get_java_vm()?,
            env.new_global_ref(object)?,
        ))))
    }

    fn call<T>(
        &self,
        op: impl FnOnce(&mut JNIEnv<'_>, &JObject<'_>) -> jni::errors::Result<T>,
    ) -> Result<T> {
        let (vm, vault) = &*self.0;
        let mut env = vm.attach_current_thread().context("JVM unavailable")?;
        let result = env.with_local_frame(8, |env| op(env, vault.as_obj()));
        if result.is_err() {
            let _ = env.exception_clear();
        }
        result.context("Device vault failed")
    }
}

impl KeyStore for Vault {
    fn load(&self, id: Uuid) -> Result<Option<[u8; 32]>> {
        let seed = self.call(|env, vault| {
            let name = env.new_string(id.to_string())?;
            let value = env
                .call_method(
                    vault,
                    "read",
                    "(Ljava/lang/String;)[B",
                    &[JValue::Object(&name)],
                )?
                .l()?;
            if value.is_null() {
                return Ok(None);
            }
            let bytes = JByteArray::from(value);
            let seed = env.convert_byte_array(&bytes).map(Zeroizing::new)?;
            let blank = vec![0i8; seed.len()];
            env.set_byte_array_region(&bytes, 0, &blank)?;
            Ok(Some(seed))
        })?;
        seed.map(|bytes| {
            <[u8; 32]>::try_from(bytes.as_slice()).context("Invalid device key length")
        })
        .transpose()
    }

    fn insert(&self, id: Uuid, key: &[u8; 32]) -> Result<()> {
        self.call(|env, vault| {
            let name = env.new_string(id.to_string())?;
            let bytes = env.byte_array_from_slice(key)?;
            let result = env
                .call_method(
                    vault,
                    "write",
                    "(Ljava/lang/String;[B)V",
                    &[JValue::Object(&name), JValue::Object(&bytes)],
                )
                .and_then(|v| v.v());
            let blank = [0i8; 32];
            env.set_byte_array_region(&bytes, 0, &blank)?;
            result
        })
    }
}
