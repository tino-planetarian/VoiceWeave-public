//! Counts over many recordings: the summary since the start, and the ones kept across
//! restarts. Each knows how to count one more recording.

use super::codes::{CaptureFault, Outcome};
use super::report::{AttemptReport, CloudDraft};
use crate::audio::capture::Microphone;
use crate::desktop::hotkeys::EscapeRelease;
use crate::punctuation::PunctuationCalls;
use crate::recognizer::worker::{EchoChecks, FallbackReason, RecognitionPath, ReplyChecks};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

#[derive(Clone, Default, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SessionSummary {
    pub attempts: u64,
    /// Text was sent or copied.
    pub delivered: u64,
    pub failed: u64,
    /// Recordings that gave no text (not failures, but nothing was typed).
    pub empty: u64,
    pub fast_path: u64,
    pub fallback: u64,
    pub full_path: u64,
    pub fallback_reasons: Vec<ReasonCount>,
    /// Stop-to-complete over recent delivered attempts.
    pub stop_to_complete: Option<DurationStats>,
    /// Cloud polishing per model, for choosing between services.
    pub cloud: Vec<CloudStats>,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ReasonCount {
    pub reason: FallbackReason,
    pub count: u64,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DurationStats {
    /// Number of durations behind the statistics (the most recent ones only).
    pub count: usize,
    pub median_ms: u64,
    pub p90_ms: u64,
    pub max_ms: u64,
}

/// Per cloud model since start: how often it answered, and how fast.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CloudStats {
    pub service: String,
    pub model: String,
    pub ok: u64,
    pub failed: u64,
    /// Times of successful drafts (the most recent ones only).
    pub time: Option<DurationStats>,
}

/// Only this many recent durations are kept, as bare numbers.
const DURATION_WINDOW: usize = 50;

#[derive(Default)]
struct RecentTimes(VecDeque<u64>);

impl RecentTimes {
    fn push(&mut self, ms: u64) {
        if self.0.len() == DURATION_WINDOW {
            self.0.pop_front();
        }
        self.0.push_back(ms);
    }

    fn stats(&self) -> Option<DurationStats> {
        let mut sorted: Vec<u64> = self.0.iter().copied().collect();
        sorted.sort_unstable();
        let last = *sorted.last()?;
        let at = |fraction: f64| sorted[((sorted.len() - 1) as f64 * fraction).round() as usize];
        Some(DurationStats {
            count: sorted.len(),
            median_ms: at(0.5),
            p90_ms: at(0.9),
            max_ms: last,
        })
    }
}

/// The recent times behind the summary's statistics.
#[derive(Default)]
pub(super) struct SummaryTimes {
    completed: RecentTimes,
    /// Successful drafts, for each entry of `SessionSummary::cloud`.
    drafts: Vec<RecentTimes>,
}

impl SessionSummary {
    pub(super) fn count(&mut self, report: &AttemptReport, times: &mut SummaryTimes) {
        self.attempts += 1;
        match report.outcome {
            Outcome::SentUnverified | Outcome::CopiedOnly => self.delivered += 1,
            Outcome::Failed => self.failed += 1,
            Outcome::Empty => self.empty += 1,
            Outcome::Cancelled => {}
        }
        match report.recognition_path {
            Some(RecognitionPath::Short) => self.fast_path += 1,
            Some(RecognitionPath::ShortFallback) => self.fallback += 1,
            Some(RecognitionPath::Full) => self.full_path += 1,
            None => {}
        }
        if let Some(reason) = report.fallback_reason {
            let mut known = self.fallback_reasons.iter_mut();
            match known.find(|entry| entry.reason == reason) {
                Some(entry) => entry.count += 1,
                None => self.fallback_reasons.push(ReasonCount { reason, count: 1 }),
            }
        }
        if let Some(ms) = report.timings.stop_to_complete_ms {
            if report.delivered() {
                times.completed.push(ms);
            }
        }
        self.stop_to_complete = times.completed.stats();
        for draft in report.cloud_drafts.iter().flatten() {
            self.count_draft(draft, times);
        }
    }

    fn count_draft(&mut self, draft: &CloudDraft, times: &mut SummaryTimes) {
        let same =
            |entry: &CloudStats| entry.service == draft.service && entry.model == draft.model;
        let index = self.cloud.iter().position(same).unwrap_or_else(|| {
            self.cloud.push(CloudStats {
                service: draft.service.clone(),
                model: draft.model.clone(),
                ok: 0,
                failed: 0,
                time: None,
            });
            times.drafts.push(RecentTimes::default());
            self.cloud.len() - 1
        });
        let entry = &mut self.cloud[index];
        if draft.ok {
            entry.ok += 1;
            times.drafts[index].push(draft.ms);
        } else {
            entry.failed += 1;
        }
        entry.time = times.drafts[index].stats();
    }
}

/// Counting begins with the first one counted.
fn begin(since: &mut u64, now: u64) {
    if *since == 0 {
        *since = now;
    }
}

#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct GapStats {
    /// When counting began (Unix seconds; 0: nothing counted yet).
    pub since: u64,
    /// Memory in use when recording began: under 80 %, 80 to 89 %, 90 % or more.
    pub bands: [GapBand; 3],
    /// When the start-up failures and other faults began to be counted (0.3.19; 0: not
    /// yet). Counts before then do not include them.
    #[serde(default)]
    pub faults_since: u64,
}

/// Recordings and the gaps in them: for one range of memory use at the start, or for one
/// microphone.
#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct GapBand {
    pub recordings: u64,
    /// Recordings with a gap in the first 0.1 s (before speech; only a warning).
    pub start_gaps: u64,
    /// Recordings stopped by a gap in the middle.
    pub mid_gaps: u64,
    /// Recordings that failed with more gaps at the start than tolerated (counted from
    /// 0.3.19; older files read 0).
    #[serde(default)]
    pub start_failures: u64,
    /// Recordings that failed for any other reason of the microphone stream (from 0.3.19).
    #[serde(default)]
    pub other_faults: u64,
}

impl GapStats {
    pub(super) fn count(&mut self, report: &AttemptReport, now: u64) {
        let Some(memory) = report.memory_start else {
            return;
        };
        if report.capture_callbacks.is_none() {
            return;
        }
        begin(&mut self.since, now);
        begin(&mut self.faults_since, now);
        self.bands[match memory.load_percent {
            0..=79 => 0,
            80..=89 => 1,
            _ => 2,
        }]
        .count(report);
    }
}

impl GapBand {
    fn count(&mut self, report: &AttemptReport) {
        self.recordings += 1;
        if report.startup_xruns.unwrap_or(0) > 0 {
            self.start_gaps += 1;
        }
        if report.audio_gap == Some(true) {
            self.mid_gaps += 1;
        }
        match report.capture_fault {
            Some(CaptureFault::StartupGaps) => self.start_failures += 1,
            Some(CaptureFault::Other) => self.other_faults += 1,
            None => {}
        }
    }
}

/// The gaps by microphone, kept across restarts (from 0.3.35).
#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct MicrophoneStats {
    /// When counting began (Unix seconds; 0: nothing counted yet).
    pub since: u64,
    pub microphones: Vec<MicrophoneGaps>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct MicrophoneGaps {
    pub microphone: Microphone,
    /// Counted from 1 among those of its kind: what it is called on screen.
    pub number: u32,
    /// Its latest recording (Unix seconds).
    pub last_at: u64,
    pub gaps: GapBand,
}

/// One more, and the one unused for the longest is forgotten.
pub(super) const MAX_MICROPHONES: usize = 8;

impl MicrophoneStats {
    pub(super) fn count(&mut self, report: &AttemptReport, now: u64) {
        let Some(microphone) = report.microphone else {
            return;
        };
        begin(&mut self.since, now);
        let index = self.index_of(microphone);
        let entry = &mut self.microphones[index];
        entry.last_at = now;
        entry.gaps.count(report);
    }

    fn index_of(&mut self, microphone: Microphone) -> usize {
        let mut known = self.microphones.iter();
        if let Some(index) = known.position(|entry| entry.microphone == microphone) {
            return index;
        }
        if self.microphones.len() >= MAX_MICROPHONES {
            let unused = (0..self.microphones.len()).min_by_key(|&i| self.microphones[i].last_at);
            self.microphones.remove(unused.unwrap_or(0));
        }
        let same_kind = self
            .microphones
            .iter()
            .filter(|entry| entry.microphone.kind == microphone.kind);
        let number = same_kind.map(|entry| entry.number).max().unwrap_or(0) + 1;
        self.microphones.push(MicrophoneGaps {
            microphone,
            number,
            last_at: 0,
            gaps: GapBand::default(),
        });
        self.microphones.len() - 1
    }
}

/// Counts of EscapeRelease, kept across restarts.
#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct EscapeStats {
    /// When counting began (Unix seconds; 0: nothing counted yet).
    #[serde(default)]
    pub since: u64,
    #[serde(default)]
    pub released: u64,
    #[serde(default)]
    pub not_posted: u64,
    #[serde(default)]
    pub timed_out: u64,
    #[serde(default)]
    pub unregister_failed: u64,
}

impl EscapeStats {
    pub(super) fn count(&mut self, result: EscapeRelease, now: u64) {
        begin(&mut self.since, now);
        let slot = match result {
            EscapeRelease::Released => &mut self.released,
            EscapeRelease::NotPosted => &mut self.not_posted,
            EscapeRelease::TimedOut => &mut self.timed_out,
            EscapeRelease::UnregisterFailed => &mut self.unregister_failed,
        };
        *slot += 1;
    }
}

/// What came of following a text box after typing (`pipeline::watch`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Watched {
    /// The typed text could not be read there.
    Unreadable,
    Unchanged,
    /// Edited, with nothing new to suggest.
    Edited,
    Suggested,
    /// Given up: reading took too long.
    Slow,
}

/// Counts of Watched, kept across restarts.
#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CorrectionStats {
    /// When counting began (Unix seconds; 0: nothing counted yet).
    #[serde(default)]
    pub since: u64,
    #[serde(default)]
    pub unreadable: u64,
    #[serde(default)]
    pub unchanged: u64,
    #[serde(default)]
    pub edited: u64,
    #[serde(default)]
    pub suggested: u64,
    #[serde(default)]
    pub slow: u64,
}

impl CorrectionStats {
    pub(super) fn count(&mut self, watched: Watched, now: u64) {
        begin(&mut self.since, now);
        let slot = match watched {
            Watched::Unreadable => &mut self.unreadable,
            Watched::Unchanged => &mut self.unchanged,
            Watched::Edited => &mut self.edited,
            Watched::Suggested => &mut self.suggested,
            Watched::Slow => &mut self.slow,
        };
        *slot += 1;
    }
}

/// PunctuationCalls summed over recordings, kept across restarts.
#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct PunctuationStats {
    /// When counting began (Unix seconds; 0: nothing counted yet).
    #[serde(default)]
    pub since: u64,
    /// Recordings that asked at least once.
    #[serde(default)]
    pub recordings: u64,
    #[serde(default)]
    pub calls: PunctuationCalls,
}

impl PunctuationStats {
    pub(super) fn count(&mut self, report: &AttemptReport, now: u64) {
        let asked = |calls: &PunctuationCalls| calls.asked > 0 || calls.skipped > 0;
        if let Some(calls) = report.punctuation_calls.filter(asked) {
            begin(&mut self.since, now);
            self.recordings += 1;
            self.calls.add(calls);
        }
    }
}

/// EchoChecks summed over recordings, kept across restarts.
#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct EchoStats {
    /// When counting began (Unix seconds; 0: nothing counted yet).
    #[serde(default)]
    pub since: u64,
    /// Recordings recognized while speaking.
    #[serde(default)]
    pub recordings: u64,
    #[serde(default)]
    pub checks: EchoChecks,
}

impl EchoStats {
    pub(super) fn count(&mut self, report: &AttemptReport, now: u64) {
        if let Some(checks) = report.echo_checks {
            begin(&mut self.since, now);
            self.recordings += 1;
            self.checks.add(checks);
        }
    }
}

/// ReplyChecks summed over recordings, kept across restarts.
#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ReplyStats {
    /// When counting began (Unix seconds; 0: nothing counted yet).
    #[serde(default)]
    pub since: u64,
    #[serde(default)]
    pub checks: ReplyChecks,
}

impl ReplyStats {
    pub(super) fn count(&mut self, report: &AttemptReport, now: u64) {
        if let Some(checks) = report.reply_checks.filter(|checks| checks.checked > 0) {
            begin(&mut self.since, now);
            self.checks.add(checks);
        }
    }
}
