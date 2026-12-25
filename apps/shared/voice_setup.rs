//! Automatic installs belong to the device that records the audio.
//! The opt-out lives outside the evictable model cache.
use reverie_speech::SpeechEngine;
use std::{path::PathBuf, sync::Mutex};
use tauri::{AppHandle, Manager, State};

pub(crate) struct VoiceSetup {
    enabled: bool,
    marker: PathBuf,
    automatic: Mutex<bool>,
}

pub(crate) fn init(app: &AppHandle, enabled: bool) -> tauri::Result<()> {
    let marker = app.path().app_config_dir()?.join("voice-manual-only");
    let automatic = Mutex::new(matches!(marker.try_exists(), Ok(false)));
    app.manage(VoiceSetup {
        enabled,
        marker,
        automatic,
    });
    crate::network::observe(app);
    refresh(app);
    Ok(())
}

#[derive(serde::Serialize)]
pub(crate) struct Settings {
    automatic: bool,
    bytes: u64,
}

#[tauri::command]
pub(crate) fn speech_download_settings(
    setup: State<'_, VoiceSetup>,
    engine: State<'_, SpeechEngine>,
) -> Settings {
    Settings {
        automatic: *setup.automatic.lock().unwrap(),
        bytes: engine.model_bytes(),
    }
}

#[tauri::command]
pub(crate) fn speech_set_auto_download(
    setup: State<'_, VoiceSetup>,
    engine: State<'_, SpeechEngine>,
    enabled: bool,
    cancel: bool,
) -> Result<(), String> {
    let mut automatic = setup.automatic.lock().unwrap();
    if cancel {
        engine.cancel_provision(false);
    }
    if *automatic != enabled {
        let saved = if enabled {
            std::fs::remove_file(&setup.marker)
        } else {
            std::fs::create_dir_all(setup.marker.parent().unwrap())
                .and_then(|_| std::fs::write(&setup.marker, b""))
        };
        saved.map_err(|_| "Couldn't save the download preference.")?;
        *automatic = enabled;
    }
    reconcile(&engine, setup.enabled && *automatic);
    Ok(())
}

pub(crate) fn refresh(app: &AppHandle) {
    let setup = app.state::<VoiceSetup>();
    let automatic = setup.automatic.lock().unwrap();
    reconcile(&app.state::<SpeechEngine>(), setup.enabled && *automatic);
}

fn reconcile(engine: &SpeechEngine, automatic: bool) {
    if automatic && crate::network::unmetered() {
        engine.provision_automatically();
    } else {
        engine.cancel_provision(true);
    }
}
