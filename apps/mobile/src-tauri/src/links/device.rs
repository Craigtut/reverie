//! What the platform contributes: the key store and the name a computer
//! shows when it reviews this device.
use crate::vault::Vault;
use device_link::Error;
use tauri::AppHandle;

#[cfg(target_os = "android")]
pub(super) async fn platform(app: &AppHandle) -> Result<(Vault, String), Error> {
    use tauri::Manager;
    use tokio::sync::oneshot;
    let window = app.get_webview_window("main").ok_or(Error::Offline)?;
    let (send, receive) = oneshot::channel();
    window
        .with_webview(move |view| {
            view.jni_handle().exec(move |env, activity, _| {
                let result = Vault::capture(env, activity).and_then(|vault| {
                    let name = env
                        .call_method(activity, "deviceName", "()Ljava/lang/String;", &[])?
                        .l()?;
                    let name: String = env.get_string(&name.into())?.into();
                    Ok((vault, name))
                });
                if result.is_err() {
                    let _ = env.exception_clear();
                }
                let _ = send.send(result);
            });
        })
        .map_err(|_| Error::Offline)?;
    tokio::time::timeout(std::time::Duration::from_secs(5), receive)
        .await
        .map_err(|_| Error::Timeout)?
        .map_err(|_| Error::Offline)?
        .map_err(|_| Error::Identity(device_link::IdentityError::Unavailable))
}

#[cfg(target_os = "ios")]
pub(super) async fn platform(app: &AppHandle) -> Result<(Vault, String), Error> {
    // Since iOS 16 an app sees only the model ("iPhone", "iPad") unless
    // Apple grants the user-assigned device name entitlement.
    let identifier = app.config().identifier.clone();
    let (send, receive) = tokio::sync::oneshot::channel();
    app.run_on_main_thread(move || {
        let model = objc2::MainThreadMarker::new().map(|main| {
            objc2_ui_kit::UIDevice::currentDevice(main)
                .model()
                .to_string()
        });
        let _ = send.send(model);
    })
    .map_err(|_| Error::Offline)?;
    let name = receive.await.ok().flatten().unwrap_or_default();
    Ok((Vault::new(&identifier), name))
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub(super) async fn platform(_: &AppHandle) -> Result<(Vault, String), Error> {
    Err(Error::Identity(device_link::IdentityError::Unavailable))
}
