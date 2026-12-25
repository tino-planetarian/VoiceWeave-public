//! The recognizer on this PC: its process and protocol (`worker`), which model is loaded
//! and how it is replaced (`engine`), the models on disk (`models`), and downloading a model
//! or the GPU runtime (`install`, `cuda`).

pub(crate) mod cuda;
pub mod engine;
pub(crate) mod install;
pub mod models;
pub mod worker;

/// The recognizer's program, its first arguments and the folder it runs in.
pub(crate) type Program = (
    std::path::PathBuf,
    &'static [&'static str],
    std::path::PathBuf,
);
