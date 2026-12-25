//! The models Ollama has: loading and unloading one, and what it takes.

use super::chat::{model_options, KEEP_ALIVE};
use super::{http, OllamaError};
use serde_json::{json, Value};
use std::time::Duration;

/// Long enough for a first use that still has to load the model from disk.
const LOAD_TIMEOUT: Duration = Duration::from_secs(90);

/// Load the model while the user is still speaking, so the draft comes back quickly.
pub fn warm_up(endpoint: &str, model: &str) -> Result<(), OllamaError> {
    // Same options as the chat request: a different context size makes Ollama reload.
    let body = json!({"model": model, "keep_alive": KEEP_ALIVE, "options": model_options()});
    generate(endpoint, &body, LOAD_TIMEOUT)
}

/// Take a model off the GPU now (Ollama keeps it loaded for `KEEP_ALIVE` otherwise).
pub fn unload(endpoint: &str, model: &str) -> Result<(), OllamaError> {
    let body = json!({"model": model, "keep_alive": 0});
    generate(endpoint, &body, Duration::from_secs(15))
}

fn generate(endpoint: &str, body: &Value, timeout: Duration) -> Result<(), OllamaError> {
    let body = body.to_string();
    http::exchange(endpoint, "POST", "/api/generate", &body, timeout).map(drop)
}

fn get(endpoint: &str, path: &str, timeout: Duration) -> Result<Value, OllamaError> {
    let body = http::exchange(endpoint, "GET", path, "", timeout)?;
    serde_json::from_slice(&body).map_err(|_| OllamaError::BadResponse)
}

/// `model`'s entry in an /api/tags or /api/ps answer ("gemma3" is listed as
/// "gemma3:latest").
fn listed<'a>(answer: &'a Value, model: &str) -> Option<&'a Value> {
    let latest = format!("{model}:latest");
    answer["models"].as_array()?.iter().find(|entry| {
        let name = entry["name"].as_str().or_else(|| entry["model"].as_str());
        name.is_some_and(|name| name == model || name == latest)
    })
}

/// The size in MB that Ollama lists for `model`. None when it is not listed.
fn listed_size_mb(answer: &Value, model: &str) -> Option<u64> {
    Some(listed(answer, model)?["size"].as_u64()? / (1024 * 1024))
}

/// The part of a loaded model in the PC's memory (RAM), in MB: its size less what sits in
/// the GPU's memory. None when it is not listed.
fn listed_ram_mb(answer: &Value, model: &str) -> Option<u64> {
    let entry = listed(answer, model)?;
    let vram = entry["size_vram"].as_u64().unwrap_or(0);
    Some(entry["size"].as_u64()?.saturating_sub(vram) / (1024 * 1024))
}

/// Whether `model` is loaded now (Ollama's /api/ps): Some(Some(MB of it in the PC's
/// memory)) when loaded, Some(None) when not, None when Ollama did not answer within
/// `timeout`.
pub fn loaded_ram_mb(endpoint: &str, model: &str, timeout: Duration) -> Option<Option<u64>> {
    let answer = get(endpoint, "/api/ps", timeout).ok()?;
    answer.get("models")?;
    Some(listed_ram_mb(&answer, model))
}

/// Whether `model` is loaded now: Some(true/false), or None when Ollama did not answer.
pub fn is_loaded(endpoint: &str, model: &str, timeout: Duration) -> Option<bool> {
    loaded_ram_mb(endpoint, model, timeout).map(|ram| ram.is_some())
}

/// The size of `model` on disk in MB (Ollama's /api/tags), about what it takes in memory
/// when loaded. None when Ollama did not answer within `timeout` or does not have it.
pub fn model_size_mb(endpoint: &str, model: &str, timeout: Duration) -> Option<u64> {
    listed_size_mb(&get(endpoint, "/api/tags", timeout).ok()?, model)
}

/// Model names Ollama has downloaded, sorted, waiting up to `timeout` for the answer: a
/// just-started Ollama accepts the connection but stays silent for about ten seconds while
/// it looks at the GPU.
pub fn installed_models(endpoint: &str, timeout: Duration) -> Result<Vec<String>, OllamaError> {
    let answer = get(endpoint, "/api/tags", timeout)?;
    let mut names: Vec<String> = answer["models"]
        .as_array()
        .ok_or(OllamaError::BadResponse)?
        .iter()
        .filter_map(|model| model["name"].as_str().map(str::to_owned))
        .collect();
    names.sort();
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_model_size_is_read_from_the_list_by_its_name_or_latest() {
        let tags = json!({"models": [
            {"name": "qwen2.5:7b", "size": 4_683_087_332_u64},
            {"name": "gemma3:latest", "size": 3_338_801_804_u64},
        ]});
        assert_eq!(listed_size_mb(&tags, "qwen2.5:7b"), Some(4466));
        assert_eq!(listed_size_mb(&tags, "gemma3"), Some(3184));
        assert_eq!(listed_size_mb(&tags, "gemma3:4b"), None);
        let ps = json!({"models": [
            {"name": "gemma3:4b", "model": "gemma3:4b", "size": 4_200_000_000_u64},
        ]});
        assert_eq!(listed_size_mb(&ps, "gemma3:4b"), Some(4005));
        let none = json!({"models": []});
        assert_eq!(listed_size_mb(&none, "gemma3:4b"), None);
        assert_eq!(listed_size_mb(&json!({}), "gemma3:4b"), None);
        // Loaded: the part outside the GPU's memory is what the PC's memory holds
        // (review 2026-12-17, A5-03).
        assert_eq!(listed_ram_mb(&ps, "gemma3:4b"), Some(4005));
        let on_gpu = json!({"models": [
            {"name": "gemma3:4b", "size": 4_200_000_000_u64, "size_vram": 3_990_000_000_u64},
        ]});
        assert_eq!(listed_ram_mb(&on_gpu, "gemma3:4b"), Some(200));
        assert_eq!(listed_ram_mb(&none, "gemma3:4b"), None);
    }
}
