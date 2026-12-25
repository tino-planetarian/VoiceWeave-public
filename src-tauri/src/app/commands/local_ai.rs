//! Ollama on this PC: its state, its models, and setting it up.

use crate::ollama::{self, install, Status};
use std::time::Duration;
use tauri::AppHandle;

/// Models Ollama has downloaded, or why it cannot be reached.
#[tauri::command]
pub(crate) async fn polish_models(endpoint: String) -> Result<Vec<String>, String> {
    super::blocking(move || ollama::installed_models(&endpoint, Duration::from_secs(5)))
        .await?
        .map_err(|error| error.status().to_owned())
}

/// Whether Ollama can be used, told apart as answering / slow / installed but not running
/// / not installed (retried a few times, so a start-up moment is not taken for "missing").
#[tauri::command]
pub(crate) async fn ollama_status(endpoint: String) -> Result<Status, String> {
    super::blocking(move || ollama::check(&endpoint))
        .await?
        .map_err(|error| error.status().to_owned())
}

/// Start the installed Ollama (its own tray app, as at sign-in).
#[tauri::command]
pub(crate) async fn ollama_start() -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(ollama::start)
        .await
        .map_err(|_| "起動を完了できませんでした".to_owned())?
        .map_err(str::to_owned)
}

/// Download Ollama's installer from the official site, check its signature and start it
/// (progress arrives as "ollama_install" events). Only on the user's click.
#[tauri::command]
pub(crate) fn ollama_install_start(app: AppHandle) -> Result<(), String> {
    install::start_install(&app).map_err(str::to_owned)
}

#[tauri::command]
pub(crate) fn ollama_install_cancel() {
    install::cancel_install();
}

/// Download a model with the installed (and running) Ollama ("ollama_pull" events).
#[tauri::command]
pub(crate) fn ollama_pull_start(app: AppHandle, model: String) -> Result<(), String> {
    install::start_pull(&app, &model).map_err(str::to_owned)
}

#[tauri::command]
pub(crate) fn ollama_pull_cancel() {
    install::cancel_pull();
}
