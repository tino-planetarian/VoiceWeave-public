//! The local AI on this PC, served by Ollama: asking it (`chat`), its models (`models`),
//! whether it can be used (`status`) and installing it (`install`).
//!
//! The text never leaves the PC: the endpoint must be a loopback address, checked before
//! any connection (`http`).

mod chat;
mod error;
mod http;
pub mod install;
mod models;
mod status;

pub use chat::{ask, ask_until, Kind, Partial, Request};
pub use error::OllamaError;
pub use http::loopback_endpoint;
pub use models::{installed_models, is_loaded, loaded_ram_mb, model_size_mb, unload, warm_up};
pub use status::{check, installed_cli, installed_program, start, State, Status};

pub const DEFAULT_ENDPOINT: &str = "http://127.0.0.1:11434";
