//! VoiceWeave: Japanese voice input for Windows.
//!
//! `app` puts everything together, and `pipeline` takes a recording from the key press to
//! the typed text. The other modules are the parts these two use; no part calls back into
//! them. The design is in `docs/ARCHITECTURE.md`.
//!
//! A module is `pub` only where a program in `examples/` needs it: the compiler then finds
//! code nothing uses in the others.

mod app;
mod pipeline;

// The parts of a recording, in the order they are used.
pub mod audio;
pub mod desktop;
pub mod polish;
pub mod punctuation;
pub mod recognizer;
pub mod text;

// The AIs outside this program: Ollama on this PC, and the services the user chose.
pub mod cloud;
pub mod ollama;

// What the app keeps, and what it watches.
mod diagnostics;
mod memory;
mod migration;
mod paths;
pub mod settings;
mod update;

// Small helpers.
mod clock;
mod gpu;
mod job;

pub use app::run;
