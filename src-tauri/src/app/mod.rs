//! Puts the app together: what is kept while it runs, the windows, the tray, the shortcut
//! keys and the settings window's commands. The work itself is in the parts these call.

mod commands;
#[cfg(debug_assertions)]
mod input_probe;
mod session_guard;
mod shortcuts;
mod tray;
mod window;

use crate::desktop::hotkeys::ShortcutCapture;
use crate::desktop::{autostart, input, overlay};
use crate::diagnostics::DiagnosticsStore;
use crate::pipeline::{self, PipelineSender};
use crate::recognizer::install;
use crate::settings::SettingsStore;
use crate::text::candidates;
use crate::{migration, ollama, paths};
use commands::{about, cloud, diagnostics, engine, keys, local_ai, settings, words};
use tauri::{AppHandle, Emitter, Manager};

/// Voice input, or None when it is off for this run.
struct VoiceInput(Option<PipelineSender>);

fn pipeline(app: &AppHandle) -> Option<&PipelineSender> {
    app.state::<VoiceInput>().inner().0.as_ref()
}

/// Development only: keys type a fixed text instead of recording (`input_probe`).
fn input_probe_enabled() -> bool {
    cfg!(debug_assertions) && std::env::var("VOICEWEAVE_TEST_INPUT").as_deref() == Ok("1")
}

/// Voice input runs unless it is turned off. The debug-only fixed
/// text probe takes precedence, and `VOICEWEAVE_DISABLE_CAPTURE=1` turns voice input off
/// (for example to rule it out while diagnosing another problem).
fn capture_enabled() -> bool {
    !input_probe_enabled() && std::env::var("VOICEWEAVE_DISABLE_CAPTURE").as_deref() != Ok("1")
}

pub fn run() {
    // Before anything opens the data folders (windows, WebView profile, worker).
    let (moved_settings, moved_models) = migration::migrate_legacy_data();
    let migrated = [moved_settings, moved_models]
        .iter()
        .any(|moved| *moved != migration::Moved::NothingToMove);
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            window::show(app)
        }))
        .setup(move |app| {
            set_up(app, migrated)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
                window.state::<ShortcutCapture>().set(false);
            }
        })
        .invoke_handler(tauri::generate_handler![
            about::open_manual,
            about::update_status,
            about::open_download_page,
            about::development_build,
            cloud::save_api_key,
            cloud::delete_api_key,
            cloud::api_key_status,
            cloud::cloud_models,
            diagnostics::diagnostics_snapshot,
            diagnostics::memory_top_apps,
            engine::probe_worker,
            engine::nvidia_gpu_present,
            engine::retry_engine,
            engine::engine_status,
            engine::cuda_status,
            engine::install_cuda,
            engine::cancel_cuda_install,
            engine::model_setup_status,
            engine::install_model,
            engine::cancel_model_install,
            engine::model_inventory,
            keys::hotkey_status,
            keys::capture_shortcut,
            keys::input_probe_enabled,
            keys::capture_probe_enabled,
            keys::list_input_devices,
            local_ai::polish_models,
            local_ai::ollama_status,
            local_ai::ollama_start,
            local_ai::ollama_install_start,
            local_ai::ollama_install_cancel,
            local_ai::ollama_pull_start,
            local_ai::ollama_pull_cancel,
            settings::answer_memory_prompt,
            settings::autostart_status,
            settings::get_settings,
            settings::save_settings,
            words::preview_dictionary,
            words::glossary_with_defaults,
            words::dictionary_candidates,
            words::remove_dictionary_candidate,
            words::screen_word_candidates,
            words::remove_screen_word_candidate,
        ])
        .run(tauri::generate_context!())
        .expect("failed to run VoiceWeave");
}

/// Everything in the order it depends on: the stores, then voice input, then the keys and
/// the tray that reach it.
fn set_up(app: &tauri::App, migrated: bool) -> Result<(), Box<dyn std::error::Error>> {
    let handle = app.handle();
    input::note_startup_clipboard();
    ollama::install::remove_leftover(handle);
    if migrated {
        // Shown in the settings window's notice area and its diagnostics tab.
        let _ = handle.emit(
            "user_notice",
            "以前の設定・辞書・モデルを新しい保存場所へ引き継ぎました",
        );
    }
    // A few recent errors and slow recordings survive a restart (numbers only).
    app.manage(match app.path().app_local_data_dir() {
        Ok(dir) => DiagnosticsStore::with_history(dir.join("diagnostics-history.json")),
        Err(_) => DiagnosticsStore::default(),
    });
    app.manage(candidates::CandidateStore::default());
    app.manage(candidates::ScreenWordStore::default());
    app.manage(install::Installers::default());
    app.manage(SettingsStore::new(paths::settings_file(handle)?));
    // An uninstall step (for example "uninstall before installing" during an update)
    // removes the Run entry; restore what the saved setting asks for. Release builds only
    // (development builds never register).
    if let Ok(loaded) = app.state::<SettingsStore>().load() {
        let _ = autostart::sync(loaded.into_settings().autostart);
    }
    window::fit(handle);
    let voice_input = if capture_enabled() {
        overlay::create(handle)?;
        let pipeline = pipeline::start(handle);
        session_guard::start(handle.clone(), pipeline.clone());
        Some(pipeline)
    } else {
        None
    };
    app.manage(VoiceInput(voice_input.clone()));
    shortcuts::start(handle, voice_input.clone())?;
    tray::create(app, voice_input)?;
    Ok(())
}
