//! Drafts by an outside model (OpenAI or Anthropic).

use super::{check_draft_status, check_status, json, load_key, request, CloudError, Provider};
use serde_json::Value;
use std::time::{Duration, Instant};

/// The drafting models. The user does not choose one (user decision, 2026-12-21): a model
/// comes with the request options that suit it (see `complete`), so only models tried here
/// for quality, speed and cost are used, and a new one arrives with a new version of the
/// app. When changing one: compare with scripts/eval/polish-compare.py, check the options,
/// and update src/settings/polish: the names in CloudServices.tsx (a test compares them)
/// and the price in PolishTab.tsx.
pub const OPENAI_MODEL: &str = "gpt-6-luna";
pub const ANTHROPIC_MODEL: &str = "claude-haiku-5-5";

/// How much Claude Haiku 5.5 thinks before answering: "low" is its lightest level
/// (GPT-6 Luna is sent "none", which Haiku does not offer).
const EFFORT: &str = "low";

/// Model names the account can use, for the settings screen (also checks the key).
pub fn list_models(provider: Provider) -> Result<Vec<String>, CloudError> {
    let key = load_key(provider).ok_or(CloudError::NoKey)?;
    let path = match provider {
        Provider::Groq => "/openai/v1/models",
        _ => "/v1/models?limit=1000",
    };
    let timeout = Duration::from_secs(15);
    let (status, body) = request(provider, &key, "GET", path, None, timeout, None)?;
    check_status(status)?;
    let value = json(&body)?;
    let mut names: Vec<String> = value["data"]
        .as_array()
        .ok_or(CloudError::BadResponse)?
        .iter()
        .filter_map(|model| model["id"].as_str().map(str::to_owned))
        .filter(|id| match provider {
            // Only chat models; leave out speech, image, embedding and moderation models.
            Provider::OpenAi => {
                id.starts_with("gpt-")
                    && !["audio", "realtime", "image", "transcribe", "tts", "search"]
                        .iter()
                        .any(|word| id.contains(word))
            }
            Provider::Anthropic => id.starts_with("claude-"),
            Provider::Groq => id.starts_with("whisper"),
        })
        .collect();
    names.sort();
    names.dedup();
    Ok(names)
}

/// Ask a cloud model for a draft: `system` holds the instructions, `user` the request
/// with the transcript. Blocking; run off the async runtime.
pub fn complete(
    provider: Provider,
    model: &str,
    system: &str,
    user: &str,
    timeout: Duration,
) -> Result<String, CloudError> {
    let (path, body) = match provider {
        Provider::Groq => return Err(CloudError::Rejected),
        Provider::OpenAi => (
            "/v1/chat/completions",
            serde_json::json!({
                "model": model,
                "messages": [
                    {"role": "system", "content": system},
                    {"role": "user", "content": user},
                ],
                // Rewriting needs no reasoning: at "low" GPT-6 Luna still took 15–29 s
                // for a long recording (Claude Haiku 5.5 about 3–5 s), 2026-10-10.
                "reasoning_effort": "none",
            }),
        ),
        Provider::Anthropic => (
            "/v1/messages",
            serde_json::json!({
                "model": model,
                "max_tokens": 4096,
                "system": system,
                "messages": [{"role": "user", "content": user}],
                // The lightest level Haiku offers (default: medium).
                "output_config": {"effort": EFFORT},
                // No thinking: even at "low", Haiku 5.5 thought for 3,300–3,800 tokens on a
                // long transcript with many mishearings, took 13–18 s and twice ran out of
                // max_tokens before the text (2026-10-13, scripts/eval/polish-compare.py).
                // Without it: about 3 s, no failures, term fixes about the same.
                "thinking": {"type": "disabled"},
            }),
        ),
    };
    let key = load_key(provider).ok_or(CloudError::NoKey)?;
    let body = body.to_string();
    let content = Some(("application/json", body.as_bytes()));
    let (status, response) = request(provider, &key, "POST", path, content, timeout, None)?;
    check_draft_status(status)?;
    completion_text(provider, &json(&response)?)
}

/// The answer's text. Only an answer that says it ended normally is used: one cut off at
/// the output limit, stopped by a filter, or with no or an unknown reason is refused (as an
/// unreadable response). Used as it is, a draft missing its end would be typed as if it
/// were whole (review 2026-12-09, R-15).
fn completion_text(provider: Provider, value: &Value) -> Result<String, CloudError> {
    let finished = match provider {
        Provider::OpenAi | Provider::Groq => value["choices"][0]["finish_reason"] == "stop",
        Provider::Anthropic => matches!(
            value["stop_reason"].as_str(),
            Some("end_turn" | "stop_sequence")
        ),
    };
    if !finished {
        return Err(CloudError::BadResponse);
    }
    let text = match provider {
        Provider::OpenAi | Provider::Groq => value["choices"][0]["message"]["content"]
            .as_str()
            .map(str::to_owned),
        Provider::Anthropic => value["content"].as_array().map(|blocks| {
            blocks
                .iter()
                .filter(|block| block["type"] == "text")
                .filter_map(|block| block["text"].as_str())
                .collect::<String>()
        }),
    }
    .ok_or(CloudError::BadResponse)?;
    let text = text.trim().to_owned();
    if text.is_empty() {
        Err(CloudError::Empty)
    } else {
        Ok(text)
    }
}

/// A draft from one service with the time it took, for the comparison output.
pub struct Timed {
    pub provider: Provider,
    pub model: String,
    pub seconds: f64,
    pub result: Result<String, CloudError>,
}

pub fn timed(
    provider: Provider,
    model: &str,
    system: &str,
    user: &str,
    timeout: Duration,
) -> Timed {
    let started = Instant::now();
    let result = complete(provider, model, system, user, timeout);
    Timed {
        provider,
        model: model.to_owned(),
        seconds: started.elapsed().as_secs_f64(),
        result,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_cut_off_at_the_output_limit_is_not_used() {
        let whole = serde_json::json!({
            "choices": [{"message": {"content": " 明日は四時です。 "}, "finish_reason": "stop"}]
        });
        assert_eq!(
            completion_text(Provider::OpenAi, &whole).as_deref(),
            Ok("明日は四時です。")
        );
        let cut = serde_json::json!({
            "choices": [{"message": {"content": "明日は四時"}, "finish_reason": "length"}]
        });
        assert_eq!(
            completion_text(Provider::OpenAi, &cut),
            Err(CloudError::BadResponse)
        );
        let whole = serde_json::json!({
            "content": [{"type": "text", "text": "明日は四時です。"}], "stop_reason": "end_turn"
        });
        assert_eq!(
            completion_text(Provider::Anthropic, &whole).as_deref(),
            Ok("明日は四時です。")
        );
        let cut = serde_json::json!({
            "content": [{"type": "text", "text": "明日は"}], "stop_reason": "max_tokens"
        });
        assert_eq!(
            completion_text(Provider::Anthropic, &cut),
            Err(CloudError::BadResponse)
        );
        // No reason, or one not known to mean a whole answer: not used (R-15).
        for odd in [
            serde_json::json!({"choices": [{"message": {"content": "明日は"}}]}),
            serde_json::json!({"choices": [{"message": {"content": "明日は"}, "finish_reason": "content_filter"}]}),
        ] {
            assert_eq!(
                completion_text(Provider::OpenAi, &odd),
                Err(CloudError::BadResponse)
            );
        }
        let missing = serde_json::json!({"content": [{"type": "text", "text": "明日は"}]});
        assert_eq!(
            completion_text(Provider::Anthropic, &missing),
            Err(CloudError::BadResponse)
        );
        let empty = serde_json::json!({"content": [], "stop_reason": "end_turn"});
        assert_eq!(
            completion_text(Provider::Anthropic, &empty),
            Err(CloudError::Empty)
        );
    }

    /// The screen names the models that are really used.
    #[test]
    fn the_settings_screen_names_the_models_in_use() {
        let screen = include_str!("../../../src/settings/polish/CloudServices.tsx");
        for model in [OPENAI_MODEL, ANTHROPIC_MODEL] {
            assert!(screen.contains(&format!("model: \"{model}\"")), "{model}");
        }
    }
}
