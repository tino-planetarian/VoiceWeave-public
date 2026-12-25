//! What the settings window can ask for (`invoke` in the UI), by subject. Each command only
//! passes the request on: the work is done by the part it names. The list Tauri is given is
//! in `app::run`; `scripts/test-commands.cjs` checks it against the UI's calls.

pub(super) mod about;
pub(super) mod cloud;
pub(super) mod diagnostics;
pub(super) mod engine;
pub(super) mod keys;
pub(super) mod local_ai;
pub(super) mod settings;
pub(super) mod words;

/// Runs blocking work off the window's thread.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|_| "確認を完了できませんでした".to_owned())
}
