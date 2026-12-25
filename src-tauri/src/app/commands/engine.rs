//! The recognizer: its state, its models and the GPU runtime.

use crate::app;
use crate::pipeline::EngineStatus;
use crate::recognizer::worker::Worker;
use crate::recognizer::{cuda, install, models};
use crate::{gpu, paths};
use serde::Serialize;
use std::path::PathBuf;
use tauri::{AppHandle, State};

#[tauri::command]
pub(crate) fn engine_status(app: AppHandle) -> EngineStatus {
    app::pipeline(&app)
        .map(|pipeline| pipeline.status())
        .unwrap_or_default()
}

/// Same as the tray item: prepare a fresh engine after a failure. Never resends a
/// failed recognition; it only makes the next recording possible again.
#[tauri::command]
pub(crate) fn retry_engine(app: AppHandle) {
    if let Some(pipeline) = app::pipeline(&app) {
        pipeline.retry_engine(&app);
    }
}

/// Re-prepare the saved model, e.g. after a GPU runtime or model was installed.
fn reload_engine(app: &AppHandle) {
    if let Some(pipeline) = app::pipeline(app) {
        pipeline.reload_engine();
    }
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub(crate) struct WorkerProbe {
    version: String,
}

/// Whether the recognizer's program starts and stops, and its version.
#[tauri::command]
pub(crate) async fn probe_worker(app: AppHandle) -> Result<WorkerProbe, String> {
    let (exe, args, cwd) = paths::worker_program(&app)?;
    let (worker, version) = Worker::start(&exe, args, &cwd, 0)
        .await
        .map_err(|error| format!("Worker start failed: {error:?}"))?;
    worker
        .shutdown()
        .await
        .map_err(|error| format!("Worker shutdown failed: {error:?}"))?;
    Ok(WorkerProbe { version })
}

/// Whether this PC has an NVIDIA GPU (nvidia-smi answers). Without one, a local model
/// (Ollama) runs on the CPU: slow, and it competes with recording.
#[tauri::command]
pub(crate) async fn nvidia_gpu_present() -> bool {
    super::blocking(|| gpu::snapshot().is_some())
        .await
        .unwrap_or(false)
}

#[tauri::command]
pub(crate) fn cuda_status(app: AppHandle) -> cuda::CudaStatus {
    cuda::status(&app)
}

#[tauri::command]
pub(crate) fn install_cuda(app: AppHandle) -> Result<(), String> {
    cuda::start_install(&app, paths::worker_program(&app)?, reload_engine)
}

#[tauri::command]
pub(crate) fn cancel_cuda_install(app: AppHandle) {
    install::cancel(&app, install::Which::Cuda);
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub(crate) struct ModelSetupStatus {
    installing: bool,
}

#[tauri::command]
pub(crate) fn model_setup_status(installers: State<'_, install::Installers>) -> ModelSetupStatus {
    ModelSetupStatus {
        installing: installers.model.installing(),
    }
}

/// Install a pinned model into the app's own storage: download it, or copy it from
/// `source`, a folder that already holds the same pinned files. Either way every file is
/// checked against the catalog before it is published, and nothing is overwritten.
#[tauri::command]
pub(crate) fn install_model(
    app: AppHandle,
    preset: String,
    source: Option<String>,
) -> Result<(), String> {
    let root = paths::model_roots(&app)?.managed;
    let mut arguments: Vec<std::ffi::OsString> = vec!["--model-root".into(), root.into()];
    // Only presets with a pinned catalog can be installed; the worker checks it again.
    if models::catalog(&preset).is_none() {
        return Err("この認識プリセットは導入できません".into());
    }
    arguments.extend(["--preset".into(), preset.into()]);
    if let Some(source) = source.map(|value| value.trim().to_owned()) {
        let path = PathBuf::from(&source);
        if source.is_empty() || !path.is_absolute() || !path.is_dir() {
            return Err(
                "コピー元のフォルダーが見つかりません。フォルダーの場所を確認してください".into(),
            );
        }
        arguments.extend(["--source".into(), path.into()]);
    }
    let program = paths::worker_program(&app)?;
    install::start(
        &app,
        program,
        install::Which::Model,
        arguments,
        reload_engine,
    )
}

#[tauri::command]
pub(crate) fn cancel_model_install(app: AppHandle) {
    install::cancel(&app, install::Which::Model);
}

#[tauri::command]
pub(crate) fn model_inventory(app: AppHandle) -> Result<Vec<models::ModelAvailability>, String> {
    Ok(paths::model_roots(&app)?.inventory())
}
