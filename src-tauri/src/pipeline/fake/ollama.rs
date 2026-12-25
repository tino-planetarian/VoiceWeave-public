//! A stand-in for Ollama on this PC: it answers the chat requests from a script, lists the
//! models as loaded once they are asked for, and keeps what it was asked.

use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The answer to one chat request.
pub(crate) enum Reply {
    Text(String),
    /// The same after a wait (a model that is slow to answer).
    Slow(Duration, String),
    /// An error, as for a model that is not installed.
    Refused,
}

#[derive(Default)]
struct State {
    replies: Mutex<VecDeque<Reply>>,
    chats: Mutex<Vec<Value>>,
    paths: Mutex<Vec<String>>,
    loaded: Mutex<Vec<String>>,
    ended: AtomicBool,
}

pub(crate) struct FakeOllama {
    address: SocketAddr,
    state: Arc<State>,
}

impl FakeOllama {
    pub(crate) fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
        let address = listener.local_addr().expect("its address");
        let state = Arc::new(State::default());
        let shared = state.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                if shared.ended.load(Ordering::Acquire) {
                    return;
                }
                let Ok(stream) = stream else { continue };
                let shared = shared.clone();
                std::thread::spawn(move || shared.answer(stream));
            }
        });
        Self { address, state }
    }

    pub(crate) fn endpoint(&self) -> String {
        format!("http://{}", self.address)
    }

    /// The next chat requests get these answers, in order; one without an answer is
    /// refused.
    pub(crate) fn replies(&self, replies: impl IntoIterator<Item = Reply>) {
        self.state
            .replies
            .lock()
            .expect("fake replies")
            .extend(replies);
    }

    pub(crate) fn says(&self, text: &str) {
        self.replies([Reply::Text(text.to_owned())]);
    }

    /// The chat requests so far, as sent.
    pub(crate) fn chats(&self) -> Vec<Value> {
        self.state.chats.lock().expect("fake chats").clone()
    }

    /// Every request so far, by its path.
    pub(crate) fn requests(&self) -> Vec<String> {
        self.state.paths.lock().expect("fake requests").clone()
    }

    /// Takes every model off, as Ollama does after a while.
    pub(crate) fn forget_models(&self) {
        self.state.loaded.lock().expect("fake models").clear();
    }

    pub(crate) fn loaded(&self) -> Vec<String> {
        self.state.loaded.lock().expect("fake models").clone()
    }
}

impl Drop for FakeOllama {
    fn drop(&mut self) {
        self.state.ended.store(true, Ordering::Release);
        let _ = TcpStream::connect(self.address);
    }
}

impl State {
    fn answer(&self, mut stream: TcpStream) {
        let Some((path, body)) = read_request(&mut stream) else {
            return;
        };
        self.paths.lock().expect("fake requests").push(path.clone());
        let model = body["model"].as_str().unwrap_or_default().to_owned();
        let answer = match path.as_str() {
            "/api/ps" | "/api/tags" => {
                let models: Vec<Value> = self
                    .loaded
                    .lock()
                    .expect("fake models")
                    .iter()
                    .map(
                        |name| json!({"name": name, "size": 3_u64 << 30, "size_vram": 3_u64 << 30}),
                    )
                    .collect();
                Some(json!({ "models": models }).to_string())
            }
            "/api/generate" => {
                let mut loaded = self.loaded.lock().expect("fake models");
                loaded.retain(|name| *name != model);
                if body["keep_alive"] != json!(0) {
                    loaded.push(model);
                }
                Some(json!({"done": true}).to_string())
            }
            "/api/chat" => {
                let streamed = body["stream"] == json!(true);
                self.chats.lock().expect("fake chats").push(body);
                let reply = self.replies.lock().expect("fake replies").pop_front();
                let text = match reply {
                    Some(Reply::Text(text)) => Some(text),
                    Some(Reply::Slow(wait, text)) => {
                        std::thread::sleep(wait);
                        Some(text)
                    }
                    Some(Reply::Refused) | None => None,
                };
                text.map(|text| {
                    if streamed {
                        format!(
                            "{}\n{}\n",
                            json!({"message": {"content": text}, "done": false}),
                            json!({"message": {"content": ""}, "done": true})
                        )
                    } else {
                        json!({"message": {"content": text}, "done": true}).to_string()
                    }
                })
            }
            _ => None,
        };
        let (status, body) = match answer {
            Some(body) => ("200 OK", body),
            None => ("500 Internal Server Error", String::new()),
        };
        let _ = write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
    }
}

/// The path and the JSON body of one HTTP request (Null without one).
fn read_request(stream: &mut TcpStream) -> Option<(String, Value)> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut request = Vec::new();
    let mut buffer = [0_u8; 4096];
    loop {
        let read = stream.read(&mut buffer).ok().filter(|read| *read > 0)?;
        request.extend_from_slice(&buffer[..read]);
        let Some(split) = request.windows(4).position(|window| window == b"\r\n\r\n") else {
            continue;
        };
        let head = String::from_utf8_lossy(&request[..split]).into_owned();
        let length = head
            .lines()
            .find_map(|line| line.strip_prefix("Content-Length: "))
            .and_then(|length| length.trim().parse::<usize>().ok())
            .unwrap_or(0);
        if request.len() < split + 4 + length {
            continue;
        }
        let path = head.split_whitespace().nth(1)?.to_owned();
        let body = serde_json::from_slice(&request[split + 4..]).unwrap_or(Value::Null);
        return Some((path, body));
    }
}
