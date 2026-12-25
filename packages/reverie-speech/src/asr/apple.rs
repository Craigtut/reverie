use crate::MicPermission;
use std::{
    ffi::{CStr, CString, c_char, c_void},
    path::Path,
    ptr::NonNull,
};

unsafe extern "C" {
    fn rv_nano_supported() -> bool;
    fn rv_mic_status() -> i32;
    #[cfg(target_os = "ios")]
    fn rv_mic_authorize() -> i32;
    fn rv_mic_begin() -> bool;
    fn rv_mic_end();
    fn rv_nano_load(path: *const c_char) -> *mut c_void;
    fn rv_nano_drop(handle: *mut c_void);
    fn rv_nano_run(handle: *mut c_void, pcm: *const f32, len: usize) -> *mut c_char;
    fn free(ptr: *mut c_void);
}

pub(crate) fn supported() -> bool {
    cfg!(target_arch = "aarch64") && unsafe { rv_nano_supported() }
}
pub(crate) fn permission() -> MicPermission {
    match unsafe { rv_mic_status() } {
        1 => MicPermission::Granted,
        0 => MicPermission::Undetermined,
        _ => MicPermission::Denied,
    }
}

#[cfg(target_os = "ios")]
pub fn authorize_microphone() -> Result<(), String> {
    match unsafe { rv_mic_authorize() } {
        1 => Ok(()),
        -1 => Err("Allow microphone access for Reverie in Settings.".into()),
        _ => Err("Return to Reverie to start recording.".into()),
    }
}

pub(crate) struct AudioSession;
impl AudioSession {
    pub(crate) fn begin() -> Result<Self, String> {
        if unsafe { rv_mic_begin() } {
            Ok(Self)
        } else {
            Err("Can't use the microphone. Check microphone access in Settings.".into())
        }
    }
}
impl Drop for AudioSession {
    fn drop(&mut self) {
        unsafe { rv_mic_end() }
    }
}

// The worker owns one retained Swift actor. No other thread can call or free it.
pub(crate) struct Model(NonNull<c_void>);
impl Model {
    pub(super) fn load(dir: &Path) -> Result<Self, String> {
        let path = CString::new(dir.as_os_str().as_encoded_bytes())
            .map_err(|_| "Invalid speech model path")?;
        NonNull::new(unsafe { rv_nano_load(path.as_ptr()) })
            .map(Self)
            .ok_or_else(|| "Couldn't load the Core ML speech model.".into())
    }
    pub(crate) fn transcribe(&mut self, samples: &[f32]) -> Result<String, String> {
        // Swift copies the buffer before returning and transfers a strdup string.
        unsafe {
            let text = rv_nano_run(self.0.as_ptr(), samples.as_ptr(), samples.len());
            if text.is_null() {
                return Err("Couldn't transcribe this recording.".into());
            }
            let result = CStr::from_ptr(text).to_string_lossy().into_owned();
            free(text.cast());
            Ok(result)
        }
    }
}
impl Drop for Model {
    fn drop(&mut self) {
        unsafe { rv_nano_drop(self.0.as_ptr()) }
    }
}
