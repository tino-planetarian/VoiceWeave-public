//! Typing or copying a result, the stop notes told with it, and failure records.

use super::*;

pub(super) enum Transcription {
    Completed(Result<crate::worker::TranscriptionResult, crate::worker::WorkerError>),
    Cancelled,
    Disconnected,
}

pub(super) const STOP_NONE: u8 = 0;
pub(super) const STOP_MAX_DURATION: u8 = 1;
pub(super) const STOP_GAP: u8 = 2;
pub(super) const STOP_LOCKED: u8 = 3;
pub(super) const STOP_RESUMED: u8 = 4;

/// The last part of a recording counts down on the indicator, so the automatic stop does
/// not come as a surprise.
pub(super) const COUNTDOWN_SECONDS: u64 = 30;

/// The lock screen is shown (or another secure desktop): no recording starts.
pub(super) static SCREEN_LOCKED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Called by the lock screen watcher at every tick.
pub fn set_screen_locked(locked: bool) {
    SCREEN_LOCKED.store(locked, Ordering::Release);
}

/// The recording stopped without the user pressing anything, with audio to recognize.
/// Esc cancels from the start of a recording until the text is ready: recording,
/// recognition and the AI's draft, whether the recording was stopped by hand or by itself
/// (decided 2026-12-08; before, only while recording, and recognition after a manual stop
/// could be cancelled only from the tray). Not while the text is being entered, and not
/// when idle: then Esc belongs to the other programs.
pub(super) fn escape_wanted(session: &SessionState) -> bool {
    matches!(
        session,
        SessionState::StartingCapture(_)
            | SessionState::Recording(_)
            | SessionState::StoppingCapture(_)
            | SessionState::Transcribing(_)
    )
}

/// The recording was cancelled while recognition of a part was awaited: no rescue,
/// preview or AI punctuation for it.
pub(super) fn stream_cancelled(session: &SessionState) -> bool {
    matches!(
        session,
        SessionState::CancellingCapture(_) | SessionState::Idle
    )
}

pub(super) fn stopped_by_itself(reason: CaptureStopReason) -> bool {
    matches!(
        reason,
        CaptureStopReason::MaxDuration | CaptureStopReason::Gap
    )
}

/// A failed recording's first fatal error was a gap after the start-up window (0.1 s of
/// audio). Decided by that first error alone: an error after it, of another kind or
/// in another place, does not change the class (review 2026-12-10, C3-07).
pub(super) fn mid_recording_gap(
    reason: CaptureStopReason,
    diagnostics: &crate::recording::CaptureDiagnostics,
) -> bool {
    reason == CaptureStopReason::Gap
        || diagnostics.first_fault == Some(crate::audio::FirstFault::MidGap)
}

/// A failed recording that was not a gap in the middle: more gaps at the start than
/// tolerated, or another stream error (review 2026-12, N-11).
pub(super) fn capture_fault(
    diagnostics: &crate::recording::CaptureDiagnostics,
) -> crate::diagnostics::CaptureFault {
    // Decided by the first fatal error, not by the last error's kind and the count of
    // tolerated gaps (review 2026-12-09, C2-11).
    if diagnostics.first_fault == Some(crate::audio::FirstFault::StartupGaps) {
        crate::diagnostics::CaptureFault::StartupGaps
    } else {
        crate::diagnostics::CaptureFault::Other
    }
}

/// The outcome message for a session whose recording stopped by itself, if any.
pub(super) fn stop_outcome_message(note: u8, outcome: &DeliveryOutcome) -> Option<String> {
    let reason = match note {
        STOP_MAX_DURATION => "300秒の上限で録音が自動的に止まりました",
        STOP_GAP => "録音中に音声が途切れたため、録音を止めました",
        STOP_LOCKED => "画面がロックされたため、録音・入力を止めました",
        STOP_RESUMED => "スリープから復帰したため、録音・入力を止めました",
        _ => return None,
    };
    // Stopped by the PC, not the user: a cancel it caused is said with the reason.
    let by_pc = matches!(note, STOP_LOCKED | STOP_RESUMED);
    let copied = if note == STOP_GAP {
        "途切れるまでの部分をクリップボードにコピーしました（入力はしていません）。確かめてからCtrl+Vで貼り付けてください"
    } else if note == STOP_MAX_DURATION {
        "そこまでの内容をコピーしました（入力はしていません）。確かめてからCtrl+Vで貼り付けてください"
    } else {
        "結果はクリップボードにコピーしました（入力はしていません）。確かめてからCtrl+Vで貼り付けてください"
    };
    let tail = match outcome {
        // The keys were sent; whether the window took them is not known (review 2026-12,
        // N-14). Only the time limit types: the others are copy-only.
        DeliveryOutcome::SentUnverified if note == STOP_MAX_DURATION => {
            "。そこまでの内容の貼り付けを実行しました。入力されたか確かめてください"
        }
        DeliveryOutcome::SentUnverified => return None,
        // Something else is on the clipboard now: pasting it would enter that, not this
        // result (review 2026-12-09, C2-06).
        DeliveryOutcome::CopiedOnly(CopiedReason::ClipboardChanged) => {
            "。クリップボードが別の内容に変わったため、入力していません（クリップボードの内容は今回の結果ではありません）。直前の結果は再入力のショートカットで入力できます"
        }
        DeliveryOutcome::CopiedOnly(CopiedReason::Cancelled) if !by_pc => return None,
        DeliveryOutcome::CopiedOnly(_) => return Some(format!("{reason}。{copied}")),
        DeliveryOutcome::Cancelled if !by_pc => return None,
        DeliveryOutcome::Cancelled => {
            "。直前の結果は保持しています（再入力のショートカットで入力できます）"
        }
        // Neither typed nor copied: the reason for the stop is still said.
        DeliveryOutcome::ClipboardUnavailable => {
            "が、結果を入力・コピーできませんでした。直前の結果は保持しています（再入力のショートカットで入力できます）"
        }
        // Copied, then the keys failed part way: some may have arrived.
        DeliveryOutcome::SendFailed(_) => {
            "。結果はクリップボードにありますが、貼り付けの送信が途中で失敗しました。入力先を確かめてから、必要ならCtrl+Vで貼り付けてください。直前の結果は保持しています"
        }
    };
    Some(format!("{reason}{tail}"))
}

pub(super) async fn deliver(
    app: &App,
    text: String,
    target: Option<Target>,
    cancellation: Arc<AtomicU64>,
    expected_generation: u64,
    session: &SessionFlags,
) -> Result<DeliveryOutcome, ()> {
    let copy_only = session.copy_only();
    let target = target.filter(|_| !copy_only);
    let hotkey_app = app.clone();
    let outcome = tokio::task::spawn_blocking(move || {
        // Esc goes back to the window being typed into before any key is sent, not at
        // the pipeline's next tick (review 2026-12-09, C2-04).
        let released = hotkey_app
            .hotkeys()
            .and_then(|service| service.release_escape_now());
        (
            released,
            hotkey_app.deliver(&text, target, &cancellation, expected_generation),
        )
    })
    .await
    .map(|(released, outcome)| {
        // Counted, kept across restarts (review 2026-12-10, C3-02).
        if let Some(result) = released {
            let state = app.diagnostics().escape_released(result);
            app.emit_to("main", "diagnostics", state);
        }
        outcome
    });
    if let Some(message) = outcome
        .as_ref()
        .ok()
        .and_then(|outcome| stop_outcome_message(session.note(), outcome))
    {
        outcome_notice(app, &message);
        return outcome.map_err(|_| ());
    }
    match &outcome {
        Ok(DeliveryOutcome::Cancelled) => {
            outcome_notice(app, "入力を取り消しました。直前の結果は保持しています")
        }
        // Said once the indicator closes, at most every ten minutes, and never in place of a
        // warning this recording already gave (review 2026-12, G-10): then the ten minutes
        // are not used up either.
        Ok(DeliveryOutcome::SentUnverified) => match (!crate::overlay::outcome_given())
            .then(crate::memory_apps::advice_now)
            .flatten()
        {
            Some(advice) => outcome_notice(app, advice),
            None => notice(app, "貼り付けを実行しました"),
        },
        Ok(DeliveryOutcome::CopiedOnly(CopiedReason::Cancelled)) => outcome_notice(
            app,
            "入力を取り消しました。結果はクリップボードと直前の結果にあります",
        ),
        Ok(DeliveryOutcome::CopiedOnly(CopiedReason::NoTarget)) if copy_only => outcome_notice(
            app,
            "結果をクリップボードにコピーしました（入力はしていません）。確かめてからCtrl+Vで貼り付けてください",
        ),
        // Something else is on the clipboard now: Ctrl+V would enter that (review
        // 2026-12-09, C2-06).
        Ok(DeliveryOutcome::CopiedOnly(CopiedReason::ClipboardChanged)) => outcome_notice(
            app,
            "クリップボードが別の内容に変わったため、入力していません（クリップボードの内容は今回の結果ではありません）。直前の結果は再入力のショートカットで入力できます",
        ),
        Ok(DeliveryOutcome::CopiedOnly(_)) => outcome_notice(
            app,
            "入力先が変わったため、入力せずに結果をコピーしました。確かめてからCtrl+Vで貼り付けてください",
        ),
        Ok(DeliveryOutcome::ClipboardUnavailable) => outcome_notice(
            app,
            "クリップボードを使用できません。直前の結果は保持しています",
        ),
        // Copied first, then the keys failed part way: some may have arrived.
        Ok(DeliveryOutcome::SendFailed(_)) => outcome_notice(
            app,
            "貼り付けの送信が途中で失敗しました。入力先を確かめてから、必要ならCtrl+Vで貼り付けてください（結果はクリップボードと直前の結果にあります）",
        ),
        Err(_) => outcome_notice(app, "入力処理を完了できませんでした"),
    }
    outcome.map_err(|_| ())
}

pub(super) fn diagnostic_failure(
    app: &App,
    metrics: &Option<SessionMetrics>,
    stage: FailureStage,
    code: FailureCode,
    backend_kind: Option<BackendKind>,
) {
    diagnostic_failure_at(app, metrics, stage, code, backend_kind, None);
}

pub(super) fn diagnostic_failure_at(
    app: &App,
    metrics: &Option<SessionMetrics>,
    stage: FailureStage,
    code: FailureCode,
    backend_kind: Option<BackendKind>,
    fault_position: Option<crate::diagnostics::FaultPosition>,
) {
    record_failure(
        app,
        metrics,
        stage,
        code,
        backend_kind,
        fault_position,
        None,
    );
}

pub(super) fn record_failure(
    app: &App,
    metrics: &Option<SessionMetrics>,
    stage: FailureStage,
    code: FailureCode,
    backend_kind: Option<BackendKind>,
    fault_position: Option<crate::diagnostics::FaultPosition>,
    gpu: Option<crate::gpu::GpuMemory>,
) {
    let attempt = metrics.as_ref().map_or(0, |metrics| metrics.report.attempt);
    let state = app.diagnostics().failed(FailureReport {
        attempt,
        stage,
        code,
        backend_kind,
        fault_position,
        memory: diagnostics::MemoryState::now(),
        gpu,
        cloud_fallback: metrics
            .as_ref()
            .and_then(|metrics| metrics.report.cloud_fallback),
        cloud_attempts: metrics
            .as_ref()
            .and_then(|metrics| metrics.report.cloud_attempts.clone()),
        peak: metrics.as_ref().and_then(|metrics| metrics.report.peak),
        memory_hold: metrics
            .as_ref()
            .and_then(|metrics| metrics.report.memory_hold),
    });
    app.emit_to("main", "diagnostics", state);
}

pub(super) fn finish_metrics(
    app: &App,
    metrics: &mut Option<SessionMetrics>,
    id: uuid::Uuid,
    outcome: Outcome,
) {
    if metrics.as_ref().is_some_and(|metrics| metrics.id == id) {
        let report = metrics.take().expect("matched metrics").finish(outcome);
        let state = app.diagnostics().completed(report);
        app.emit_to("main", "diagnostics", state);
    }
}

pub(super) fn delivery_outcome(
    app: &App,
    metrics: &Option<SessionMetrics>,
    result: Result<DeliveryOutcome, ()>,
) -> Outcome {
    match result {
        Ok(DeliveryOutcome::SentUnverified) => Outcome::SentUnverified,
        Ok(DeliveryOutcome::CopiedOnly(CopiedReason::Cancelled))
        | Ok(DeliveryOutcome::Cancelled) => Outcome::Cancelled,
        Ok(DeliveryOutcome::CopiedOnly(_)) => Outcome::CopiedOnly,
        other => {
            let code = match other {
                Ok(DeliveryOutcome::ClipboardUnavailable) => FailureCode::ClipboardUnavailable,
                Ok(DeliveryOutcome::SendFailed(_)) => FailureCode::SendFailed,
                _ => FailureCode::DeliveryTask,
            };
            diagnostic_failure(app, metrics, FailureStage::Delivery, code, None);
            Outcome::Failed
        }
    }
}

pub(super) async fn copy_last_result(
    app: &App,
    text: String,
    cancellation: Arc<AtomicU64>,
    expected_generation: u64,
) {
    // A missing target makes the input service copy only; no SendInput path is reachable.
    let copier = app.clone();
    let outcome = tokio::task::spawn_blocking(move || {
        copier.deliver(&text, None, &cancellation, expected_generation)
    })
    .await;
    match outcome {
        Ok(DeliveryOutcome::CopiedOnly(CopiedReason::NoTarget)) => notice(
            app,
            "直前の結果をコピーしました。必要な場所へ手動で貼り付けてください",
        ),
        Ok(DeliveryOutcome::CopiedOnly(CopiedReason::Cancelled)) => {
            notice(app, "取消前にコピー済みです。直前の結果も保持しています")
        }
        Ok(DeliveryOutcome::Cancelled) => notice(app, "コピーを取り消しました"),
        Ok(DeliveryOutcome::CopiedOnly(CopiedReason::ClipboardChanged)) => {
            notice(app, "コピー後にクリップボードが変わった可能性があります")
        }
        Ok(DeliveryOutcome::ClipboardUnavailable) | Err(_) => {
            notice(app, "クリップボードへコピーできませんでした")
        }
        Ok(_) => notice(app, "コピーの結果を確認できませんでした"),
    }
}
