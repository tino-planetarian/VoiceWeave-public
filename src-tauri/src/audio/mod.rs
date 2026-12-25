//! The microphone: a stream (`capture`), the thread that owns one recording (`recording`),
//! and how loud it was (`levels`).

pub mod capture;
pub(crate) mod levels;
pub mod recording;
