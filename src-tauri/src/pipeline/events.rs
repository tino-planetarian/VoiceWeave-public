//! What happens on each event from the microphone: recognition, polishing and delivery of a recording.

use super::*;

pub(super) struct PipelineContext<'a> {
    pub(super) app: &'a App,
    pub(super) metrics: &'a mut Option<SessionMetrics>,
    pub(super) capture: &'a Mutex<CaptureService>,
    pub(super) coordinator: &'a mut Coordinator,
    pub(super) worker: &'a mut RuntimeEngine,
    pub(super) hotkeys: &'a mut mpsc::Receiver<PipelineCommand>,
    pub(super) phase: &'a Phase,
    pub(super) overlay: &'a Overlay,
    pub(super) cancellation: &'a Arc<AtomicU64>,
    pub(super) expected_generation: u64,
    /// Set when this recording was started with the polish shortcut.
    pub(super) polish: Option<crate::settings::PolishSettings>,
    /// Set when this recording was started with the compose key.
    pub(super) compose: Option<ComposeSession>,
    /// Set when this recording was started with the English shortcut.
    pub(super) english: bool,
    /// The local AI was to punctuate this recording when it started (and was loaded).
    pub(super) ai_punctuation: bool,
    /// Parts already recognized while the user was speaking.
    pub(super) stream: Option<crate::streaming::StreamState>,
    /// What the screen showed when the recording started (that option only).
    pub(super) screen: crate::screen::ScreenRead,
    /// This session's copy-only flag and stop note.
    pub(super) session: &'a SessionFlags,
    /// Set when a cancelled recognition cleared the worker: the main loop prepares it
    /// again once idle.
    pub(super) reprepare: &'a mut bool,
}

pub(super) async fn on_capture_event(event: CaptureEvent, context: PipelineContext<'_>) -> bool {
    let PipelineContext {
        app,
        metrics,
        capture,
        coordinator,
        worker,
        hotkeys,
        phase,
        overlay,
        cancellation,
        expected_generation,
        polish,
        compose,
        english,
        ai_punctuation: ai_punctuation_planned,
        stream,
        screen,
        session,
        reprepare,
    } = context;
    match event {
        CaptureEvent::PreferredDeviceMissing(_) => {
            notice(
                app,
                "選択したマイクが見つからないため、既定のマイクで録音します",
            );
        }
        CaptureEvent::Started(id) => {
            if let Some(metrics) = metrics.as_mut().filter(|metrics| metrics.id == id) {
                metrics.started();
            }
            match coordinator.capture_started(id) {
                Action::StopCapture(id) => {
                    if capture.lock().expect("capture lock").stop(id).is_err() {
                        coordinator.cancel();
                        coordinator.engine = EngineState::Unavailable;
                        phase.unavailable();
                        notice(app, "録音を停止できませんでした");
                        diagnostic_failure(
                            app,
                            metrics,
                            FailureStage::CaptureStop,
                            FailureCode::AudioDispatch,
                            None,
                        );
                        finish_metrics(app, metrics, id, Outcome::Failed);
                        return false;
                    }
                }
                Action::CancelCapture(id) => {
                    if capture.lock().expect("capture lock").cancel(id).is_err() {
                        coordinator.cancel();
                        coordinator.engine = EngineState::Unavailable;
                        phase.unavailable();
                        notice(app, "録音を取り消せませんでした");
                        diagnostic_failure(
                            app,
                            metrics,
                            FailureStage::CaptureStop,
                            FailureCode::AudioDispatch,
                            None,
                        );
                        finish_metrics(app, metrics, id, Outcome::Failed);
                        return false;
                    }
                }
                Action::None => {
                    if let SessionState::Recording(session) = &coordinator.session {
                        if overlay
                            .show(
                                session.target,
                                live_preview_enabled(app) && !english,
                                cloud_mode(app),
                                english,
                            )
                            .is_err()
                        {
                            notice(app, "録音中表示を出せませんでした");
                            diagnostic_failure(
                                app,
                                metrics,
                                FailureStage::Overlay,
                                FailureCode::OverlayUnavailable,
                                None,
                            );
                        }
                    }
                    notice(app, "録音中です。もう一度押すと停止します");
                }
                _ => {}
            }
        }
        CaptureEvent::StartFailed(id, error) => {
            if coordinator.capture_failed(id) {
                overlay.hide();
                let (code, backend_kind) = error.diagnostic();
                diagnostic_failure(app, metrics, FailureStage::CaptureStart, code, backend_kind);
                if let Some(metrics) = metrics.as_mut() {
                    metrics.started();
                }
                finish_metrics(app, metrics, id, Outcome::Failed);
                notice(
                    app,
                    "マイクから録音を開始できませんでした。設定の「診断」タブを確認してください",
                );
            }
        }
        CaptureEvent::Stopped {
            session_id: id,
            reason,
            diagnostics,
            result,
        } => {
            if let Some(metrics) = metrics.as_mut().filter(|metrics| metrics.id == id) {
                metrics.capture_finished(diagnostics.timings.began);
                metrics.report.timings.stream_stop_ms = Some(diagnostics.timings.stream_stop_ms);
                metrics.report.timings.conversion_ms = Some(diagnostics.timings.conversion_ms);
                metrics.report.startup_xruns = Some(diagnostics.startup_xruns);
                metrics.report.capture_callbacks = Some(diagnostics.callbacks);
                metrics.report.callback_wait_ms = Some(diagnostics.longest_wait_ms);
                // The capture thread finished the stop when it sent this event; the
                // main loop takes it once recognition while speaking is done.
                metrics.report.timings.handoff_ms = Some(
                    diagnostics::elapsed_ms(diagnostics.timings.began).saturating_sub(
                        diagnostics.timings.stream_stop_ms + diagnostics.timings.conversion_ms,
                    ),
                );
                metrics.report.input_frames = Some(diagnostics.frames);
                if let Ok(audio) = &result {
                    metrics.report.timings.audio_duration_ms =
                        Some(audio.samples.len() as u64 / 16);
                    metrics.report.loudness = Some(diagnostics::loudness(&audio.samples));
                    metrics.report.peak = audio.peak;
                }
            }
            if matches!(&coordinator.session, SessionState::CancellingCapture(session) if session.id == id)
            {
                coordinator.capture_failed(id);
                overlay.hide();
                notice(app, "録音を取り消しました");
                finish_metrics(app, metrics, id, Outcome::Cancelled);
                phase.follow(coordinator);
                return true;
            }
            // A recording that stopped by itself (the limit, or a gap in the middle) moves
            // on like a manual stop. Without this a gap left the session "recording": its
            // audio was dropped and the next F8 was refused (review 2026-12, N-01/G-01).
            if stopped_by_itself(reason) && coordinator.capture_auto_stop(id) {
                overlay.transcribing();
            }
            if reason == CaptureStopReason::Fault || result.is_err() {
                // Counted as a gap in the middle only when it was one: not more gaps at
                // the start than tolerated, which fail before any speech (N-11/G-03).
                if let Some(metrics) = metrics.as_mut().filter(|metrics| metrics.id == id) {
                    if mid_recording_gap(reason, &diagnostics) {
                        metrics.report.audio_gap = Some(true);
                    } else if reason == CaptureStopReason::Fault {
                        metrics.report.capture_fault = Some(capture_fault(&diagnostics));
                    }
                }
                if coordinator.capture_failed(id) {
                    overlay.hide();
                    let (code, _) = result
                        .as_ref()
                        .err()
                        .copied()
                        .unwrap_or(crate::audio::AudioError::CaptureFailed)
                        .diagnostic();
                    diagnostic_failure_at(
                        app,
                        metrics,
                        if reason == CaptureStopReason::Fault {
                            FailureStage::CaptureStream
                        } else {
                            FailureStage::CaptureStop
                        },
                        code,
                        if code == FailureCode::AudioStream {
                            diagnostics.stream_error_kind
                        } else {
                            None
                        },
                        diagnostics
                            .fault_position
                            .map(
                                |(callback, audio_ms, xruns)| crate::diagnostics::FaultPosition {
                                    callback,
                                    audio_ms,
                                    xruns,
                                    later_faults: diagnostics.later_faults,
                                    fault_wait_ms: diagnostics.fault_wait_ms,
                                },
                            ),
                    );
                    finish_metrics(app, metrics, id, Outcome::Failed);
                    notice(app, "録音中に問題が発生しました。設定の「診断」タブを確認してください。入力は行いません");
                }
                phase.follow(coordinator);
                return true;
            }
            let Ok(audio) = result else { return true };
            if cancellation.load(Ordering::Acquire) != expected_generation {
                if coordinator.capture_failed(id) {
                    overlay.hide();
                    notice(app, "録音を取り消しました");
                    finish_metrics(app, metrics, id, Outcome::Cancelled);
                }
                phase.follow(coordinator);
                return true;
            }
            if !coordinator.capture_stopped(id, true) {
                return true;
            }
            phase.follow(coordinator);
            if reason == CaptureStopReason::Gap || audio.mid_xrun {
                // Words near the gap may be missing: the result is only copied, never
                // typed, so the user reads it before pasting. Kept as the last error so
                // the diagnostics still show where the gap happened.
                session.keep_copy_only(STOP_GAP);
                if let Some(metrics) = metrics.as_mut().filter(|metrics| metrics.id == id) {
                    metrics.report.audio_gap = Some(true);
                }
                diagnostic_failure_at(
                    app,
                    metrics,
                    FailureStage::CaptureStream,
                    FailureCode::AudioStream,
                    diagnostics.stream_error_kind,
                    diagnostics
                        .fault_position
                        .map(
                            |(callback, audio_ms, xruns)| crate::diagnostics::FaultPosition {
                                callback,
                                audio_ms,
                                xruns,
                                later_faults: diagnostics.later_faults,
                                fault_wait_ms: diagnostics.fault_wait_ms,
                            },
                        ),
                );
                notice(app, "録音中に音声が途切れたため、録音を止めました。途切れるまでの部分を認識し、入力はせずクリップボードにコピーします");
            } else if reason == CaptureStopReason::MaxDuration {
                session.stopped_for(STOP_MAX_DURATION);
                notice(app, "300秒の上限で録音を停止しました。認識中です");
            } else {
                notice(app, "録音を停止しました。認識中です");
            }
            if diagnostics.startup_xruns > 0 || audio.startup_xrun {
                outcome_notice(app, "録音開始時に音声の欠落があった可能性があります");
            }
            let cloud = cloud_mode(app);
            let generation = if cloud {
                match &coordinator.session {
                    SessionState::Transcribing(session) => session.worker_generation,
                    _ => worker.generation(),
                }
            } else {
                let Some(active_worker) = worker.handle_mut() else {
                    coordinator.cancel();
                    coordinator.engine = EngineState::Unavailable;
                    overlay.hide();
                    phase.follow(coordinator);
                    diagnostic_failure(
                        app,
                        metrics,
                        FailureStage::Worker,
                        FailureCode::WorkerRemote,
                        None,
                    );
                    finish_metrics(app, metrics, id, Outcome::Failed);
                    return true;
                };
                active_worker.generation()
            };
            // Recognized on Groq: a cancel or failure leaves this PC's engine as it was.
            let mut cloud_used = false;
            let (dictionary, remove_fillers) = text_settings(app);
            let (tidy_numbers, fix_restatements) = spoken_settings(app);
            let dictionary_hints =
                crate::screen::with_hints(crate::dictionary::hints(&dictionary), &screen.terms);
            let worker_started = Instant::now();
            // Recognition while speaking: only the part after the last cut is left.
            let stream_failure = stream.as_ref().and_then(|stream| stream.failure);
            // A stream that gave up after recognizing some parts is not used to finish the
            // recording (the whole audio is recognized instead), but is kept for the
            // rescue: if that fails too, its parts are still copied (R-05).
            let (mut streamed, failed_stream) = match stream {
                Some(stream) if stream.usable() => (Some(stream), None),
                Some(stream) if stream.parts() > 0 => (None, Some(stream)),
                _ => (None, None),
            };
            let (samples, context) = match &streamed {
                Some(stream) => {
                    let start = stream.committed_16k().min(audio.samples.len());
                    (&audio.samples[start..], stream.context())
                }
                None => (&audio.samples[..], String::new()),
            };
            if let Some(metrics) = metrics.as_mut() {
                metrics.report.stream_parts = streamed.as_ref().map(|stream| stream.parts());
                metrics.report.screen_terms =
                    screen_context_enabled(app).then(|| screen.terms.clone());
                metrics.report.stream_rescued = streamed.as_ref().map(|stream| stream.rescued);
                metrics.report.stream_failure = stream_failure.map(str::to_owned);
            }
            let transcription = if cloud {
                // The whole recording, after stop, to Groq; this PC recognizes it too when
                // the cloud is slow or fails (at once when its GPU engine is loaded): the
                // speech is never lost to a bad connection, and a stalled request no longer
                // holds the result (65 s for 7 s of speech, 2026-12-09).
                let outcome = recognize_cloud_first(
                    app,
                    worker,
                    hotkeys,
                    CloudRecording {
                        id,
                        samples: &audio.samples,
                        hints: &dictionary_hints,
                        english,
                    },
                    &Abandon::new(cancellation.clone(), expected_generation),
                )
                .await;
                cloud_used = outcome.cloud_model.is_some();
                if let Some(metrics) = metrics.as_mut() {
                    metrics.report.cloud_attempts =
                        (!outcome.traces.is_empty()).then(|| outcome.traces.clone());
                    metrics.report.local_used = outcome.local_used;
                    metrics.report.cloud_fallback = outcome.cloud_error;
                    if let Some(model) = outcome.cloud_model {
                        metrics.report.device = Some("cloud".into());
                        metrics.report.cloud_model = Some(model.to_owned());
                    } else if outcome.local_used == Some(true) {
                        metrics.report.device = worker.device().map(str::to_owned);
                        metrics.report.model = DiagnosticModel::from_preset(
                            worker.selection().map(|model| model.preset.as_str()),
                        );
                    }
                }
                if let (Some(error), Transcription::Completed(Ok(_))) =
                    (outcome.cloud_error, &outcome.transcription)
                {
                    outcome_notice(app, error.transcribe_notice());
                }
                outcome.transcription
            } else if streamed.is_some() && samples.len() < crate::streaming::MIN_TAIL_SAMPLES {
                Transcription::Completed(Ok(crate::worker::TranscriptionResult {
                    text: String::new(),
                    timings: Default::default(),
                    topic_pass: false,
                    echo: Default::default(),
                }))
            } else {
                // Topics only for a recording recognized in one go: while speaking, the
                // earlier parts already serve as context and the second pass added time
                // without better terms (synthetic field-specific speech, 2026-10-13).
                let active_worker = worker.handle_mut().expect("checked above");
                active_worker.set_topics(if streamed.is_none() {
                    glossary_topics(app)
                } else {
                    Vec::new()
                });
                let request = async {
                    if english {
                        active_worker.transcribe_english(id, samples).await
                    } else {
                        active_worker
                            .transcribe_with_hints(id, samples, &dictionary_hints, &context)
                            .await
                    }
                };
                tokio::pin!(request);
                loop {
                    tokio::select! {
                        response = &mut request => break Transcription::Completed(response),
                        command = hotkeys.recv() => match command {
                            Some(PipelineCommand::Cancel) => break Transcription::Cancelled,
                            // Already stopped: the result is only copied (keep_after_lock).
                            Some(PipelineCommand::LockStop(_)) => {}
                            Some(command) => {
                                reject_settings(command);
                                notice(app, "認識中です");
                            },
                            None => break Transcription::Disconnected,
                        }
                    }
                }
            };
            if let Some(metrics) = metrics.as_mut() {
                metrics.report.timings.worker_roundtrip_ms =
                    Some(diagnostics::elapsed_ms(worker_started));
            }
            // A failed recognition (a worker stalled by a full GPU, or one that crashed)
            // loses nothing yet: the whole recording is still here. Restart the engine
            // (which also takes this app's local models off the GPU) and recognize the
            // recording once more from the start. Its text goes through the usual input
            // checks; if this fails too, the text recognized while speaking is copied.
            let transcription = match transcription {
                Transcription::Completed(Err(error)) if cloud => {
                    record_failure(
                        app,
                        metrics,
                        FailureStage::Worker,
                        error.diagnostic(),
                        None,
                        None,
                        None,
                    );
                    Transcription::Completed(Err(error))
                }
                Transcription::Completed(Err(error)) => {
                    let gpu = tokio::task::spawn_blocking(crate::gpu::snapshot)
                        .await
                        .ok()
                        .flatten();
                    record_failure(
                        app,
                        metrics,
                        FailureStage::Worker,
                        error.diagnostic(),
                        None,
                        None,
                        gpu,
                    );
                    if retry_helps(&error) {
                        notice(app, failure_notice(gpu));
                        let retry_started = Instant::now();
                        let again = recognize_again(
                            app,
                            worker,
                            hotkeys,
                            id,
                            &audio.samples,
                            &dictionary_hints,
                            english,
                        )
                        .await;
                        if let Some(metrics) = metrics.as_mut() {
                            metrics.report.timings.retry_ms =
                                Some(diagnostics::elapsed_ms(retry_started));
                        }
                        if matches!(again, Transcription::Completed(Ok(_))) {
                            // The whole recording was recognized: no parts go in front.
                            streamed = None;
                            if let Some(metrics) = metrics.as_mut() {
                                metrics.report.recovery = Some(diagnostics::Recovery::Retried);
                                metrics.report.device = worker.device().map(str::to_owned);
                            }
                            outcome_notice(app, "認識をやり直して成功しました");
                        }
                        again
                    } else {
                        Transcription::Completed(Err(error))
                    }
                }
                other => other,
            };
            // Recognition while speaking: the parts go in front of the remainder. The
            // local-AI punctuation runs once on the whole text below (2026-12-13: asking
            // per part held up recognition while speaking, and judged without context).
            // Polishing rewrites the text anyway and skips it (one model on the GPU at a
            // time).
            // VOICEWEAVE_PUNCTUATION=off (for before/after comparisons) turns off the local
            // AI's punctuation too, not only the rules after it (review 2026-12-14, C4-12).
            // The tidying of marks and the closing 。 stay.
            // Ollama and the memory are asked only by a recording that could use the AI
            // (one held back by low memory still counts toward the question to the user),
            // not by English or polishing ones (review 2026-12-17, C5-02).
            let (ai_punctuation, hold) = if polish.is_none()
                && !english
                && std::env::var("VOICEWEAVE_PUNCTUATION").as_deref() != Ok("off")
            {
                punctuation_decision(app, true)
            } else {
                (None, None)
            };
            // The reason as the recording started is kept; else the one as it ended.
            if let Some(metrics) = metrics.as_mut() {
                if metrics.report.memory_hold.is_none() {
                    metrics.report.memory_hold = hold;
                }
            }
            let ai_punctuation = ai_punctuation.filter(|_| ai_punctuation_planned);
            let transcription = match (transcription, streamed.as_ref()) {
                (Transcription::Completed(Ok(mut result)), Some(stream)) => {
                    result.text = format!("{}{}", stream.text(), result.text);
                    Transcription::Completed(Ok(result))
                }
                (transcription, _) => transcription,
            };
            let mut outcome = Outcome::Failed;
            let disconnected = matches!(&transcription, Transcription::Disconnected);
            match transcription {
                // Cloud mode: the recognition already left this PC's engine in order
                // (recognize_cloud_first stops it if its request was interrupted).
                Transcription::Cancelled | Transcription::Disconnected if cloud || cloud_used => {
                    coordinator.request_cancel();
                    overlay.hide();
                    phase.follow(coordinator);
                    notice(app, "認識を取り消しました");
                    finish_metrics(app, metrics, id, Outcome::Cancelled);
                    return !disconnected;
                }
                Transcription::Cancelled | Transcription::Disconnected => {
                    coordinator.request_cancel();
                    coordinator.engine = EngineState::Unavailable;
                    let _ = worker.clear().await; // Never resend an interrupted request.
                    *reprepare = true;
                    overlay.hide();
                    phase.follow(coordinator);
                    notice(
                        app,
                        "認識を取り消しました。認識エンジンを準備し直しています",
                    );
                    finish_metrics(app, metrics, id, Outcome::Cancelled);
                    return !disconnected;
                }
                Transcription::Completed(Ok(response)) => {
                    if let Some(metrics) = metrics.as_mut() {
                        metrics.report.timings.worker_total_ms = response.timings.total_ms;
                        metrics.report.timings.worker_frontend_ms = response.timings.frontend_ms;
                        metrics.report.timings.worker_decode_ms = response.timings.decode_ms;
                        metrics.report.recognition_path = response.timings.path;
                        metrics.report.fallback_reason = response.timings.fallback_reason;
                        metrics.report.topic_passes = Some(
                            streamed.as_ref().map_or(0, |stream| stream.topic_passes)
                                + usize::from(response.topic_pass),
                        );
                        let mut echo = streamed
                            .as_ref()
                            .map_or_else(Default::default, |stream| stream.echo);
                        echo.add(response.echo);
                        metrics.report.echo_checks = streamed.is_some().then_some(echo);
                    }
                    if cancellation.load(Ordering::Acquire) != expected_generation {
                        coordinator.request_cancel();
                        if cloud || cloud_used {
                            // Recognized in the cloud: the local worker was not asked, so
                            // it stays as it was (review 2026-12-09, A2-02/C2-05).
                            overlay.hide();
                            phase.follow(coordinator);
                            notice(app, "認識を取り消しました");
                        } else {
                            coordinator.engine = EngineState::Unavailable;
                            let _ = worker.clear().await;
                            *reprepare = true;
                            overlay.hide();
                            phase.follow(coordinator);
                            notice(
                                app,
                                "認識を取り消しました。認識エンジンを準備し直しています",
                            );
                        }
                        finish_metrics(app, metrics, id, Outcome::Cancelled);
                        return true;
                    }
                    let processing = Instant::now();
                    // Insert only 、/。 at confident boundaries; the raw text stays untouched.
                    // VOICEWEAVE_PUNCTUATION=off disables it for before/after comparison.
                    // Declared aliases first (design §9), then punctuation.
                    // A stock subtitle line Whisper invented over trailing silence goes
                    // first, before anything else reads the text.
                    let (spoken, tail_removed) =
                        crate::postprocess::remove_subtitle_tail(&response.text);
                    // A phrase written over and over (a Whisper decoding loop) becomes one.
                    let (spoken, repeats_collapsed) = crate::postprocess::collapse_repeats(&spoken);
                    if let Some(metrics) = metrics.as_mut() {
                        metrics.report.subtitle_tail_removed = Some(tail_removed);
                        metrics.report.repeats_collapsed = Some(repeats_collapsed);
                    }
                    let (with_terms, _) = crate::dictionary::apply_aliases(&spoken, &dictionary);
                    // Other spellings of the glossary's names (白鳥座) its way (はくちょう座).
                    // English: the Japanese word lists and filler rules do not apply.
                    let with_terms = if english {
                        with_terms
                    } else {
                        crate::glossary::align(&with_terms, &glossary_terms(app)).0
                    };
                    let with_terms = if remove_fillers && !english {
                        let (text, removed) = crate::postprocess::remove_fillers(&with_terms);
                        if let Some(metrics) = metrics.as_mut() {
                            metrics.report.fillers_removed = Some(removed);
                        }
                        text
                    } else {
                        with_terms
                    };
                    // How speech is written: a restatement keeps its correction, and kanji
                    // numbers with a unit become digits (Japanese only).
                    let with_terms = if fix_restatements && !english {
                        let (text, fixed) = crate::spoken::fix_restatements(&with_terms);
                        if let Some(metrics) = metrics.as_mut() {
                            metrics.report.restatements_fixed = Some(fixed);
                        }
                        text
                    } else {
                        with_terms
                    };
                    let with_terms = if tidy_numbers && !english {
                        let (text, tidied) = crate::spoken::tidy_numbers(&with_terms);
                        if let Some(metrics) = metrics.as_mut() {
                            metrics.report.numbers_tidied = Some(tidied);
                        }
                        text
                    } else {
                        with_terms
                    };
                    // Local-model punctuation (opt-in) only where a long stretch has no
                    // marks; the answer is used only if it changed nothing but 、/。.
                    // Local-model punctuation (opt-in), once on the whole text: the rules,
                    // the model on stretches still unmarked, then the model's judging of the
                    // commas after plain endings (polish::punctuate_with_model). Only marks
                    // ever change.
                    // Before any punctuation: where the user's spaced terms were said.
                    let spoken = with_terms.clone();
                    let with_terms = match ai_punctuation {
                        Some(punctuation) => {
                            punctuate_locally(
                                app,
                                punctuation,
                                with_terms,
                                cancellation,
                                expected_generation,
                                metrics,
                            )
                            .await
                        }
                        None => with_terms,
                    };
                    let final_text = if english
                        || std::env::var("VOICEWEAVE_PUNCTUATION").as_deref() == Ok("off")
                    {
                        with_terms
                    } else {
                        crate::postprocess::punctuate(&with_terms).text
                    };
                    // No 、/。 at the start, none doubled where parts meet; the user's
                    // terms with a space keep it.
                    let final_text = if english {
                        final_text
                    } else {
                        crate::dictionary::keep_term_spaces(
                            &crate::postprocess::close_final(&crate::postprocess::tidy_marks(
                                &final_text,
                            )),
                            &spoken,
                            &dictionary,
                        )
                    };
                    // A long transcript (not polished) is split into paragraphs before
                    // topic words; only blank lines are added.
                    let final_text = if polish.is_none() && !english && paragraphs_enabled(app) {
                        let (split, breaks) = crate::postprocess::paragraphs(&final_text);
                        if let Some(metrics) = metrics.as_mut() {
                            metrics.report.paragraph_breaks = Some(breaks);
                        }
                        split
                    } else {
                        final_text
                    };
                    // Polishing mode: replace the transcript with a local draft. Any failure
                    // keeps the transcript; a cancel keeps it as the last result only.
                    let mut polish_cancelled = false;
                    // A draft used: (draft, transcript, compose reference, writer, composing,
                    // the terms told to the AI).
                    #[allow(clippy::type_complexity)]
                    let mut draft_kept: Option<(
                        String,
                        String,
                        String,
                        String,
                        bool,
                        Vec<String>,
                    )> = None;
                    let polishing = polish.is_some() && !final_text.trim().is_empty();
                    // What a cancel during polishing keeps as the last result: the
                    // transcript, never a draft (review 2026-12-14, C4-05).
                    let transcript = final_text.clone();
                    let final_text = match polish {
                        Some(polish) if !final_text.trim().is_empty() => {
                            app.polishing();
                            let started = Instant::now();
                            let original = final_text.clone();
                            let local_polish = polish.provider == "local";
                            let provider = polish.provider.clone();
                            let context = crate::polish::Context {
                                profile: polish.profile.clone(),
                                terms: crate::dictionary::terms(&dictionary),
                                notes: crate::dictionary::notes(&dictionary),
                                screen: screen.terms.clone(),
                                // Every provider gets the same excerpt: what the user turned on
                                // is the screen as a reference, whoever wrote what it shows
                                // (decision 2026-12-19, see docs/PHASE1_DESIGN.md).
                                screen_text: screen.excerpt.clone(),
                                glossary: glossary_terms(app),
                                compose: compose.is_some(),
                                reference: compose
                                    .as_ref()
                                    .map(|session| session.reference.clone())
                                    .unwrap_or_default(),
                                previous: compose
                                    .as_ref()
                                    .map(|session| session.previous.clone())
                                    .unwrap_or_default(),
                            };
                            let composing = context.compose;
                            let compose_reference = context.reference.clone();
                            if let Some(metrics) = metrics.as_mut() {
                                metrics.report.compose_reference_chars = compose
                                    .as_ref()
                                    .map(|session| session.reference.chars().count());
                                metrics.report.compose_revision =
                                    compose.as_ref().map(|session| !session.previous.is_empty());
                            }
                            // Terms whose corrections become dictionary suggestions.
                            let vocabulary: Vec<String> = context
                                .glossary
                                .iter()
                                .chain(&context.terms)
                                .cloned()
                                .collect();
                            if let Some(metrics) = metrics.as_mut() {
                                metrics.report.screen_chars = (!context.screen_text.is_empty())
                                    .then(|| context.screen_text.chars().count());
                            }
                            // A cancel since the recognition: nothing more is sent
                            // (review 2026-12-09, C2-03; 2026-12-10, C3-04).
                            let abandoned = Abandon::new(cancellation.clone(), expected_generation);
                            let request = tokio::task::spawn_blocking({
                                let abandoned = abandoned.clone();
                                move || write_draft(&polish, &original, &context, &abandoned)
                            });
                            let mut cloud_drafts = Vec::new();
                            tokio::pin!(request);
                            let drafted = loop {
                                tokio::select! {
                                    joined = &mut request => break match joined {
                                        Ok((draft, reports)) => {
                                            cloud_drafts = reports;
                                            draft
                                        }
                                        Err(_) => Err(DraftError::Local(crate::polish::PolishError::BadResponse)),
                                    },
                                    command = hotkeys.recv() => match command {
                                        Some(PipelineCommand::Cancel) | None => {
                                            polish_cancelled = true;
                                            abandoned.set();
                                            break Err(DraftError::Local(crate::polish::PolishError::Empty));
                                        }
                                        // Already stopped: the result is only copied (keep_after_lock).
                                        Some(PipelineCommand::LockStop(_)) => {}
                                        Some(command) => {
                                            reject_settings(command);
                                            notice(app, "整形中です");
                                        }
                                    }
                                }
                            };
                            // Cancelled while the draft was being written, with the
                            // answer already in: it is not used (C2-03).
                            let drafted = if !polish_cancelled
                                && cancellation.load(Ordering::Acquire) != expected_generation
                            {
                                polish_cancelled = true;
                                Err(DraftError::Local(crate::polish::PolishError::Empty))
                            } else {
                                drafted
                            };
                            // Esc after the check above: the draft is neither kept for a
                            // revision nor learned from (review 2026-12-14, C4-05).
                            let drafted = match drafted {
                                Ok(_)
                                    if cancellation.load(Ordering::Acquire)
                                        != expected_generation =>
                                {
                                    polish_cancelled = true;
                                    Err(DraftError::Local(crate::polish::PolishError::Empty))
                                }
                                drafted => drafted,
                            };
                            // The chosen cloud service was slow and the other one wrote the draft.
                            let backup_service = cloud_drafts
                                .iter()
                                .find(|draft| draft.fallback && draft.ok)
                                .map(|draft| draft.service.clone());
                            let used_backup = backup_service.is_some();
                            let model_gone = cloud_drafts.iter().any(|draft| draft.model_gone);
                            // The polish model pushed the punctuation model off the GPU
                            // (6 GB holds one); load it back now, not at the next recording.
                            if let Some(punctuation) = local_polish
                                .then(|| punctuation_settings(app))
                                .flatten()
                                .filter(|_| {
                                    std::env::var("VOICEWEAVE_PUNCTUATION").as_deref() != Ok("off")
                                })
                            {
                                let endpoint = polish_endpoint(app);
                                std::thread::spawn(move || {
                                    let _ = crate::polish::warm_up(&endpoint, &punctuation.model);
                                });
                            }
                            if let Some(metrics) = metrics.as_mut() {
                                metrics.report.cloud_drafts =
                                    (!cloud_drafts.is_empty()).then_some(cloud_drafts);
                                metrics.report.timings.polish_ms =
                                    Some(diagnostics::elapsed_ms(started));
                                metrics.report.polish = Some(match &drafted {
                                    _ if polish_cancelled => crate::polish::PolishResult::Cancelled,
                                    Ok(_) => crate::polish::PolishResult::Drafted,
                                    Err(error) => error.result(),
                                });
                            }
                            match drafted {
                                Ok(text) => {
                                    // Kept for a spoken revision or learned from only once
                                    // the draft is surely used, after the last cancel check
                                    // below (review 2026-12-17, C5-10).
                                    draft_kept = Some((
                                        text.clone(),
                                        final_text.clone(),
                                        compose_reference.clone(),
                                        // Under the service that wrote it: a text the
                                        // backup wrote is offered only to the backup.
                                        backup_service.clone().unwrap_or_else(|| provider.clone()),
                                        composing,
                                        vocabulary.clone(),
                                    ));
                                    if used_backup {
                                        notice(
                                            app,
                                            if model_gone {
                                                "選んだAIのモデルを使えないため、もう一方のAIで整形しました。VoiceWeaveを新しい版に更新してください"
                                            } else {
                                                "選んだAIの応答が遅いため、もう一方のAIで整形しました"
                                            },
                                        );
                                    }
                                    text
                                }
                                Err(error) => {
                                    if !polish_cancelled {
                                        notice(app, error.notice());
                                    }
                                    // The transcript goes in instead; a polish recording
                                    // skipped the AI punctuation, so add it now.
                                    // Counted and finished like any recording:
                                    // tidied, closed, paragraphs (review 2026-12-14,
                                    // A4-05/C4-07).
                                    // Only with the model loaded already: after a
                                    // failed polish the user has waited, and a cold model
                                    // adds up to 2.5 s more; the rules punctuate then.
                                    // Off for before/after comparisons (review
                                    // 2026-12-17, A5-06/C5-09).
                                    match (!polish_cancelled
                                        && !english
                                        && std::env::var("VOICEWEAVE_PUNCTUATION").as_deref()
                                            != Ok("off"))
                                    .then(|| punctuation_settings(app))
                                    .flatten()
                                    .filter(|punctuation| {
                                        crate::polish::is_loaded(
                                            &polish_endpoint(app),
                                            &punctuation.model,
                                            Duration::from_millis(400),
                                        ) == Some(true)
                                    }) {
                                        Some(punctuation) => {
                                            // The punctuation counts are this model's, not
                                            // the polish model's (C4-07).
                                            if let Some(metrics) = metrics.as_mut() {
                                                metrics.report.local_model =
                                                    Some(punctuation.model.clone());
                                            }
                                            let spoken = final_text.clone();
                                            let text = punctuate_locally(
                                                app,
                                                punctuation,
                                                final_text.clone(),
                                                cancellation,
                                                expected_generation,
                                                metrics,
                                            )
                                            .await;
                                            let text = crate::dictionary::keep_term_spaces(
                                                &crate::postprocess::close_final(
                                                    &crate::postprocess::tidy_marks(
                                                        &crate::postprocess::punctuate(&text).text,
                                                    ),
                                                ),
                                                &spoken,
                                                &dictionary,
                                            );
                                            if paragraphs_enabled(app) {
                                                let (split, breaks) =
                                                    crate::postprocess::paragraphs(&text);
                                                if let Some(metrics) = metrics.as_mut() {
                                                    metrics.report.paragraph_breaks = Some(breaks);
                                                }
                                                split
                                            } else {
                                                text
                                            }
                                        }
                                        // The rules' text, split into paragraphs as
                                        // any recording (review 2026-12-17, A4-05).
                                        None if !polish_cancelled
                                            && !english
                                            && paragraphs_enabled(app) =>
                                        {
                                            let (split, breaks) =
                                                crate::postprocess::paragraphs(&final_text);
                                            if let Some(metrics) = metrics.as_mut() {
                                                metrics.report.paragraph_breaks = Some(breaks);
                                            }
                                            split
                                        }
                                        None => final_text,
                                    }
                                }
                            }
                        }
                        _ => final_text,
                    };
                    // Esc after the recognition (while the local AI added punctuation): the
                    // text never becomes the last result, as for a cancel during the
                    // recognition. During polishing, the transcript stays the last result
                    // as for any cancel there (review 2026-12-10, A3-04).
                    // Read once: the text kept and the cancel follow the same answer, so a
                    // cancel arriving in between never leaves a draft as the last result
                    // (review 2026-12-17, C5-10).
                    let cancelled_now = cancellation.load(Ordering::Acquire) != expected_generation;
                    let final_text = if polishing && (polish_cancelled || cancelled_now) {
                        transcript
                    } else {
                        final_text
                    };
                    if polishing && (polish_cancelled || cancelled_now) {
                        draft_kept = None;
                    }
                    if let Some((draft, transcript, reference, writer, composing, vocabulary)) =
                        draft_kept
                    {
                        if composing {
                            // Kept for a spoken revision ("shorter") within minutes.
                            remember_compose(&draft, &reference, &writer);
                        } else {
                            // A composed text is new writing, not a corrected transcript.
                            suggest_entries(app, &transcript, &draft, &vocabulary, &dictionary);
                        }
                    }
                    if cancelled_now {
                        if polishing {
                            polish_cancelled = true;
                        } else {
                            coordinator.request_cancel();
                            overlay.hide();
                            phase.follow(coordinator);
                            notice(app, "認識を取り消しました");
                            finish_metrics(app, metrics, id, Outcome::Cancelled);
                            return true;
                        }
                    }
                    let action = coordinator.recognized(id, generation, response.text, final_text);
                    if polish_cancelled {
                        // Keep the transcript for re-paste/copy, but enter nothing.
                        if action == Action::Deliver(id) {
                            coordinator.delivery_done(id);
                        }
                        overlay.hide();
                        phase.follow(coordinator);
                        notice(
                            app,
                            "整形を取り消しました。元の文は直前の結果として残しています",
                        );
                        finish_metrics(app, metrics, id, Outcome::Cancelled);
                        discard_queued(hotkeys);
                        return true;
                    }
                    if action == Action::Deliver(id) {
                        phase.delivering();
                        let target = match &coordinator.session {
                            SessionState::Delivering(session) => session.target,
                            _ => None,
                        };
                        let text = coordinator
                            .last_result
                            .as_ref()
                            .map(|last| last.final_text.clone())
                            .unwrap_or_default();
                        if let Some(metrics) = metrics.as_mut() {
                            metrics.report.timings.processing_ms =
                                Some(diagnostics::elapsed_ms(processing));
                        }
                        let delivery = Instant::now();
                        let result = deliver(
                            app,
                            text,
                            target,
                            cancellation.clone(),
                            expected_generation,
                            session,
                        )
                        .await;
                        if let Some(metrics) = metrics.as_mut() {
                            metrics.report.timings.delivery_ms =
                                Some(diagnostics::elapsed_ms(delivery));
                        }
                        outcome = delivery_outcome(app, metrics, result);
                        coordinator.delivery_done(id);
                    } else if matches!(coordinator.session, SessionState::Idle) {
                        outcome = Outcome::Empty;
                        if let Some(metrics) = metrics.as_mut() {
                            metrics.report.timings.processing_ms =
                                Some(diagnostics::elapsed_ms(processing));
                        }
                        outcome_notice(app, "声を文字にできませんでした。入力はしていません");
                    }
                }
                Transcription::Completed(Err(_)) => {
                    // Recorded above, with the GPU's memory at the first failure.
                    coordinator.cancel();
                    // In the cloud mode, the next recording goes to the cloud again.
                    coordinator.engine = if cloud {
                        EngineState::Ready
                    } else {
                        EngineState::Unavailable
                    };
                    let _ = worker.clear().await;
                    // The parts recognized while speaking are copied (never typed), so
                    // the speech is not lost; the part after the last of them is missing.
                    let salvaged = streamed
                        .as_ref()
                        .or(failed_stream.as_ref())
                        .map(|stream| salvage_text(app, stream, &dictionary))
                        .filter(|text| !text.trim().is_empty());
                    let recovery = match salvaged {
                        Some(text) => {
                            // Also kept as the last result: re-paste and "copy the last
                            // result" bring it back if the clipboard is changed or busy
                            // (review 2026-12, G-11).
                            coordinator.last_result = Some(crate::coordinator::LastResult {
                                session_id: id,
                                raw: text.clone(),
                                final_text: text.clone(),
                            });
                            let cancellation = cancellation.clone();
                            let copier = app.clone();
                            let copied = tokio::task::spawn_blocking(move || {
                                copier.deliver(&text, None, &cancellation, expected_generation)
                            })
                            .await;
                            if matches!(
                                copied,
                                Ok(DeliveryOutcome::CopiedOnly(CopiedReason::NoTarget))
                            ) {
                                outcome_notice(app, "認識に失敗しました。話している間に認識できた部分（最後の部分を除く）をクリップボードにコピーしました。Ctrl+Vで貼り付けられます");
                                diagnostics::Recovery::Salvaged
                            } else {
                                outcome_notice(app, "認識に失敗しました。入力は行いません");
                                diagnostics::Recovery::Lost
                            }
                        }
                        None => {
                            outcome_notice(app, "認識に失敗しました。入力は行いません");
                            diagnostics::Recovery::Lost
                        }
                    };
                    if let Some(metrics) = metrics.as_mut() {
                        metrics.report.recovery = Some(recovery);
                    }
                }
            }
            discard_queued(hotkeys);
            overlay.hide();
            finish_metrics(app, metrics, id, outcome);
        }
        CaptureEvent::Cancelled(id) => {
            if coordinator.capture_failed(id) {
                overlay.hide();
                notice(app, "録音を取り消しました");
                finish_metrics(app, metrics, id, Outcome::Cancelled);
            }
        }
        CaptureEvent::Rejected(id) => {
            if coordinator.capture_failed(id) {
                overlay.hide();
                notice(app, "録音を完了できませんでした");
                diagnostic_failure(
                    app,
                    metrics,
                    FailureStage::CaptureStop,
                    FailureCode::AudioDispatch,
                    None,
                );
                finish_metrics(app, metrics, id, Outcome::Failed);
            }
        }
    }
    phase.follow(coordinator);
    true
}

/// The local-AI punctuation of a recognized text (polish::punctuate_with_model), counted
/// in the diagnostics. Esc does not wait for it: the cancel is taken by the caller, before
/// the text becomes the last result (review 2026-12-10, A3-04), and stops the model
/// (2026-12-14, C4-06). The text as it was when it fails or is cancelled.
async fn punctuate_locally(
    app: &App,
    punctuation: crate::settings::PunctuationSettings,
    text: String,
    cancellation: &Arc<AtomicU64>,
    expected_generation: u64,
    metrics: &mut Option<SessionMetrics>,
) -> String {
    let started = Instant::now();
    let job = spawn_punctuation(
        app,
        punctuation,
        text.clone(),
        Abandon::new(cancellation.clone(), expected_generation),
    );
    while !job.is_finished() && cancellation.load(Ordering::Acquire) == expected_generation {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let answer = if job.is_finished() {
        job.join().ok()
    } else {
        None
    };
    if let Some(metrics) = metrics.as_mut() {
        let calls = answer.as_ref().map(|(_, calls, _)| *calls);
        if calls.is_none_or(|calls| calls.asked > 0 || calls.skipped > 0) {
            metrics.report.timings.punctuation_ms = Some(diagnostics::elapsed_ms(started));
        }
        metrics.report.punctuation = match calls {
            None => Some(crate::polish::PolishResult::Cancelled),
            Some(calls) if calls.asked == 0 && calls.skipped == 0 => None,
            Some(calls) if calls.asked == 0 => Some(crate::polish::PolishResult::Timeout),
            Some(calls) if calls.used > 0 => Some(crate::polish::PolishResult::Drafted),
            Some(calls) if calls.late > 0 => Some(crate::polish::PolishResult::Timeout),
            Some(calls) if calls.changed > 0 => Some(crate::polish::PolishResult::Changed),
            Some(_) => Some(crate::polish::PolishResult::BadResponse),
        };
        metrics.report.punctuation_calls = calls;
        metrics.report.punctuation_steps = answer.as_ref().map(|(_, _, steps)| *steps);
    }
    answer.map(|(text, _, _)| text).unwrap_or(text)
}
