//! The diagnostics tab.

use crate::diagnostics::{DiagnosticsSnapshot, DiagnosticsStore};
use crate::memory::apps::{top_apps, AppMemory};
use tauri::State;

#[tauri::command]
pub(crate) fn diagnostics_snapshot(store: State<'_, DiagnosticsStore>) -> DiagnosticsSnapshot {
    store.snapshot()
}

/// The programs holding the most memory (shown, never logged).
#[tauri::command]
pub(crate) async fn memory_top_apps() -> Vec<AppMemory> {
    super::blocking(|| top_apps(5)).await.unwrap_or_default()
}
