//! The shortcut keys and the microphones, as the settings screen shows them.

use crate::audio::capture::{input_devices, InputDeviceInfo};
use crate::desktop::hotkeys::{HotkeyService, HotkeyStatus, ShortcutCapture};
use tauri::State;

#[tauri::command]
pub(crate) fn hotkey_status(hotkeys: State<'_, HotkeyService>) -> HotkeyStatus {
    hotkeys.status()
}

/// A shortcut field waits for keys: they are shown to it instead of acted on.
#[tauri::command]
pub(crate) fn capture_shortcut(capture: State<'_, ShortcutCapture>, active: bool) {
    capture.set(active);
}

/// Microphones currently present. Enumerated off the UI thread because the audio backend
/// initializes COM on the calling thread.
#[tauri::command]
pub(crate) async fn list_input_devices() -> Vec<InputDeviceInfo> {
    super::blocking(input_devices).await.unwrap_or_default()
}

/// Whether keys type a fixed text instead of recording (a development test).
#[tauri::command]
pub(crate) fn input_probe_enabled() -> bool {
    crate::app::input_probe_enabled()
}

#[tauri::command]
pub(crate) fn capture_probe_enabled() -> bool {
    crate::app::capture_enabled()
}
