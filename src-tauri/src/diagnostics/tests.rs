//! The store as the app uses it, with its file: what is counted, kept and said.

use super::history::HISTORY_LIMIT;
use super::*;
use crate::audio::capture::{BackendKind, Microphone, MicrophoneKind};
use crate::audio::levels::PeakDetail;
use crate::desktop::hotkeys::EscapeRelease;
use crate::memory::MemoryState;
use crate::punctuation::{PunctuationCalls, PunctuationStep, PunctuationSteps};
use crate::recognizer::worker::{EchoChecks, FallbackReason, RecognitionPath, ReplyChecks};
use std::time::Instant;
use uuid::Uuid;

#[test]
fn later_success_preserves_error_and_keeps_only_latest_attempt() {
    let store = DiagnosticsStore::default();
    let failure = FailureReport {
        attempt: 1,
        stage: FailureStage::CaptureStart,
        code: FailureCode::AudioBuild,
        backend_kind: Some(BackendKind::DeviceBusy),
        fault_position: None,
        memory: MemoryState::now(),
        gpu: None,
        cloud_fallback: None,
        cloud_attempts: None,
        peak: None,
        memory_hold: None,
        microphone: None,
    };
    let memory = failure.memory.expect("Windows reports the memory state");
    assert!(memory.load_percent <= 100 && memory.commit_percent <= 100);
    store.failed(failure.clone());
    for attempt in 1..=20 {
        store.completed(
            SessionMetrics::new(
                Uuid::new_v4(),
                attempt,
                DiagnosticModel::Standard,
                Instant::now(),
            )
            .finish(Outcome::SentUnverified),
        );
    }
    let state = store.snapshot();
    assert_eq!(state.last_error, Some(failure));
    assert_eq!(state.latest.unwrap().attempt, 20);
    assert_eq!(state.revision, 21);
    let json = serde_json::to_value(store.snapshot()).unwrap();
    // revision, latest, last_error, last_empty, recent_errors, recent_slow, gaps, escape,
    // punctuation, echo, replies, corrections, summary, history_problem, microphones
    assert_eq!(json.as_object().unwrap().len(), 15);
    assert!(state.last_empty.is_none());
    assert!(json.get("history").is_none());
    assert_eq!(state.summary.attempts, 20);
    assert_eq!(state.summary.delivered, 20);
}

#[test]
fn escape_release_counts_survive_a_restart_and_older_files_read_zero() {
    let path = std::env::temp_dir().join(format!("vw-history-{}.json", Uuid::new_v4()));
    let store = DiagnosticsStore::with_history(path.clone());
    store.escape_released(EscapeRelease::Released);
    store.escape_released(EscapeRelease::Released);
    store.escape_released(EscapeRelease::TimedOut);
    store.escape_released(EscapeRelease::UnregisterFailed);
    store.escape_released(EscapeRelease::NotPosted);
    let restarted = DiagnosticsStore::with_history(path.clone()).snapshot();
    assert!(restarted.escape.since > 0);
    assert_eq!(
        (
            restarted.escape.released,
            restarted.escape.timed_out,
            restarted.escape.unregister_failed,
            restarted.escape.not_posted
        ),
        (2, 1, 1, 1)
    );
    // A file from before the counts (no "escape") starts them at zero.
    std::fs::write(&path, br#"{"schema_version":1,"errors":[],"slow":[]}"#).unwrap();
    let older = DiagnosticsStore::with_history(path.clone()).snapshot();
    let _ = std::fs::remove_file(&path);
    assert_eq!(older.escape, EscapeStats::default());
    assert_eq!(older.history_problem, None);
}

#[test]
fn followed_text_boxes_are_counted_and_survive_a_restart() {
    let path = std::env::temp_dir().join(format!("vw-history-{}.json", Uuid::new_v4()));
    let store = DiagnosticsStore::with_history(path.clone());
    for watched in [
        Watched::Suggested,
        Watched::Suggested,
        Watched::Edited,
        Watched::Unchanged,
        Watched::Unreadable,
        Watched::Slow,
    ] {
        store.corrections_watched(watched);
    }
    let restarted = DiagnosticsStore::with_history(path.clone()).snapshot();
    let stats = restarted.corrections;
    assert!(stats.since > 0);
    assert_eq!(stats, store.snapshot().corrections);
    assert_eq!((stats.suggested, stats.edited, stats.slow), (2, 1, 1));
    assert_eq!((stats.unchanged, stats.unreadable), (1, 1));
    std::fs::write(&path, br#"{"schema_version":1,"errors":[],"slow":[]}"#).unwrap();
    let older = DiagnosticsStore::with_history(path.clone()).snapshot();
    let _ = std::fs::remove_file(&path);
    assert_eq!(older.corrections, CorrectionStats::default());
}

#[test]
fn punctuation_requests_are_counted_and_survive_a_restart_with_the_slow_record() {
    let path = std::env::temp_dir().join(format!("vw-history-{}.json", Uuid::new_v4()));
    let store = DiagnosticsStore::with_history(path.clone());
    let mut calls = PunctuationCalls::default();
    calls.note::<String>(Some(&Ok(String::new())));
    calls.note::<String>(Some(&Err(crate::ollama::OllamaError::Changed)));
    calls.note::<String>(None);
    calls.note::<String>(Some(&Err(crate::ollama::OllamaError::Unreachable)));
    // Not sent for lack of time: kept apart from the requests (0.3.25).
    calls.skipped = 1;
    assert_eq!(
        (
            calls.asked,
            calls.used,
            calls.changed,
            calls.late,
            calls.failed
        ),
        (4, 1, 1, 1, 1)
    );
    let mut slow =
        SessionMetrics::new(Uuid::new_v4(), 1, DiagnosticModel::Standard, Instant::now())
            .finish(Outcome::SentUnverified);
    slow.timings.stop_to_complete_ms = Some(4_000);
    slow.punctuation_calls = Some(calls);
    let steps = PunctuationSteps {
        fill: Some(PunctuationStep {
            ms: 4_100,
            load_ms: Some(2_300),
            calls,
            commas: 3,
            stops: 1,
        }),
        judge: None,
    };
    slow.punctuation_steps = Some(steps);
    slow.local_model = Some("qwen2.5:7b-instruct".into());
    store.completed(slow);
    // A recording that did not ask is not counted.
    let mut quiet =
        SessionMetrics::new(Uuid::new_v4(), 2, DiagnosticModel::Standard, Instant::now())
            .finish(Outcome::SentUnverified);
    quiet.punctuation_calls = Some(PunctuationCalls::default());
    store.completed(quiet);
    let restarted = DiagnosticsStore::with_history(path.clone()).snapshot();
    assert!(restarted.punctuation.since > 0);
    assert_eq!(restarted.punctuation.recordings, 1);
    assert_eq!(restarted.punctuation.calls, calls);
    assert_eq!(restarted.recent_slow[0].punctuation_calls, Some(calls));
    assert_eq!(restarted.recent_slow[0].punctuation_steps, Some(steps));
    assert_eq!(
        restarted.recent_slow[0].local_model_kind,
        Some(LocalModelKind::Qwen25_7b)
    );
    assert_eq!(LocalModelKind::of("gemma3:4b"), LocalModelKind::Gemma3_4b);
    assert_eq!(LocalModelKind::of("llama3:8b"), LocalModelKind::Other);
    // A file from before the counts starts them at zero.
    std::fs::write(&path, br#"{"schema_version":1,"errors":[],"slow":[]}"#).unwrap();
    let older = DiagnosticsStore::with_history(path.clone()).snapshot();
    let _ = std::fs::remove_file(&path);
    assert_eq!(older.punctuation, PunctuationStats::default());
}

#[test]
fn copied_words_are_counted_and_survive_a_restart_with_the_slow_record() {
    let path = std::env::temp_dir().join(format!("vw-history-{}.json", Uuid::new_v4()));
    let store = DiagnosticsStore::with_history(path.clone());
    let replies = ReplyChecks {
        checked: 2,
        removed: 1,
    };
    let mut checks = EchoChecks {
        checked: 1,
        replaced: 1,
    };
    checks.add(EchoChecks {
        checked: 1,
        replaced: 0,
    });
    for (attempt, ms, echo) in [
        (1, 3_000, Some(checks)),
        (2, 700, Some(EchoChecks::default())),
        // Not recognized while speaking: not counted.
        (3, 700, None),
    ] {
        let mut report = SessionMetrics::new(
            Uuid::new_v4(),
            attempt,
            DiagnosticModel::Standard,
            Instant::now(),
        )
        .finish(Outcome::SentUnverified);
        report.timings.stop_to_complete_ms = Some(ms);
        report.echo_checks = echo;
        report.reply_checks = (attempt == 1).then_some(replies);
        store.completed(report);
    }
    let restarted = DiagnosticsStore::with_history(path.clone()).snapshot();
    assert!(restarted.echo.since > 0);
    assert_eq!(restarted.echo.recordings, 2);
    assert_eq!(restarted.echo.checks, checks);
    assert_eq!(restarted.recent_slow[0].echo_checks, Some(checks));
    assert!(restarted.replies.since > 0);
    assert_eq!(restarted.replies.checks, replies);
    assert_eq!(restarted.recent_slow[0].reply_checks, Some(replies));
    // A file from before the counts starts them at zero.
    std::fs::write(&path, br#"{"schema_version":1,"errors":[],"slow":[]}"#).unwrap();
    let older = DiagnosticsStore::with_history(path.clone()).snapshot();
    let _ = std::fs::remove_file(&path);
    assert_eq!(older.echo, EchoStats::default());
    assert_eq!(older.replies, ReplyStats::default());
}

#[test]
fn recent_errors_slow_recordings_and_gaps_survive_a_restart() {
    let path = std::env::temp_dir().join(format!("vw-history-{}.json", Uuid::new_v4()));
    let store = DiagnosticsStore::with_history(path.clone());
    let memory = MemoryState {
        load_percent: 92,
        available_mb: 1_200,
        commit_percent: 90,
        commit_free_mb: Some(1_800),
    };
    let peak = PeakDetail {
        peak_at_ms: 31_250,
        peak_db: 0,
        near_full: 3,
        near_full_bursts: 1,
        xruns: 0,
        near_gap: false,
    };
    let hold = MemoryHold {
        at_end: true,
        free_mb: 4_500,
        needed_free_mb: 5_860,
        model_mb: 3_300,
        commit_free_mb: Some(9_000),
        needed_commit_mb: 3_072,
    };
    let microphone = Microphone {
        kind: MicrophoneKind::Usb,
        key: 7,
    };
    for attempt in 1..=7 {
        store.failed(FailureReport {
            attempt,
            stage: FailureStage::CaptureStream,
            code: FailureCode::AudioStream,
            backend_kind: Some(BackendKind::Xrun),
            fault_position: Some(FaultPosition {
                callback: 40,
                audio_ms: 800,
                xruns: 2,
                later_faults: 1,
                fault_wait_ms: Some(64),
            }),
            memory: Some(memory),
            gpu: None,
            cloud_fallback: None,
            cloud_attempts: None,
            peak: Some(peak),
            memory_hold: Some(hold),
            microphone: Some(microphone),
        });
    }
    let mut slow =
        SessionMetrics::new(Uuid::new_v4(), 8, DiagnosticModel::Standard, Instant::now())
            .finish(Outcome::SentUnverified);
    slow.timings.stop_to_complete_ms = Some(5_767);
    slow.memory_start = Some(memory);
    slow.capture_callbacks = Some(500);
    slow.startup_xruns = Some(1);
    slow.audio_gap = Some(true);
    slow.peak = Some(peak);
    slow.memory_hold = Some(hold);
    slow.microphone = Some(microphone);
    // A cloud request that stalled: where it stopped is kept with the slow recording.
    slow.cloud_fallback = Some(crate::cloud::CloudError::Timeout);
    slow.local_used = Some(true);
    slow.timings.handoff_ms = Some(2_150);
    slow.stopped_during = Some(StopDuring::Rescue);
    slow.stop_waits = Some(StopWaits {
        part_ms: 250,
        rescue_ms: 1_900,
        guess_ms: 0,
    });
    slow.callback_wait_ms = Some(48);
    slow.cloud_drafts = Some(vec![CloudDraft {
        service: "openai".into(),
        model: "a-model".into(),
        ms: 200,
        ok: false,
        fallback: false,
        model_gone: true,
    }]);
    let mut stalled = crate::cloud::CloudTrace::default();
    stalled.model = "whisper-large-v3".into();
    stalled.send_ms = Some(3_000);
    stalled.stopped_in = Some(crate::cloud::Step::Send);
    stalled.abandoned = true;
    slow.cloud_attempts = Some(vec![stalled]);
    store.completed(slow);
    // A recording that failed with too many gaps at the start, counted apart (N-11).
    let mut failed = SessionMetrics::new(
        Uuid::new_v4(),
        10,
        DiagnosticModel::Standard,
        Instant::now(),
    )
    .finish(Outcome::Failed);
    failed.memory_start = Some(memory);
    failed.capture_callbacks = Some(3);
    failed.capture_fault = Some(CaptureFault::StartupGaps);
    store.completed(failed);
    let mut quick =
        SessionMetrics::new(Uuid::new_v4(), 9, DiagnosticModel::Standard, Instant::now())
            .finish(Outcome::SentUnverified);
    quick.timings.stop_to_complete_ms = Some(700);
    store.completed(quick);

    let restarted = DiagnosticsStore::with_history(path.clone()).snapshot();
    let _ = std::fs::remove_file(&path);
    // Newest first, at most five, marked as from before the restart.
    assert_eq!(restarted.recent_errors.len(), HISTORY_LIMIT);
    assert_eq!(restarted.recent_errors[0].report.attempt, 7);
    // Errors after the first fatal one are kept with it (review 2026-12-10, C3-07).
    assert_eq!(
        restarted.recent_errors[0]
            .report
            .fault_position
            .map(|position| position.later_faults),
        Some(1)
    );
    assert!(restarted
        .recent_errors
        .iter()
        .all(|record| record.earlier_run));
    assert_eq!(restarted.recent_slow.len(), 1);
    assert_eq!(restarted.recent_slow[0].stop_to_complete_ms, 5_767);
    let kept = &restarted.recent_slow[0];
    assert_eq!(kept.cloud_fallback, Some(crate::cloud::CloudError::Timeout));
    assert_eq!(kept.local_used, Some(true));
    assert!(kept.draft_model_gone);
    // Where the stop waited and how long the capture thread waited (2026-12-22).
    assert_eq!(kept.handoff_ms, Some(2_150));
    assert_eq!(kept.stopped_during, Some(StopDuring::Rescue));
    assert_eq!(
        kept.stop_waits,
        Some(StopWaits {
            part_ms: 250,
            rescue_ms: 1_900,
            guess_ms: 0,
        })
    );
    assert_eq!(kept.callback_wait_ms, Some(48));
    assert_eq!(
        restarted.recent_errors[0]
            .report
            .fault_position
            .and_then(|position| position.fault_wait_ms),
        Some(64)
    );
    // The committed memory left is kept with errors and slow recordings (2026-12-15).
    assert_eq!(restarted.recent_errors[0].report.memory, Some(memory));
    assert_eq!(
        kept.memory.and_then(|kept| kept.commit_free_mb),
        Some(1_800)
    );
    // Where the loudest moment was is kept with both (2026-12-18).
    assert_eq!(restarted.recent_errors[0].report.peak, Some(peak));
    assert_eq!(kept.peak, Some(peak));
    // Why the local-AI punctuation was held back is kept with both (2026-12-18).
    assert_eq!(restarted.recent_errors[0].report.memory_hold, Some(hold));
    assert_eq!(kept.memory_hold, Some(hold));
    let trace = &kept.cloud_attempts.as_ref().expect("cloud steps kept")[0];
    assert_eq!(trace.stopped_in, Some(crate::cloud::Step::Send));
    assert!(trace.abandoned);
    assert_eq!(
        restarted.gaps.bands[2],
        GapBand {
            recordings: 2,
            start_gaps: 1,
            mid_gaps: 1,
            start_failures: 1,
            other_faults: 0,
        }
    );
    assert!(restarted.gaps.since > 0);
    // Which microphone it was is kept with both, and the gaps are counted for each.
    assert_eq!(
        restarted.recent_errors[0].report.microphone,
        Some(microphone)
    );
    assert_eq!(kept.microphone, Some(microphone));
    let counted = &restarted.microphones.microphones;
    assert_eq!(counted.len(), 1);
    assert_eq!((counted[0].microphone, counted[0].number), (microphone, 1));
    assert_eq!(
        (counted[0].gaps.start_gaps, counted[0].gaps.mid_gaps),
        (1, 1)
    );
    // The session's own counts and last error start afresh.
    assert!(restarted.last_error.is_none());
    assert_eq!(restarted.summary.attempts, 0);
}

#[test]
fn microphones_of_a_kind_are_numbered_and_the_longest_unused_is_forgotten() {
    let report = |kind, key| AttemptReport {
        microphone: Some(Microphone { kind, key }),
        startup_xruns: Some(1),
        ..AttemptReport::default()
    };
    let mut stats = MicrophoneStats::default();
    stats.count(&AttemptReport::default(), 1);
    assert_eq!(stats, MicrophoneStats::default(), "unknown: not counted");
    stats.count(&report(MicrophoneKind::Usb, 1), 10);
    stats.count(&report(MicrophoneKind::Usb, 2), 11);
    stats.count(&report(MicrophoneKind::BuiltIn, 3), 12);
    stats.count(&report(MicrophoneKind::Usb, 1), 13);
    let shown: Vec<_> = stats
        .microphones
        .iter()
        .map(|entry| (entry.microphone.key, entry.number, entry.gaps.start_gaps))
        .collect();
    assert_eq!(shown, [(1, 1, 2), (2, 2, 1), (3, 1, 1)]);
    for key in 4..=MAX_MICROPHONES as u32 + 1 {
        stats.count(&report(MicrophoneKind::Usb, key), 20 + u64::from(key));
    }
    assert_eq!(stats.microphones.len(), MAX_MICROPHONES);
    // Number 2 had not been used for the longest; the others keep their numbers.
    let first = &stats.microphones[0];
    assert_eq!((first.microphone.key, first.number), (1, 1));
    assert!(stats.microphones.iter().all(|m| m.microphone.key != 2));
}

fn a_failure(attempt: u64) -> FailureReport {
    FailureReport {
        attempt,
        stage: FailureStage::CaptureStream,
        code: FailureCode::AudioStream,
        backend_kind: None,
        fault_position: None,
        memory: None,
        gpu: None,
        cloud_fallback: None,
        cloud_attempts: None,
        peak: None,
        memory_hold: None,
        microphone: None,
    }
}

#[test]
fn a_broken_history_is_set_aside_and_said_and_a_changed_record_is_skipped() {
    let folder = std::env::temp_dir().join(format!("vw-history-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("diagnostics-history.json");

    std::fs::write(&path, b"{ not json").unwrap();
    let store = DiagnosticsStore::with_history(path.clone());
    assert_eq!(
        store.snapshot().history_problem,
        Some(HistoryProblem::Unreadable)
    );
    let aside = |folder: &std::path::Path| {
        std::fs::read_dir(folder)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("diagnostics-history.broken-")
            })
            .count()
    };
    assert_eq!(aside(&folder), 1);
    // The next save writes a fresh file; the problem from the start stays shown.
    let saved = store.failed(a_failure(1));
    assert_eq!(saved.history_problem, Some(HistoryProblem::Unreadable));
    assert_eq!(
        DiagnosticsStore::with_history(path.clone())
            .snapshot()
            .history_problem,
        None
    );

    // A file from a newer version is neither read nor written over (C2-07).
    let future = br#"{"schema_version": 99, "errors": []}"#;
    std::fs::write(&path, future).unwrap();
    let newer = DiagnosticsStore::with_history(path.clone());
    assert_eq!(
        newer.snapshot().history_problem,
        Some(HistoryProblem::Newer)
    );
    let _ = newer.failed(a_failure(2));
    assert_eq!(std::fs::read(&path).unwrap(), future);
    assert_eq!(aside(&folder), 1);

    // One record a later version changed is skipped; the others are kept.
    let good = serde_json::to_value(ErrorRecord {
        at: 1,
        earlier_run: false,
        report: a_failure(5),
    })
    .unwrap();
    let mut changed = good.clone();
    changed["report"]["code"] = serde_json::json!("a_code_from_the_future");
    let file = serde_json::json!({ "errors": [changed, good] });
    std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
    let kept = DiagnosticsStore::with_history(path.clone()).snapshot();
    assert_eq!(kept.history_problem, None);
    assert_eq!(kept.recent_errors.len(), 1);
    assert_eq!(kept.recent_errors[0].report.attempt, 5);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_history_that_cannot_be_written_is_said_until_a_save_succeeds() {
    let folder = std::env::temp_dir().join(format!("vw-history-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&folder).unwrap();
    // A file where the history's folder should be: nothing can be written under it.
    let blocker = folder.join("blocked");
    std::fs::write(&blocker, b"").unwrap();
    let store = DiagnosticsStore::with_history(blocker.join("diagnostics-history.json"));
    assert_eq!(store.snapshot().history_problem, None);
    let failed = store.failed(a_failure(1));
    assert_eq!(failed.history_problem, Some(HistoryProblem::NotSaved));
    assert_eq!(failed.recent_errors.len(), 1);
    std::fs::remove_file(&blocker).unwrap();
    assert_eq!(store.failed(a_failure(2)).history_problem, None);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn summary_counts_paths_reasons_and_bounded_duration_statistics() {
    let store = DiagnosticsStore::default();
    let report = |path, reason, outcome, ms| {
        let mut report =
            SessionMetrics::new(Uuid::new_v4(), 1, DiagnosticModel::Standard, Instant::now())
                .finish(outcome);
        report.recognition_path = path;
        report.fallback_reason = reason;
        report.timings.stop_to_complete_ms = ms;
        report
    };
    for ms in 1..=60_u64 {
        store.completed(report(
            Some(RecognitionPath::Short),
            None,
            Outcome::SentUnverified,
            Some(ms * 10),
        ));
    }
    // An empty result is neither delivered nor failed, and its time is not counted.
    store.completed(report(
        Some(RecognitionPath::ShortFallback),
        Some(FallbackReason::NoSpeech),
        Outcome::Empty,
        Some(99_999),
    ));
    store.completed(report(
        Some(RecognitionPath::ShortFallback),
        Some(FallbackReason::NoSpeech),
        Outcome::Failed,
        None,
    ));
    let summary = store.snapshot().summary;
    assert_eq!(summary.attempts, 62);
    assert_eq!((summary.delivered, summary.failed), (60, 1));
    assert_eq!(summary.empty, 1);
    assert_eq!(
        store.snapshot().last_empty.map(|empty| empty.attempt),
        Some(1)
    );
    assert_eq!(
        (summary.fast_path, summary.fallback, summary.full_path),
        (60, 2, 0)
    );
    assert_eq!(
        summary.fallback_reasons,
        vec![ReasonCount {
            reason: FallbackReason::NoSpeech,
            count: 2
        }]
    );
    // Only the 50 most recent delivered durations (110..=600 ms) are kept.
    let stats = summary.stop_to_complete.unwrap();
    assert_eq!(stats.count, 50);
    assert_eq!(stats.max_ms, 600);
    assert_eq!(stats.median_ms, 360);
    assert_eq!(stats.p90_ms, 550);
}

#[test]
fn cloud_drafts_are_summarized_per_model_with_times_of_successes_only() {
    let store = DiagnosticsStore::default();
    let draft = |service: &str, ms, ok| CloudDraft {
        service: service.into(),
        model: format!("{service}-model"),
        ms,
        ok,
        fallback: false,
        model_gone: false,
    };
    for drafts in [
        vec![
            draft("openai", 1_800, true),
            draft("anthropic", 2_400, true),
        ],
        vec![
            draft("openai", 2_000, true),
            draft("anthropic", 60_000, false),
        ],
        vec![draft("openai", 1_600, true)],
    ] {
        let mut report =
            SessionMetrics::new(Uuid::new_v4(), 1, DiagnosticModel::Standard, Instant::now())
                .finish(Outcome::SentUnverified);
        report.cloud_drafts = Some(drafts);
        store.completed(report);
    }
    let cloud = store.snapshot().summary.cloud;
    assert_eq!(cloud.len(), 2);
    let openai = &cloud[0];
    assert_eq!(
        (openai.service.as_str(), openai.ok, openai.failed),
        ("openai", 3, 0)
    );
    let time = openai.time.unwrap();
    assert_eq!((time.count, time.median_ms, time.max_ms), (3, 1_800, 2_000));
    let anthropic = &cloud[1];
    assert_eq!((anthropic.ok, anthropic.failed), (1, 1));
    // The failed attempt's time is not mixed into the speed.
    assert_eq!(anthropic.time.unwrap().max_ms, 2_400);
}
