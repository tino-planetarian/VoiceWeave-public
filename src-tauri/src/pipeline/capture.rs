//! The microphone's events: a recording that runs, one that failed, and one that stopped
//! with audio to recognize.

use super::desk::{Desk, Failure, Flow};
use super::run::Pipeline;
use super::session::StopNote;
use crate::audio::capture::{AudioError, CapturedAudio, FirstFault};
use crate::audio::levels::loudness;
use crate::audio::recording::{CaptureDiagnostics, CaptureEvent, CaptureStopReason};
use crate::clock::elapsed_ms;
use crate::diagnostics::{
    audio_failure, CaptureFault, FailureCode, FailureStage, FaultPosition, Outcome,
};
use crate::pipeline::coordinator::{Action, SessionState};
use uuid::Uuid;

/// The recording stopped without the user pressing anything, with audio to recognize.
fn stopped_by_itself(reason: CaptureStopReason) -> bool {
    matches!(
        reason,
        CaptureStopReason::MaxDuration | CaptureStopReason::Gap
    )
}

/// A failed recording's first fatal error was a gap after the start-up window (0.1 s of
/// audio). Decided by that first error alone: an error after it, of another kind or
/// in another place, does not change the class (review 2026-12-10, C3-07).
fn mid_recording_gap(reason: CaptureStopReason, diagnostics: &CaptureDiagnostics) -> bool {
    reason == CaptureStopReason::Gap || diagnostics.first_fault == Some(FirstFault::MidGap)
}

/// A failed recording that was not a gap in the middle: more gaps at the start than
/// tolerated, or another stream error (review 2026-12, N-11).
fn capture_fault(diagnostics: &CaptureDiagnostics) -> CaptureFault {
    // Decided by the first fatal error, not by the last error's kind and the count of
    // tolerated gaps (review 2026-12-09, C2-11).
    if diagnostics.first_fault == Some(FirstFault::StartupGaps) {
        CaptureFault::StartupGaps
    } else {
        CaptureFault::Other
    }
}

/// Where in the recording the stream failed.
fn fault_position(diagnostics: &CaptureDiagnostics) -> Option<FaultPosition> {
    let (callback, audio_ms, xruns) = diagnostics.fault_position?;
    Some(FaultPosition {
        callback,
        audio_ms,
        xruns,
        later_faults: diagnostics.later_faults,
        fault_wait_ms: diagnostics.fault_wait_ms,
    })
}

impl Pipeline {
    pub(super) async fn on_capture_event(&mut self, event: CaptureEvent) -> Flow {
        let desk = &mut self.desk;
        match event {
            CaptureEvent::PreferredDeviceMissing(_) => desk
                .app
                .notice("選択したマイクが見つからないため、既定のマイクで録音します"),
            CaptureEvent::Started(id) => self.capture_started(id)?,
            CaptureEvent::StartFailed(id, error) => desk.start_failed(id, error),
            CaptureEvent::Stopped {
                session_id: id,
                reason,
                diagnostics,
                result,
            } => {
                desk.note_capture(id, &diagnostics, &result);
                if let Some(audio) = self.take_audio(id, reason, &diagnostics, result) {
                    self.finish(id, audio).await?;
                }
            }
            CaptureEvent::Cancelled(id) => desk.recording_cancelled(id),
            CaptureEvent::Rejected(id) => {
                if desk.coordinator.capture_failed(id) {
                    desk.overlay().hide();
                    desk.app.notice("録音を完了できませんでした");
                    desk.failed(Failure::new(
                        FailureStage::CaptureStop,
                        FailureCode::AudioDispatch,
                    ));
                    desk.finish(id, Outcome::Failed);
                }
            }
        }
        self.desk.follow();
        Flow::Continue(())
    }

    /// The microphone runs. A stop or cancel that came while it started acts now.
    fn capture_started(&mut self, id: Uuid) -> Flow {
        let desk = &mut self.desk;
        if let Some(metrics) = desk.metrics_of(id) {
            metrics.started();
        }
        match desk.coordinator.capture_started(id) {
            Action::StopCapture(id) => return desk.stop_microphone(id),
            Action::CancelCapture(id) => return desk.cancel_microphone(id),
            _ => {}
        }
        let (SessionState::Recording(session), Some(recording)) =
            (&desk.coordinator.session, &self.recording)
        else {
            return Flow::Continue(());
        };
        if session.id != id {
            // The late start of an earlier recording (review 2026-12-25, A6-07).
            return Flow::Continue(());
        }
        let english = recording.mode.is_english();
        let options = &recording.options;
        let preview = options.live_preview && !english;
        let shown = desk
            .overlay()
            .show(session.target, preview, options.cloud, english);
        if shown.is_err() {
            desk.app.notice("録音中表示を出せませんでした");
            desk.failed(Failure::new(
                FailureStage::Overlay,
                FailureCode::OverlayUnavailable,
            ));
        }
        desk.app.notice("録音中です。もう一度押すと停止します");
        Flow::Continue(())
    }

    /// The stopped recording's audio, if it is to be recognized; otherwise the recording
    /// ends here.
    fn take_audio(
        &mut self,
        id: Uuid,
        reason: CaptureStopReason,
        diagnostics: &CaptureDiagnostics,
        result: Result<CapturedAudio, AudioError>,
    ) -> Option<CapturedAudio> {
        let desk = &mut self.desk;
        if matches!(&desk.coordinator.session, SessionState::CancellingCapture(session) if session.id == id)
        {
            desk.recording_cancelled(id);
            return None;
        }
        // A recording that stopped by itself (the limit, or a gap in the middle) moves
        // on like a manual stop. Without this a gap left the session "recording": its
        // audio was dropped and the next F8 was refused (review 2026-12, N-01/G-01).
        if stopped_by_itself(reason) && desk.coordinator.capture_auto_stop(id) {
            desk.overlay().transcribing();
        }
        let audio = match result {
            Ok(audio) if reason != CaptureStopReason::Fault => audio,
            result => {
                desk.capture_failed(id, reason, diagnostics, result.err());
                return None;
            }
        };
        let cancelled = self
            .recording
            .as_ref()
            .is_some_and(|recording| recording.cancel.cancelled());
        if cancelled {
            desk.recording_cancelled(id);
            return None;
        }
        if !desk.coordinator.capture_stopped(id, true) {
            return None;
        }
        desk.follow();
        desk.tell_stopped(id, reason, diagnostics, &audio);
        Some(audio)
    }
}

impl Desk {
    fn start_failed(&mut self, id: Uuid, error: AudioError) {
        if !self.coordinator.capture_failed(id) {
            return;
        }
        self.overlay().hide();
        let (code, backend_kind) = audio_failure(error);
        self.failed(Failure {
            backend_kind,
            ..Failure::new(FailureStage::CaptureStart, code)
        });
        if let Some(metrics) = self.metrics() {
            metrics.started();
        }
        self.finish(id, Outcome::Failed);
        self.app
            .notice("マイクから録音を開始できませんでした。設定の「診断」タブを確認してください");
    }

    /// How the capture went, for the diagnostics (numbers only).
    fn note_capture(
        &mut self,
        id: Uuid,
        diagnostics: &CaptureDiagnostics,
        result: &Result<CapturedAudio, AudioError>,
    ) {
        let Some(metrics) = self.metrics_of(id) else {
            return;
        };
        let timings = &diagnostics.timings;
        metrics.capture_finished(timings.began);
        let report = &mut metrics.report;
        report.timings.stream_stop_ms = Some(timings.stream_stop_ms);
        report.timings.conversion_ms = Some(timings.conversion_ms);
        // The capture thread finished the stop when it sent this event; the main loop
        // takes it once recognition while speaking is done.
        report.timings.handoff_ms = Some(
            elapsed_ms(timings.began)
                .saturating_sub(timings.stream_stop_ms + timings.conversion_ms),
        );
        report.startup_xruns = Some(diagnostics.startup_xruns);
        report.capture_callbacks = Some(diagnostics.callbacks);
        report.callback_wait_ms = Some(diagnostics.longest_wait_ms);
        report.input_frames = Some(diagnostics.frames);
        report.microphone = diagnostics.microphone;
        if let Ok(audio) = result {
            report.timings.audio_duration_ms = Some(audio.samples.len() as u64 / 16);
            report.loudness = Some(loudness(&audio.samples));
            report.peak = audio.peak;
        }
    }

    /// The capture failed: there is nothing to recognize.
    fn capture_failed(
        &mut self,
        id: Uuid,
        reason: CaptureStopReason,
        diagnostics: &CaptureDiagnostics,
        error: Option<AudioError>,
    ) {
        let fault = reason == CaptureStopReason::Fault;
        // Counted as a gap in the middle only when it was one: not more gaps at the start
        // than tolerated, which fail before any speech (N-11/G-03).
        if let Some(metrics) = self.metrics_of(id) {
            if mid_recording_gap(reason, diagnostics) {
                metrics.report.audio_gap = Some(true);
            } else if fault {
                metrics.report.capture_fault = Some(capture_fault(diagnostics));
            }
        }
        if !self.coordinator.capture_failed(id) {
            return;
        }
        self.overlay().hide();
        let (code, _) = audio_failure(error.unwrap_or(AudioError::CaptureFailed));
        let stage = if fault {
            FailureStage::CaptureStream
        } else {
            FailureStage::CaptureStop
        };
        self.failed(Failure {
            backend_kind: diagnostics
                .stream_error_kind
                .filter(|_| code == FailureCode::AudioStream),
            fault_position: fault_position(diagnostics),
            ..Failure::new(stage, code)
        });
        self.finish(id, Outcome::Failed);
        self.app.notice(
            "録音中に問題が発生しました。設定の「診断」タブを確認してください。入力は行いません",
        );
    }

    /// Says that (and why) the recording stopped, with the audio on its way to recognition.
    fn tell_stopped(
        &mut self,
        id: Uuid,
        reason: CaptureStopReason,
        diagnostics: &CaptureDiagnostics,
        audio: &CapturedAudio,
    ) {
        if reason == CaptureStopReason::Gap || audio.mid_xrun {
            // Words near the gap may be missing: the result is only copied, never
            // typed, so the user reads it before pasting. Kept as the last error so
            // the diagnostics still show where the gap happened.
            self.shared.session.keep_copy_only(StopNote::Gap);
            if let Some(metrics) = self.metrics_of(id) {
                metrics.report.audio_gap = Some(true);
            }
            self.failed(Failure {
                backend_kind: diagnostics.stream_error_kind,
                fault_position: fault_position(diagnostics),
                ..Failure::new(FailureStage::CaptureStream, FailureCode::AudioStream)
            });
            self.app.notice("録音中に音声が途切れたため、録音を止めました。途切れるまでの部分を認識し、入力はせずクリップボードにコピーします");
        } else if reason == CaptureStopReason::MaxDuration {
            self.shared.session.stopped_for(StopNote::MaxDuration);
            self.app
                .notice("300秒の上限で録音を停止しました。認識中です");
        } else {
            self.app.notice("録音を停止しました。認識中です");
        }
        if diagnostics.startup_xruns > 0 || audio.startup_xrun {
            self.app
                .outcome_notice("録音開始時に音声の欠落があった可能性があります");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gap_and_the_limit_stop_a_recording_by_itself_but_a_fault_does_not() {
        assert!(stopped_by_itself(CaptureStopReason::Gap));
        assert!(stopped_by_itself(CaptureStopReason::MaxDuration));
        assert!(!stopped_by_itself(CaptureStopReason::User));
        assert!(!stopped_by_itself(CaptureStopReason::Fault));
    }

    #[test]
    fn only_a_gap_after_the_start_counts_as_one_in_the_middle() {
        let diagnostics = |first: Option<FirstFault>, at_ms: Option<u64>| CaptureDiagnostics {
            callbacks: 0,
            frames: 0,
            startup_xruns: 0,
            stream_error: None,
            stream_error_kind: Some(crate::audio::capture::BackendKind::Xrun),
            fault_position: at_ms.map(|ms| (0, ms, 1)),
            first_fault: first,
            later_faults: 0,
            longest_wait_ms: 0,
            fault_wait_ms: None,
            microphone: None,
            timings: crate::audio::capture::CaptureStopTimings {
                began: std::time::Instant::now(),
                stream_stop_ms: 0,
                conversion_ms: 0,
            },
        };
        // Too many gaps at the start, before any audio: a start-up failure.
        let start = diagnostics(Some(FirstFault::StartupGaps), Some(0));
        assert!(!mid_recording_gap(CaptureStopReason::Fault, &start));
        assert_eq!(capture_fault(&start), CaptureFault::StartupGaps);
        // A gap 12 s in that also lost samples: still a gap in the middle.
        let middle = diagnostics(Some(FirstFault::MidGap), Some(12_000));
        assert!(mid_recording_gap(CaptureStopReason::Fault, &middle));
        // Another kind of error first is not a gap, even when the last one reported
        // was a gap after the start-up window (review 2026-12-10, C3-07).
        let mut unplugged = diagnostics(Some(FirstFault::Other), Some(12_000));
        unplugged.later_faults = 1;
        assert!(!mid_recording_gap(CaptureStopReason::Fault, &unplugged));
        assert_eq!(capture_fault(&unplugged), CaptureFault::Other);
        // A gap stop whose audio was too short to recognize.
        assert!(mid_recording_gap(
            CaptureStopReason::Gap,
            &diagnostics(Some(FirstFault::MidGap), Some(200))
        ));
        // Ten tolerated gaps at the start, then another failure whose last reported
        // kind is still a gap: not a start-up failure (C2-11).
        let mut later = diagnostics(Some(FirstFault::Other), Some(20));
        later.startup_xruns = crate::audio::capture::MAX_STARTUP_XRUNS;
        assert!(!mid_recording_gap(CaptureStopReason::Fault, &later));
        assert_eq!(capture_fault(&later), CaptureFault::Other);
    }
}
