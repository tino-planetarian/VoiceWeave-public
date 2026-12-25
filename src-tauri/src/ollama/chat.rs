//! Asking a model: one instruction and one text, answered whole or as far as time allows.

use super::{http, OllamaError};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

/// How long Ollama keeps a model loaded after its last use. A loaded model holds about
/// 5 GB of the PC's memory; with 30 minutes it stayed while the PC ran short and the
/// recognizer was paged out (2026-10-11). The punctuation model is loaded again right
/// after the recognizer is ready and at each recording start.
pub(super) const KEEP_ALIVE: &str = "10m";

/// The local model's usual context. A larger one takes more memory and reloads the model,
/// so it is used only for a request that would not fit.
const CONTEXT_TOKENS: usize = 2048;
const MAX_CONTEXT_TOKENS: usize = 8192;

pub struct Request<'a> {
    pub model: &'a str,
    /// The instructions.
    pub system: &'a str,
    pub user: &'a str,
    pub kind: Kind,
}

pub enum Kind {
    /// A text to write, with room for a long request.
    Writing,
    /// A judgement, not a matter of taste (temperature 0), of at most this many tokens: a
    /// longer answer is a runaway. The context size is the usual one, so the loaded model
    /// is not reloaded.
    Exact {
        max_tokens: usize,
        /// The JSON schema the answer must follow.
        format: Option<Value>,
    },
}

impl Request<'_> {
    fn body(&self, stream: bool) -> String {
        let mut options = model_options();
        let mut body = json!({
            "model": self.model,
            "messages": [
                {"role": "system", "content": self.system},
                {"role": "user", "content": self.user},
            ],
            "stream": stream,
            "think": false,
            "keep_alive": KEEP_ALIVE,
        });
        match &self.kind {
            Kind::Writing => {
                let request = self.system.chars().count() + self.user.chars().count();
                options["num_ctx"] = context_tokens(request).into();
            }
            Kind::Exact { max_tokens, format } => {
                options["num_predict"] = json!(max_tokens);
                options["temperature"] = json!(0);
                if let Some(format) = format {
                    body["format"] = format.clone();
                }
            }
        }
        body["options"] = options;
        body.to_string()
    }
}

/// The options every request shares: a different context size makes Ollama reload the
/// model.
pub(super) fn model_options() -> Value {
    json!({"temperature": 0.2, "num_ctx": CONTEXT_TOKENS, "num_thread": model_threads()})
}

/// A context that holds the request and an answer of about the same length. Japanese runs
/// at about one token per character or less, so characters are a safe estimate. A compose
/// request with a long reference (up to 6,000 characters) did not fit in 2048 tokens: its
/// start was dropped (review 2026-12, G-11).
fn context_tokens(request_chars: usize) -> usize {
    let wanted = request_chars * 2 + 512;
    let mut tokens = CONTEXT_TOKENS;
    while tokens < wanted && tokens < MAX_CONTEXT_TOKENS {
        tokens *= 2;
    }
    tokens
}

/// CPU threads a local model may use: the physical cores minus two (logical processors
/// are counted as two per core), so the audio capture keeps running smoothly.
fn model_threads() -> usize {
    let logical = std::thread::available_parallelism().map_or(4, usize::from);
    (logical / 2).saturating_sub(2).max(2)
}

/// The whole answer. Blocking; run off the async runtime.
pub fn ask(endpoint: &str, request: &Request, timeout: Duration) -> Result<String, OllamaError> {
    let body = http::exchange(endpoint, "POST", "/api/chat", &request.body(false), timeout)?;
    let value: Value = serde_json::from_slice(&body).map_err(|_| OllamaError::BadResponse)?;
    // Cut off at the length limit: typed as it is, a draft would end mid-sentence
    // (review 2026-12, G-11; the outside services were already checked). Any reason but a
    // normal stop, or an answer not marked done, is refused too (2026-12-09, R-15); an
    // older Ollama that gives no reason at all is still read.
    let reason = value["done_reason"].as_str();
    if value["done"] == false || reason.is_some_and(|reason| reason != "stop") {
        return Err(OllamaError::BadResponse);
    }
    let content = value["message"]["content"].as_str();
    Ok(content.ok_or(OllamaError::BadResponse)?.to_owned())
}

/// What arrived of an answer by its deadline.
#[derive(Debug, Default)]
pub struct Partial {
    pub content: String,
    /// The model finished its answer.
    pub done: bool,
    /// The time Ollama spent loading the model for it (known when done).
    pub load_ms: Option<u64>,
}

/// The answer as far as it came by `deadline`, or until `abandoned()`. Blocking.
pub fn ask_until(
    endpoint: &str,
    request: &Request,
    deadline: Instant,
    abandoned: &dyn Fn() -> bool,
) -> Result<Partial, OllamaError> {
    let body = request.body(true);
    let body = http::post_until(endpoint, "/api/chat", &body, deadline, abandoned)?;
    let mut answer = Partial::default();
    // Only whole lines: the last one may have been cut by the deadline.
    for line in body.split(|&b| b == b'\n') {
        let Ok(value) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        if value.get("error").is_some() {
            return Err(OllamaError::Rejected);
        }
        if let Some(piece) = value["message"]["content"].as_str() {
            answer.content.push_str(piece);
        }
        if value["done"].as_bool() == Some(true) {
            answer.done = true;
            answer.load_ms = value["load_duration"].as_u64().map(|ns| ns / 1_000_000);
        }
    }
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};

    #[test]
    fn the_local_context_grows_only_for_a_long_request() {
        assert_eq!(context_tokens(300), 2048);
        assert_eq!(context_tokens(1_500), 4096);
        // A compose request with a 6,000-character reference.
        assert_eq!(context_tokens(7_000), 8192);
        assert_eq!(context_tokens(50_000), 8192);
        assert!(model_threads() >= 2);
    }

    #[test]
    fn a_judgement_is_bounded_and_keeps_the_usual_context() {
        let request = |kind| Request {
            model: "test:1b",
            system: "指示",
            user: "本文",
            kind,
        };
        let exact = request(Kind::Exact {
            max_tokens: 40,
            format: Some(json!({"type": "object"})),
        });
        let body: Value = serde_json::from_str(&exact.body(true)).unwrap();
        assert_eq!(body["stream"], true);
        assert_eq!(body["format"]["type"], "object");
        assert_eq!(body["options"]["num_predict"], 40);
        assert_eq!(body["options"]["temperature"], 0);
        assert_eq!(body["options"]["num_ctx"], CONTEXT_TOKENS);
        let writing: Value = serde_json::from_str(&request(Kind::Writing).body(false)).unwrap();
        assert_eq!(writing["stream"], false);
        assert!(writing.get("format").is_none());
        assert!(writing["options"].get("num_predict").is_none());
        assert_eq!(writing["options"]["temperature"], 0.2);
    }

    #[test]
    fn a_streamed_answer_is_read_until_the_deadline_or_a_cancel() {
        fn serve(pause: Duration) -> (u16, std::thread::JoinHandle<()>) {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let server = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = [0u8; 8192];
                let _ = stream.read(&mut request).unwrap();
                let chunk = |stream: &mut TcpStream, line: &str| {
                    let line = format!("{line}\n");
                    let _ = write!(stream, "{:x}\r\n{line}\r\n", line.len());
                    let _ = stream.flush();
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n"
                );
                chunk(
                    &mut stream,
                    r#"{"message":{"content":"今日は"},"done":false}"#,
                );
                std::thread::sleep(pause);
                chunk(
                    &mut stream,
                    r#"{"message":{"content":"雨。"},"done":true,"load_duration":2000000}"#,
                );
                let _ = write!(stream, "0\r\n\r\n");
            });
            (port, server)
        }
        let ask = |port: u16, deadline, abandoned: &dyn Fn() -> bool| {
            let request = Request {
                model: "test:1b",
                system: "",
                user: "",
                kind: Kind::Writing,
            };
            ask_until(
                &format!("http://127.0.0.1:{port}"),
                &request,
                deadline,
                abandoned,
            )
            .unwrap()
        };
        // In time: the whole answer.
        let (port, server) = serve(Duration::from_millis(10));
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let streamed = ask(port, deadline, &|| false);
        assert_eq!(
            (streamed.content.as_str(), streamed.done, streamed.load_ms),
            ("今日は雨。", true, Some(2))
        );
        server.join().unwrap();
        // The deadline comes first: what arrived, at the deadline (review 2026-12-14, C4-06).
        let (port, server) = serve(Duration::from_millis(1500));
        let started = std::time::Instant::now();
        let streamed = ask(port, started + Duration::from_millis(400), &|| false);
        assert!(started.elapsed() < Duration::from_millis(1000));
        assert_eq!(
            (streamed.content.as_str(), streamed.done),
            ("今日は", false)
        );
        server.join().unwrap();
        // Esc: stops reading at once, long before the deadline (A4-05).
        let (port, server) = serve(Duration::from_millis(1500));
        let started = std::time::Instant::now();
        let cancel_at = started + Duration::from_millis(200);
        let streamed = ask(port, started + Duration::from_secs(10), &|| {
            std::time::Instant::now() >= cancel_at
        });
        assert!(started.elapsed() < Duration::from_millis(1000));
        assert!(!streamed.done);
        server.join().unwrap();
    }
}
