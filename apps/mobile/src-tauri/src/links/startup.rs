//! Opening this phone's installation. Nothing is created until the person
//! starts pairing; afterwards the saved pairings reopen on launch. A phone
//! has no Quit, so unlike the desktop no shutdown has to fence a late bind:
//! the operating system ends the process.
use super::{PhoneLinks, device};
use device_link::{Discovery, Error, ReleaseChannel};
use reverie_link::{
    SavedRoutes,
    installation::{Installation, Local, Opened, Recovery},
};
use reverie_peer::link::DeviceKind;
use std::{path::PathBuf, sync::Mutex};
use tauri::{AppHandle, Manager};
use uuid::Uuid;

enum Phase {
    Checking,
    Idle,
    Ready,
    Failed(Error),
    Missing(Recovery),
}

pub(crate) struct Installed {
    phase: Mutex<Phase>,
    // Serializes opening, provisioning and reset. Never held by a reader.
    work: tokio::sync::Mutex<()>,
}

enum Request {
    Restore,
    Pair,
    Reset(Uuid),
}

impl Installed {
    pub(super) fn checking(&self) -> bool {
        matches!(*self.phase.lock().unwrap(), Phase::Checking)
    }
    pub(super) fn idle(&self) -> bool {
        matches!(*self.phase.lock().unwrap(), Phase::Idle)
    }
    pub(super) fn failure(&self) -> Option<(&'static str, Option<Uuid>)> {
        match &*self.phase.lock().unwrap() {
            Phase::Missing(recovery) => Some((
                "Reverie can’t find this device’s key. Its pairings can’t be used.",
                Some(recovery.token),
            )),
            Phase::Failed(error) => Some((
                match error {
                    Error::Identity(_) => {
                        "Reverie could not access this device’s key. Unlock the device and try again."
                    }
                    Error::Store => "Could not read saved computers. Try again.",
                    Error::Bind | Error::Offline | Error::Route => {
                        "Could not start device links. Check Wi-Fi and local network access, then try again."
                    }
                    _ => "Could not open device links. Try again.",
                },
                None,
            )),
            _ => None,
        }
    }
}

pub(crate) fn restore(app: &AppHandle) {
    app.manage(Installed {
        phase: Mutex::new(Phase::Checking),
        work: tokio::sync::Mutex::new(()),
    });
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let _ = run(&app, Request::Restore).await;
    });
}

pub(super) async fn prepare(app: &AppHandle) -> Result<(), Error> {
    run(app, Request::Pair).await
}

pub(super) async fn retry(app: &AppHandle) -> Result<(), Error> {
    run(app, Request::Restore).await
}

pub(super) async fn reset(app: &AppHandle, token: Uuid) -> Result<(), Error> {
    run(app, Request::Reset(token)).await
}

async fn run(app: &AppHandle, request: Request) -> Result<(), Error> {
    let installed = app.state::<Installed>();
    let _work = installed.work.lock().await;
    let reset = {
        let mut phase = installed.phase.lock().unwrap();
        match (&*phase, &request) {
            (Phase::Ready, Request::Reset(_)) => return Err(Error::Retired),
            (Phase::Ready, _) => return Ok(()),
            (Phase::Missing(recovery), Request::Reset(token)) if recovery.token == *token => (),
            (_, Request::Reset(_)) => return Err(Error::Retired),
            (Phase::Idle, Request::Pair) | (_, Request::Restore) => (),
            (_, Request::Pair) => return Err(Error::Deferred),
        }
        match (std::mem::replace(&mut *phase, Phase::Checking), &request) {
            (Phase::Missing(recovery), Request::Reset(token)) => Some((recovery, *token)),
            _ => None,
        }
    };
    let result = open(app, matches!(request, Request::Pair), reset).await;
    let mut phase = installed.phase.lock().unwrap();
    match result {
        Ok(Phase::Missing(recovery)) => {
            *phase = Phase::Missing(recovery);
            Err(Error::Store)
        }
        Ok(next) => {
            *phase = next;
            Ok(())
        }
        Err(error) => {
            #[cfg(debug_assertions)]
            eprintln!("[reverie] device link startup failed ({error:?})");
            *phase = Phase::Failed(error);
            Err(error)
        }
    }
}

/// The phone's private directory for its trust store and installation ID.
/// One per channel: a debug and a release build can share app data, and each
/// must open its own installation. The credential names follow the
/// installation ID, so the Keychain and Keystore entries separate too.
fn root(app: &AppHandle) -> Result<PathBuf, Error> {
    let root = app
        .path()
        .app_data_dir()
        .map_err(|_| Error::Store)?
        .join(match CHANNEL {
            ReleaseChannel::Production => "device-link",
            ReleaseChannel::Development => "device-link-dev",
        });
    std::fs::create_dir_all(&root).map_err(|_| Error::Store)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700))
            .map_err(|_| Error::Store)?;
    }
    #[cfg(target_os = "ios")]
    exclude_from_backup(&root)?;
    Ok(root)
}

/// The key never reaches another device, so neither should the pairings it
/// signs for: a phone restored from a backup starts unpaired rather than
/// holding pairings it can't use. (Android disables app backup outright.)
#[cfg(target_os = "ios")]
fn exclude_from_backup(path: &std::path::Path) -> Result<(), Error> {
    use objc2_foundation::{NSNumber, NSString, NSURL, NSURLIsExcludedFromBackupKey};
    let path = NSString::from_str(path.to_str().ok_or(Error::Store)?);
    let url = NSURL::fileURLWithPath_isDirectory(&path, true);
    let yes = NSNumber::new_bool(true);
    // SAFETY: the key takes a boolean NSNumber.
    unsafe { url.setResourceValue_forKey_error(Some(&yes), NSURLIsExcludedFromBackupKey) }
        .map_err(|_| Error::Store)
}

// A debug build pairs with the desktop's dev channel (`npm run dev`) and a
// release build with production, whatever the bundle identifier: Android's
// package name cannot carry the dev suffix without a second Android project.
const CHANNEL: ReleaseChannel = if cfg!(debug_assertions) {
    ReleaseChannel::Development
} else {
    ReleaseChannel::Production
};

async fn open(
    app: &AppHandle,
    initiated: bool,
    reset: Option<(Recovery, Uuid)>,
) -> Result<Phase, Error> {
    let root = root(app)?;
    let routes = SavedRoutes::open(&root);
    let (vault, name) = device::platform(app).await?;
    let local = Local {
        kind: DeviceKind::Phone,
        channel: CHANNEL,
        name,
        discovery: Discovery::Local,
    };
    let opened = tauri::async_runtime::spawn_blocking(move || {
        if let Some((recovery, token)) = reset {
            recovery.reset(&root, token, vault)?;
            return Ok(Opened::Idle);
        }
        Installation::open(&root, initiated, local, vault)
    })
    .await
    .map_err(|_| Error::Store)??;
    let installation = match opened {
        Opened::Idle => return Ok(Phase::Idle),
        Opened::Missing(recovery) => return Ok(Phase::Missing(recovery)),
        Opened::Ready(installation) => *installation,
    };
    let links = PhoneLinks::bind(installation.config, routes).await?;
    if !app.manage(links) {
        return Err(Error::Policy);
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        app.state::<PhoneLinks>().follow_routes().await;
    });
    Ok(Phase::Ready)
}
