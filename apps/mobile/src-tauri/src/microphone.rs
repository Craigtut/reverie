//! Resolve Android runtime permission before opening Oboe on the audio worker.
use std::sync::Mutex;
use tokio::sync::oneshot;

static PENDING: Mutex<Option<oneshot::Sender<bool>>> = Mutex::new(None);

#[unsafe(no_mangle)]
extern "system" fn Java_com_muselab_reverie_mobile_MainActivity_microphoneResult(
    _: jni::JNIEnv,
    _: jni::objects::JObject,
    granted: jni::sys::jboolean,
) {
    if let Some(tx) = PENDING.lock().unwrap().take() {
        let _ = tx.send(granted != 0);
    }
}

pub(crate) async fn authorize(window: tauri::WebviewWindow) -> Result<(), String> {
    let (tx, rx) = oneshot::channel();
    {
        let mut pending = PENDING.lock().unwrap();
        if pending.is_some() {
            return Err("Already asking for microphone access.".into());
        }
        *pending = Some(tx);
    }
    if let Err(error) = window.with_webview(|view| {
        view.jni_handle().exec(|env, activity, _| {
            if env
                .call_method(activity, "requestMicrophone", "()V", &[])
                .is_err()
            {
                let _ = env.exception_clear();
                PENDING.lock().unwrap().take();
            }
        });
    }) {
        PENDING.lock().unwrap().take();
        return Err(error.to_string());
    }
    match tokio::time::timeout(std::time::Duration::from_secs(60), rx).await {
        Ok(Ok(true)) => Ok(()),
        Ok(Ok(false)) => Err("Allow microphone access in Android settings.".into()),
        Ok(Err(_)) => Err("Couldn't request microphone access.".into()),
        Err(_) => {
            PENDING.lock().unwrap().take();
            Err("Microphone request timed out.".into())
        }
    }
}
