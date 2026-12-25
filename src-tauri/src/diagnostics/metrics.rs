//! Measures one recording: its report and the moments the times are counted from.

use super::codes::{DiagnosticModel, Outcome, StopDuring};
use super::report::AttemptReport;
use crate::clock::elapsed_ms;
use crate::gpu::GpuMemory;
use crate::memory::MemoryState;
use std::thread::JoinHandle;
use std::time::Instant;
use uuid::Uuid;

/// Session IDs and monotonic timestamps stay inside Rust and are never exported.
pub struct SessionMetrics {
    pub id: Uuid,
    pub report: AttemptReport,
    began: Instant,
    stopped: Option<Instant>,
    /// Reading the GPU's memory in the background while the user speaks.
    pub gpu_job: Option<JoinHandle<Option<GpuMemory>>>,
}

impl SessionMetrics {
    pub fn new(id: Uuid, attempt: u64, model: DiagnosticModel, began: Instant) -> Self {
        Self {
            id,
            report: AttemptReport {
                attempt,
                model,
                ..AttemptReport::default()
            },
            gpu_job: None,
            began,
            stopped: None,
        }
    }

    pub fn started(&mut self) {
        self.report.timings.capture_start_ms = Some(elapsed_ms(self.began));
        self.report.memory_start = MemoryState::now();
    }

    pub fn stop_requested(&mut self, at: Instant) {
        // A second press during StartingCapture must keep its original timestamp.
        self.stopped.get_or_insert(at);
    }

    /// Recognition while speaking that began at `began` has just ended: the time of it
    /// after the stop, if the stop has come, is what the last part waited for.
    pub fn waited_after_stop(&mut self, during: StopDuring, began: Instant) {
        let Some(stopped) = self.stopped else { return };
        let ms = elapsed_ms(stopped.max(began));
        let waits = self.report.stop_waits.get_or_insert_default();
        match during {
            StopDuring::Part => waits.part_ms += ms,
            StopDuring::Rescue => waits.rescue_ms += ms,
            StopDuring::Guess => waits.guess_ms += ms,
        }
    }

    pub fn capture_finished(&mut self, finish_started: Instant) {
        if let Some(stopped) = self.stopped {
            self.report.timings.stop_queue_ms = Some(
                finish_started
                    .saturating_duration_since(stopped)
                    .as_millis()
                    .min(u128::from(u64::MAX)) as u64,
            );
        } else {
            // Automatic/fault stop: there was no user F8 stop request.
            self.stopped = Some(finish_started);
        }
    }

    pub fn finish(mut self, outcome: Outcome) -> AttemptReport {
        self.report.outcome = outcome;
        self.report.memory_end = MemoryState::now();
        self.report.timings.stop_to_complete_ms = self.stopped.map(elapsed_ms);
        if let Some(job) = self.gpu_job.take().filter(|job| job.is_finished()) {
            self.report.gpu = job.join().ok().flatten();
        }
        self.report
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn only_the_time_after_the_stop_counts_and_each_wait_is_kept_apart() {
        let mut metrics =
            SessionMetrics::new(Uuid::new_v4(), 1, DiagnosticModel::Standard, Instant::now());
        let now = Instant::now();
        let Some(long_ago) = now.checked_sub(Duration::from_secs(5)) else {
            return;
        };
        // Not stopped yet: nothing waits.
        metrics.waited_after_stop(StopDuring::Part, long_ago);
        assert_eq!(metrics.report.stop_waits, None);
        // Stopped 2 s ago, during a part that began 5 s ago; then the careful try.
        metrics.stop_requested(now - Duration::from_secs(2));
        metrics.waited_after_stop(StopDuring::Part, long_ago);
        metrics.waited_after_stop(StopDuring::Rescue, now - Duration::from_secs(1));
        let waits = metrics.report.stop_waits.expect("waits");
        assert!((2_000..2_900).contains(&waits.part_ms), "{waits:?}");
        assert!((1_000..1_900).contains(&waits.rescue_ms), "{waits:?}");
        assert_eq!(waits.guess_ms, 0);
    }

    #[test]
    fn memory_is_read_when_recording_starts_and_when_processing_finishes() {
        let mut metrics =
            SessionMetrics::new(Uuid::new_v4(), 1, DiagnosticModel::Standard, Instant::now());
        assert!(metrics.report.memory_start.is_none() && metrics.report.memory_end.is_none());
        metrics.started();
        assert!(metrics.report.memory_start.is_some());
        assert!(metrics.report.memory_end.is_none());
        let report = metrics.finish(Outcome::SentUnverified);
        assert!(report.memory_start.is_some() && report.memory_end.is_some());
        let json = serde_json::to_value(&report).unwrap();
        for key in ["memory_start", "memory_end"] {
            let memory = json[key]
                .as_object()
                .expect("memory is exported as numbers");
            assert_eq!(memory.len(), 4);
            assert!(memory.values().all(serde_json::Value::is_number));
        }
    }

    #[test]
    fn early_stop_counts_start_delay_and_auto_stop_has_no_queue_measurement() {
        let now = Instant::now();
        let mut metrics = SessionMetrics::new(Uuid::new_v4(), 1, DiagnosticModel::Unknown, now);
        let stop = now - Duration::from_millis(40);
        metrics.stop_requested(stop);
        metrics.stop_requested(now);
        metrics.capture_finished(now);
        let report = metrics.finish(Outcome::Cancelled);
        assert_eq!(report.timings.stop_queue_ms, Some(40));
        assert!(report.timings.stop_to_complete_ms.unwrap() >= 40);
        let mut automatic = SessionMetrics::new(Uuid::new_v4(), 2, DiagnosticModel::Unknown, now);
        automatic.capture_finished(now);
        let report = automatic.finish(Outcome::Failed);
        assert_eq!(report.timings.stop_queue_ms, None);
        assert!(report.timings.stop_to_complete_ms.is_some());
    }

    #[test]
    fn arbitrary_preset_never_reaches_diagnostics() {
        let marker = "private/path or dictionary content";
        let report = SessionMetrics::new(
            Uuid::new_v4(),
            1,
            DiagnosticModel::from_preset(Some(marker)),
            Instant::now(),
        )
        .finish(Outcome::Failed);
        let json = serde_json::to_string(&report).unwrap();
        assert!(!json.contains(marker));
        assert!(!json.contains("session_id"));
        assert_eq!(report.model, DiagnosticModel::Unknown);
        assert_eq!(report.timings.stop_to_complete_ms, None);
    }
}
