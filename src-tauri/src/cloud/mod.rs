//! The outside services, each used only when the user chose it.
//!
//! - Drafts (`chat`) by OpenAI or Anthropic, of a quality the PC's own models cannot reach.
//!   Only the text is sent, and only for recordings made with the polish or compose
//!   shortcut; the audio is not.
//! - Recognition (`speech`) by Groq, the "クラウドで認識" mode: there the recording itself is
//!   sent.
//!
//! The API keys (`keys`) are kept in the Windows Credential Manager, never in the settings
//! file or logs.

mod chat;
mod http;
mod keys;
mod speech;
mod trace;

pub use chat::{list_models, timed, Timed, ANTHROPIC_MODEL, OPENAI_MODEL};
pub(crate) use http::https;
use keys::load_key;
pub use keys::{delete_key, has_key, save_key};
pub use speech::{cloud_grace, transcribe, transcribe_deadline};
pub use trace::{CloudTrace, SendMarks, Step};

use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    OpenAi,
    Anthropic,
    /// Speech recognition only (cloud recognition mode), never drafts.
    Groq,
}

impl Provider {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "openai" => Some(Self::OpenAi),
            "anthropic" => Some(Self::Anthropic),
            "groq" => Some(Self::Groq),
            _ => None,
        }
    }

    fn host(self) -> &'static str {
        match self {
            Self::OpenAi => "api.openai.com",
            Self::Anthropic => "api.anthropic.com",
            Self::Groq => "api.groq.com",
        }
    }

    /// The name used in settings and diagnostics.
    pub fn id(self) -> &'static str {
        match self {
            Self::OpenAi => "openai",
            Self::Anthropic => "anthropic",
            Self::Groq => "groq",
        }
    }

    /// Shown in the comparison output and on screen.
    pub fn label(self) -> &'static str {
        match self {
            Self::OpenAi => "OpenAI",
            Self::Anthropic => "Anthropic",
            Self::Groq => "Groq",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum CloudError {
    /// No API key saved for this service.
    NoKey,
    /// No connection (offline, DNS, TLS or proxy failure).
    Unreachable,
    Timeout,
    /// 401/403: the key is wrong or revoked.
    Unauthorized,
    /// 429: rate limit or no credit left.
    Limited,
    /// Another HTTP error.
    Rejected,
    /// Drafts only, 404: the service no longer has the model (or not for this account).
    ModelGone,
    BadResponse,
    Empty,
    /// Recognition only: no answer yet when this PC's text was taken after the grace
    /// (not the deadline).
    Late,
}

impl CloudError {
    /// Shown on the settings screen after checking the connection.
    pub fn status(self) -> &'static str {
        match self {
            Self::NoKey => "APIキーが未登録です",
            Self::Unreachable => "接続できません（ネットワークを確認してください）",
            Self::Timeout | Self::Late => "応答が時間内に来ませんでした",
            Self::Unauthorized => "APIキーが正しくないか、無効になっています",
            Self::Limited => "利用上限に達したか、残高が足りません",
            Self::Rejected => "要求を受け付けませんでした",
            Self::ModelGone => "このAIのモデルを使えません。VoiceWeaveを新しい版に更新してください",
            Self::BadResponse | Self::Empty => "応答を読めませんでした",
        }
    }

    /// Shown briefly on screen after the faithful transcript was used instead.
    pub fn notice(self) -> &'static str {
        match self {
            Self::NoKey => "外部AIのAPIキーが未登録のため、元の文を入力しました",
            Self::Unreachable => "外部AIに接続できないため、元の文を入力しました",
            Self::Timeout | Self::Late => {
                "外部AIの応答が時間内に来なかったため、元の文を入力しました"
            }
            Self::Unauthorized => "外部AIのAPIキーが正しくないため、元の文を入力しました",
            Self::Limited => "外部AIの利用上限か残高不足のため、元の文を入力しました",
            Self::Rejected => {
                "外部AIが要求を受け付けなかったため、元の文を入力しました"
            }
            Self::ModelGone => {
                "外部AIのモデルを使えないため、元の文を入力しました。VoiceWeaveを新しい版に更新してください"
            }
            Self::BadResponse | Self::Empty => {
                "外部AIの応答を読めなかったため、元の文を入力しました"
            }
        }
    }

    /// Shown when cloud recognition failed and the PC recognizes the recording instead.
    pub fn transcribe_notice(self) -> &'static str {
        match self {
            Self::NoKey => "GroqのAPIキーが未登録のため、このPCで認識しました",
            Self::Unreachable => "クラウドに接続できないため、このPCで認識しました",
            Self::Timeout | Self::Late => "クラウドの応答が遅いため、このPCで認識しました",
            Self::Unauthorized => "GroqのAPIキーが正しくないため、このPCで認識しました",
            Self::Limited => "Groqの利用上限に達したため、このPCで認識しました",
            Self::Empty => "クラウドでは声を聞き取れなかったため、このPCの結果を使いました",
            Self::Rejected | Self::ModelGone | Self::BadResponse => {
                "クラウドで認識できなかったため、このPCで認識しました"
            }
        }
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// One request to `provider` with its key; `content` is the body with its type. Returns
/// the status code and the answer.
fn request(
    provider: Provider,
    key: &str,
    method: &str,
    path: &str,
    content: Option<(&str, &[u8])>,
    timeout: Duration,
    trace: Option<&Mutex<CloudTrace>>,
) -> Result<(u32, Vec<u8>), CloudError> {
    let mut headers = auth_headers(provider, key);
    if let Some((kind, _)) = content {
        headers.push(("Content-Type", kind.to_owned()));
    }
    let headers: Vec<(&str, &str)> = headers.iter().map(|(n, v)| (*n, v.as_str())).collect();
    let body = content.map(|(_, body)| body);
    http::https_traced(
        provider.host(),
        method,
        path,
        &headers,
        body,
        timeout,
        trace,
    )
}

fn json(body: &[u8]) -> Result<serde_json::Value, CloudError> {
    serde_json::from_slice(body).map_err(|_| CloudError::BadResponse)
}

fn auth_headers(provider: Provider, key: &str) -> Vec<(&'static str, String)> {
    match provider {
        Provider::OpenAi | Provider::Groq => vec![("Authorization", format!("Bearer {key}"))],
        Provider::Anthropic => vec![
            ("x-api-key", key.to_owned()),
            ("anthropic-version", "2023-06-01".to_owned()),
        ],
    }
}

fn check_status(status: u32) -> Result<(), CloudError> {
    match status {
        200..=299 => Ok(()),
        401 | 403 => Err(CloudError::Unauthorized),
        429 => Err(CloudError::Limited),
        _ => Err(CloudError::Rejected),
    }
}

/// For a draft request, where 404 means the model.
fn check_draft_status(status: u32) -> Result<(), CloudError> {
    match status {
        404 => Err(CloudError::ModelGone),
        _ => check_status(status),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn providers_and_statuses_map_as_expected() {
        assert_eq!(Provider::parse("openai"), Some(Provider::OpenAi));
        assert_eq!(Provider::parse("anthropic"), Some(Provider::Anthropic));
        assert_eq!(Provider::parse("local"), None);
        assert_eq!(check_status(200), Ok(()));
        assert_eq!(check_status(401), Err(CloudError::Unauthorized));
        assert_eq!(check_status(429), Err(CloudError::Limited));
        // Recognition tries its next model after a 404; a draft tells the user to update.
        assert_eq!(check_status(404), Err(CloudError::Rejected));
        assert_eq!(check_draft_status(404), Err(CloudError::ModelGone));
        assert_eq!(check_draft_status(500), Err(CloudError::Rejected));
        assert_eq!(check_draft_status(200), Ok(()));
    }

    /// Network check without a key: both services must answer over HTTPS with "not
    /// authorized". Run with `cargo test https_reaches -- --ignored`.
    #[test]
    #[ignore = "needs the internet"]
    fn https_reaches_the_services_without_a_key() {
        for provider in [Provider::OpenAi, Provider::Anthropic] {
            let (status, _) = https(
                provider.host(),
                "GET",
                "/v1/models",
                &[],
                None,
                Duration::from_secs(20),
            )
            .expect("an HTTPS answer");
            assert_eq!(
                check_status(status),
                Err(CloudError::Unauthorized),
                "{provider:?}"
            );
        }
    }
}
