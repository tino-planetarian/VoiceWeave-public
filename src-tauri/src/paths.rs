//! Where the app keeps its files, and where its recognizer is.

use crate::recognizer::{models::ModelRoots, Program};
use std::path::PathBuf;
use tauri::{AppHandle, Manager};

pub fn settings_file(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app
        .path()
        .app_config_dir()
        .map_err(|error| error.to_string())?
        .join("settings.json"))
}

pub fn model_roots(app: &AppHandle) -> Result<ModelRoots, String> {
    let managed = app
        .path()
        .app_local_data_dir()
        .map_err(|_| "モデル保存先を確認できませんでした".to_owned())?
        .join("models");
    #[cfg(debug_assertions)]
    let development = Some(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("project root")
            .join("models"),
    );
    #[cfg(not(debug_assertions))]
    let development = None;
    Ok(ModelRoots {
        managed,
        development,
    })
}

/// The recognizer's program, its first arguments and the folder it runs in. The installed app
/// runs its own copy; development runs the sources (`python -m voiceweave_worker`).
pub fn worker_program(_app: &AppHandle) -> Result<Program, String> {
    #[cfg(debug_assertions)]
    {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .ok_or("Cannot locate project root")?
            .to_path_buf();
        let executable = std::env::var_os("VOICEWEAVE_PYTHON")
            .map(PathBuf::from)
            .unwrap_or_else(|| root.join(".venv/Scripts/python.exe"));
        Ok((
            executable,
            &["-m", "voiceweave_worker"],
            root.join("worker"),
        ))
    }
    #[cfg(not(debug_assertions))]
    {
        let exe = _app
            .path()
            .resource_dir()
            .map_err(|e| e.to_string())?
            .join("stt/voiceweave_worker/voiceweave_worker.exe");
        let cwd = exe
            .parent()
            .ok_or("Invalid worker resource path")?
            .to_path_buf();
        Ok((exe, &[], cwd))
    }
}
