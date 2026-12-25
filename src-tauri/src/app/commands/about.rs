//! This version, the newest one, and the pages opened in the browser.

use crate::update;
use tauri::AppHandle;

/// The user manual (GitHub Pages of the public repository).
const MANUAL_URL: &str = "https://tino-planetarian.github.io/VoiceWeave-public/";

/// Opens a page in the default browser. The address is always one of this app's own, never
/// taken from the screen.
fn open_page(address: &str) -> Result<(), String> {
    std::process::Command::new("explorer.exe")
        .arg(address)
        .spawn()
        .map(|_| ())
        .map_err(|_| "ブラウザーを開けませんでした".to_owned())
}

#[tauri::command]
pub(crate) fn open_manual() -> Result<(), String> {
    open_page(MANUAL_URL)
}

/// This version, and the published one when it is newer (from the last daily check).
#[tauri::command]
pub(crate) fn update_status(app: AppHandle) -> update::UpdateStatus {
    update::status(&app)
}

/// Opens the page with the newest installer.
#[tauri::command]
pub(crate) fn open_download_page() -> Result<(), String> {
    open_page(update::DOWNLOAD_URL)
}

/// Development builds expose test-only choices (the tiny validation model).
#[tauri::command]
pub(crate) fn development_build() -> bool {
    cfg!(debug_assertions)
}
