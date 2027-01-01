//! Bounded diagnostics, in memory; a few recent errors and slow recordings (numbers and
//! fixed codes only) are also kept in a small file across restarts. This boundary
//! accepts no speech, paths, window metadata, dictionary entries, or arbitrary error
//! messages.
//!
//! `metrics` measures a recording into a `report` made of `codes`; `store` holds the
//! latest one, the counts (`stats`) and the kept `record`s, and saves them through
//! `history`. The parts of the app (audio, worker, polish, cloud) know nothing of this
//! module: it reads their results.

mod codes;
mod history;
mod metrics;
mod record;
mod report;
mod stats;
mod store;
#[cfg(test)]
mod tests;

pub use codes::*;
pub use metrics::SessionMetrics;
pub use report::*;
pub use stats::Watched;
pub use store::{DiagnosticsSnapshot, DiagnosticsStore};
#[cfg(test)]
use {history::HistoryProblem, record::*, stats::*};
