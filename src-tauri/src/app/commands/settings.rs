//! Reading and saving the settings, and what follows from a saved change.

use crate::app::{self, shortcuts};
use crate::desktop::autostart::{self, AutostartStatus};
use crate::desktop::hotkeys::HotkeyService;
use crate::memory;
use crate::ollama;
use crate::settings::{LoadResult, Settings, SettingsStore};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub(crate) struct SettingsResponse {
    settings: Settings,
    recovered: bool,
}

#[tauri::command]
pub(crate) fn get_settings(app: AppHandle) -> Result<SettingsResponse, String> {
    match app.state::<SettingsStore>().load() {
        Ok(LoadResult::Defaults(settings)) | Ok(LoadResult::Loaded(settings)) => {
            Ok(SettingsResponse {
                settings,
                recovered: false,
            })
        }
        Ok(LoadResult::RecoveredDefaults { settings, .. }) => {
            let _ = app.emit(
                "user_notice",
                "設定ファイルを読み込めなかったため、既定値で起動しました",
            );
            Ok(SettingsResponse {
                settings,
                recovered: true,
            })
        }
        Err(error) => Err(error.to_string()),
    }
}

#[tauri::command]
pub(crate) async fn save_settings(
    app: AppHandle,
    settings: Settings,
    expected_revision: u64,
) -> Result<Settings, String> {
    let restore = shortcuts::apply(&app, &settings)?;
    let saved = persist(&app, settings, expected_revision).await;
    let saved = match (saved, restore) {
        (Ok(saved), _) => saved,
        (Err(error), Some(previous)) => {
            // Saving failed: the screen still shows the old shortcuts, so restore them.
            let _ = app.state::<HotkeyService>().rebind(previous);
            return Err(error);
        }
        (Err(error), None) => return Err(error),
    };
    // The setting is saved either way; a Windows registration failure is reported
    // separately, and the screen re-reads what Windows will actually do.
    if autostart::sync(saved.autostart).is_err() {
        let _ = app.emit(
            "user_notice",
            "設定は保存しましたが、Windowsの自動起動を変更できませんでした",
        );
    }
    Ok(saved)
}

/// Saves through the pipeline, which uses the new settings from then on; without voice
/// input, straight to the file.
async fn persist(
    app: &AppHandle,
    settings: Settings,
    expected_revision: u64,
) -> Result<Settings, String> {
    match app::pipeline(app) {
        Some(pipeline) => pipeline.save_settings(settings, expected_revision).await,
        None => app
            .state::<SettingsStore>()
            .save(&settings, expected_revision)
            .map_err(|error| error.to_string()),
    }
}

/// The answer to the memory question (`memory::prompt`): switch the punctuation to the
/// built-in rules for good, or leave it. Works without the settings window.
#[tauri::command]
pub(crate) async fn answer_memory_prompt(
    app: AppHandle,
    switch_to_rules: bool,
) -> Result<(), String> {
    if switch_to_rules {
        let current = app
            .state::<SettingsStore>()
            .load()
            .map_err(|error| error.to_string())?
            .into_settings();
        let model = current.punctuation.model.clone();
        let endpoint = current.polish.endpoint.clone();
        let revision = current.revision;
        let mut next = current;
        next.punctuation.mode = "rules".into();
        let saved = persist(&app, next, revision).await?;
        let _ = app.emit("settings_reloaded", saved.revision);
        // The model is no longer needed: take it off now, to free its memory.
        std::thread::spawn(move || {
            let _ = ollama::unload(&endpoint, &model);
        });
        let _ = app.emit(
            "user_notice",
            "句読点を「規則」に切り替えました（設定の「句読点の補い方」でいつでも戻せます）",
        );
    }
    memory::prompt::close(&app);
    Ok(())
}

#[tauri::command]
pub(crate) fn autostart_status() -> AutostartStatus {
    autostart::status()
}
