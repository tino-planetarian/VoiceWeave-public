//! The outside services: their keys and models.

use crate::cloud::{self, Provider};
use serde::Serialize;

fn provider(name: &str) -> Result<Provider, String> {
    Provider::parse(name).ok_or_else(|| "不明なサービスです".to_owned())
}

/// Save an API key for a cloud service in the Windows Credential Manager. The key never
/// comes back to the screen; only whether one is saved.
#[tauri::command]
pub(crate) fn save_api_key(provider: String, key: String) -> Result<(), String> {
    cloud::save_key(self::provider(&provider)?, &key)
}

#[tauri::command]
pub(crate) fn delete_api_key(provider: String) -> Result<(), String> {
    cloud::delete_key(self::provider(&provider)?)
}

/// Which cloud services have a key saved.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub(crate) struct SavedKeys {
    openai: bool,
    anthropic: bool,
    groq: bool,
}

#[tauri::command]
pub(crate) fn api_key_status() -> SavedKeys {
    SavedKeys {
        openai: cloud::has_key(Provider::OpenAi),
        anthropic: cloud::has_key(Provider::Anthropic),
        groq: cloud::has_key(Provider::Groq),
    }
}

/// Chat models the account can use (this also checks the key and the connection).
#[tauri::command]
pub(crate) async fn cloud_models(provider: String) -> Result<Vec<String>, String> {
    let provider = self::provider(&provider)?;
    super::blocking(move || cloud::list_models(provider))
        .await?
        .map_err(|error| error.status().to_owned())
}
