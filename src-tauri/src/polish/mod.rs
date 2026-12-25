//! Polishing mode: turn the faithful transcript into an email-style draft, or write the
//! text a spoken request asks for (compose mode). Design: docs/POLISH_MODE_DESIGN.md.
//!
//! `request` and `answer` serve the local model (`polish`, through Ollama) and the outside
//! ones (`cloud`) alike. Small local models sometimes change meaning, so the result is a
//! draft and the faithful transcript is kept next to it by default.

mod answer;
mod request;

pub use answer::{cleanup, compose};
pub use request::{system_prompt_for, user_message, Context};

use crate::ollama::{self, Kind, OllamaError, Request};
use std::time::Duration;

/// qwen2.5:7b changed meaning less often than gemma3:4b in the user's test (2026-10-06).
pub const DEFAULT_MODEL: &str = "qwen2.5:7b";
/// Long enough for a first use that still has to load the model from disk.
pub const POLISH_TIMEOUT: Duration = Duration::from_secs(90);

/// Time allowed for a draft of `text`: 90 seconds, plus a second for every 10
/// characters past 300, up to 5 minutes. A 14B model on this PC takes about 8 seconds
/// per 100 characters, and a long recording timed out at 90 seconds (2026-10-09).
pub fn polish_timeout(text: &str) -> Duration {
    let extra = (text.chars().count().saturating_sub(300) / 10) as u64;
    (POLISH_TIMEOUT + Duration::from_secs(extra)).min(Duration::from_secs(300))
}

/// How a polishing attempt ended, for the diagnostics screen (no text).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum PolishResult {
    Drafted,
    Cancelled,
    NotLocal,
    Unreachable,
    Timeout,
    Rejected,
    BadResponse,
    Empty,
    Changed,
}

impl From<OllamaError> for PolishResult {
    fn from(error: OllamaError) -> Self {
        match error {
            OllamaError::NotLocal => Self::NotLocal,
            OllamaError::Unreachable => Self::Unreachable,
            OllamaError::Timeout => Self::Timeout,
            OllamaError::Rejected => Self::Rejected,
            OllamaError::BadResponse => Self::BadResponse,
            OllamaError::Empty => Self::Empty,
            OllamaError::Changed => Self::Changed,
        }
    }
}

/// Ask the local model for a draft. Blocking; run off the async runtime.
pub fn polish(
    endpoint: &str,
    model: &str,
    text: &str,
    context: &Context,
    timeout: Duration,
) -> Result<String, OllamaError> {
    let request = Request {
        model,
        system: system_prompt_for(context),
        user: &user_message(text, context),
        kind: Kind::Writing,
    };
    let draft = cleanup(&ollama::ask(endpoint, &request, timeout)?);
    if draft.is_empty() {
        return Err(OllamaError::Empty);
    }
    Ok(draft)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn the_time_limit_grows_with_the_text() {
        assert_eq!(polish_timeout("あ"), POLISH_TIMEOUT);
        assert_eq!(polish_timeout(&"あ".repeat(1300)), Duration::from_secs(190));
        assert_eq!(
            polish_timeout(&"あ".repeat(10_000)),
            Duration::from_secs(300)
        );
    }

    #[test]
    fn a_local_server_answer_becomes_a_cleaned_draft() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0u8; 8192];
            let read = stream.read(&mut request).unwrap();
            let request = String::from_utf8_lossy(&request[..read]).into_owned();
            let body =
                r#"{"message":{"role":"assistant","content":"件名：連絡\n明日は四時からです。"}}"#;
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
            request
        });
        let draft = polish(
            &format!("http://127.0.0.1:{port}"),
            "test:1b",
            "あしたはよじから",
            &Context::default(),
            Duration::from_secs(5),
        );
        assert_eq!(draft.as_deref(), Ok("明日は四時からです。"));
        let request = server.join().unwrap();
        assert!(request.starts_with("POST /api/chat HTTP/1.1"));
        assert!(request.contains("\"model\":\"test:1b\""));
    }

    #[test]
    fn a_local_draft_cut_off_at_the_length_limit_is_refused() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0u8; 8192];
            let _ = stream.read(&mut request).unwrap();
            let body = r#"{"message":{"role":"assistant","content":"明日は四時から"},"done_reason":"length"}"#;
            write!(
                stream,
                "HTTP/1.1 200 OK
Content-Length: {}

{body}",
                body.len()
            )
            .unwrap();
        });
        let draft = polish(
            &format!("http://127.0.0.1:{port}"),
            "test:1b",
            "あしたはよじから",
            &Context::default(),
            Duration::from_secs(5),
        );
        server.join().unwrap();
        assert_eq!(draft, Err(OllamaError::BadResponse));
    }

    #[test]
    fn a_closed_port_is_reported_as_unreachable() {
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        // The listener is dropped, so nothing answers on this port.
        assert_eq!(
            polish(
                &format!("http://127.0.0.1:{port}"),
                "m",
                "t",
                &Context::default(),
                Duration::from_secs(1)
            ),
            Err(OllamaError::Unreachable)
        );
    }
}
