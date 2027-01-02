//! Holds the diagnostics while the app runs, and writes the kept part to its file.

use super::history::{self, push_recent, History, HistoryProblem, HISTORY_VERSION};
use super::record::{ErrorRecord, SlowRecord};
use super::report::{AttemptReport, EmptyReport, FailureReport};
use super::stats::{
    CorrectionStats, EchoStats, EscapeStats, GapStats, MicrophoneStats, PunctuationStats,
    ReplyStats, SessionSummary, SummaryTimes, Watched,
};
use super::Outcome;
use crate::clock::unix_now;
use crate::desktop::hotkeys::EscapeRelease;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Mutex;

#[derive(Clone, Default, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DiagnosticsSnapshot {
    pub revision: u64,
    pub latest: Option<AttemptReport>,
    /// Deliberately retained after later successes, until process exit.
    pub last_error: Option<FailureReport>,
    /// Likewise the last recording that gave no text.
    pub last_empty: Option<EmptyReport>,
    /// Recent errors and slow recordings, newest first, kept across restarts.
    pub recent_errors: Vec<ErrorRecord>,
    pub recent_slow: Vec<SlowRecord>,
    /// Gaps in the audio by how full memory was, kept across restarts: to tell whether
    /// lost audio follows a memory shortage (compare before and after adding memory).
    pub gaps: GapStats,
    pub microphones: MicrophoneStats,
    /// How giving Esc back before input went, kept across restarts (C3-02).
    pub escape: EscapeStats,
    /// Local-model punctuation requests and what became of them, kept across restarts
    /// (2026-12-13: to see where 。 is lost when the AI is chosen).
    pub punctuation: PunctuationStats,
    /// Words copied from the earlier text, kept across restarts (from 0.3.29).
    pub echo: EchoStats,
    /// Replies at the end checked against the audio, kept across restarts (from 0.3.31).
    pub replies: ReplyStats,
    /// Text boxes followed after typing, kept across restarts (from 0.3.34).
    pub corrections: CorrectionStats,
    /// Counts and duration statistics since start. No per-attempt records or text.
    pub summary: SessionSummary,
    /// The history file could not be read or written (None: fine).
    pub history_problem: Option<HistoryProblem>,
}

#[derive(Default)]
struct State {
    snapshot: DiagnosticsSnapshot,
    /// The history file (None: kept in memory only, as in tests).
    history_path: Option<PathBuf>,
    times: SummaryTimes,
}

/// The history to write: its revision, the file and its bytes.
struct Pending {
    revision: u64,
    path: PathBuf,
    bytes: Vec<u8>,
}

#[derive(Default)]
pub struct DiagnosticsStore {
    state: Mutex<State>,
    /// Held while the file is written, outside the state lock, so a slow disk does not
    /// hold up the settings window or the next recording; the revision last written
    /// keeps an older save from replacing a newer one.
    writer: Mutex<u64>,
}

impl DiagnosticsStore {
    /// A store whose recent errors, slow recordings and counts are read from and written
    /// to `path`. A missing file starts empty; a broken one is set aside and also starts
    /// empty, said on screen. A file that is not set aside (newer, unreadable now, or the
    /// move failed) is never written over in this run (review 2026-12-09, C2-07).
    pub fn with_history(path: PathBuf) -> Self {
        let (history, problem) = history::open(&path);
        let writable = !problem.is_some_and(HistoryProblem::keeps_the_file);
        Self {
            state: Mutex::new(State {
                snapshot: DiagnosticsSnapshot {
                    recent_errors: history.errors,
                    recent_slow: history.slow,
                    gaps: history.gaps,
                    microphones: history.microphones,
                    escape: history.escape,
                    punctuation: history.punctuation,
                    echo: history.echo,
                    replies: history.replies,
                    corrections: history.corrections,
                    history_problem: problem,
                    ..DiagnosticsSnapshot::default()
                },
                history_path: writable.then_some(path),
                ..State::default()
            }),
            writer: Mutex::new(0),
        }
    }

    pub fn snapshot(&self) -> DiagnosticsSnapshot {
        self.state
            .lock()
            .expect("diagnostics lock")
            .snapshot
            .clone()
    }

    /// A recording has ended, in whatever way.
    pub fn completed(&self, report: AttemptReport) -> DiagnosticsSnapshot {
        self.update(
            |State {
                 snapshot, times, ..
             }| {
                let now = unix_now();
                snapshot.summary.count(&report, times);
                snapshot.gaps.count(&report, now);
                snapshot.microphones.count(&report, now);
                snapshot.punctuation.count(&report, now);
                snapshot.echo.count(&report, now);
                snapshot.replies.count(&report, now);
                if report.outcome == Outcome::Empty {
                    snapshot.last_empty = Some(EmptyReport {
                        attempt: report.attempt,
                        loudness: report.loudness,
                        startup_xruns: report.startup_xruns,
                    });
                }
                if let Some(slow) = SlowRecord::of(&report, now) {
                    push_recent(&mut snapshot.recent_slow, slow);
                }
                snapshot.latest = Some(report);
            },
        )
    }

    /// Count how giving Esc back before input went.
    pub fn escape_released(&self, result: EscapeRelease) -> DiagnosticsSnapshot {
        self.update(|state| state.snapshot.escape.count(result, unix_now()))
    }

    /// A text box was followed after typing.
    pub fn corrections_watched(&self, watched: Watched) -> DiagnosticsSnapshot {
        self.update(|state| state.snapshot.corrections.count(watched, unix_now()))
    }

    pub fn failed(&self, report: FailureReport) -> DiagnosticsSnapshot {
        self.update(|State { snapshot, .. }| {
            let record = ErrorRecord::of(report.clone(), unix_now());
            push_recent(&mut snapshot.recent_errors, record);
            snapshot.last_error = Some(report);
        })
    }

    /// Changes the state and writes the history taken under its lock, after the lock is
    /// released.
    fn update(&self, change: impl FnOnce(&mut State)) -> DiagnosticsSnapshot {
        let pending = {
            let mut state = self.state.lock().expect("diagnostics lock");
            change(&mut state);
            state.snapshot.revision += 1;
            state.pending()
        };
        if let Some(written) = pending.and_then(|pending| self.write(pending)) {
            let mut state = self.state.lock().expect("diagnostics lock");
            let problem = &mut state.snapshot.history_problem;
            if !written {
                *problem = Some(HistoryProblem::NotSaved);
            } else if *problem == Some(HistoryProblem::NotSaved) {
                *problem = None;
            }
        }
        self.snapshot()
    }

    /// Whether the history was written; None when a newer one already is. Diagnostics
    /// never stop a recording: a failure is only shown.
    fn write(&self, pending: Pending) -> Option<bool> {
        let mut last = self
            .writer
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if *last > pending.revision {
            return None;
        }
        *last = pending.revision;
        Some(history::write(&pending.path, &pending.bytes).is_ok())
    }
}

impl State {
    fn pending(&self) -> Option<Pending> {
        let path = self.history_path.clone()?;
        let snapshot = &self.snapshot;
        let bytes = serde_json::to_vec_pretty(&History {
            schema_version: HISTORY_VERSION,
            errors: snapshot.recent_errors.clone(),
            slow: snapshot.recent_slow.clone(),
            gaps: snapshot.gaps,
            microphones: snapshot.microphones.clone(),
            escape: snapshot.escape,
            punctuation: snapshot.punctuation,
            echo: snapshot.echo,
            replies: snapshot.replies,
            corrections: snapshot.corrections,
        })
        .ok()?;
        Some(Pending {
            revision: snapshot.revision,
            path,
            bytes,
        })
    }
}
