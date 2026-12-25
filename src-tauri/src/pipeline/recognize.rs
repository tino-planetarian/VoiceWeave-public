//! Recognition of a whole recording: on this PC, or in the cloud with this PC standing in.

use super::*;

/// Live text as shown: the dictionary's and the glossary's spellings applied.
pub(super) fn shown_text(app: &App, text: &str) -> String {
    let (dictionary, _) = text_settings(app);
    let (shown, _) = crate::dictionary::apply_aliases(text, &dictionary);
    crate::glossary::align(&shown, &glossary_terms(app)).0
}

/// A warning when other programs leave the recognizer little GPU memory to work in.
pub(super) fn crowded_gpu_notice(gpu: crate::gpu::GpuMemory) -> Option<&'static str> {
    if gpu.ollama {
        Some("Ollama（ローカルAI）のモデルがGPUのメモリを使っています。認識が遅くなったり失敗したりする場合は、Ollamaを終了してください")
    } else if gpu.free_mb() < crate::gpu::LOW_FREE_MB {
        Some("GPUのメモリの空きが少なくなっています。認識が遅くなったり失敗したりする場合は、GPUを使うほかのソフトを終了するか、標準モデルを選んでください")
    } else {
        None
    }
}

/// A failure not caused by the audio itself: worth restarting the engine for.
pub(super) fn retry_helps(error: &crate::worker::WorkerError) -> bool {
    use crate::worker::WorkerError;
    !matches!(
        error,
        WorkerError::InvalidAudio
            | WorkerError::ModelMissing
            | WorkerError::Remote(
                "INVALID_AUDIO_FORMAT" | "INVALID_AUDIO_LENGTH" | "INVALID_AUDIO_VALUES"
            )
    )
}

/// What to tell the user when recognition failed, from the GPU's memory at that moment.
pub(super) fn failure_notice(gpu: Option<crate::gpu::GpuMemory>) -> &'static str {
    match gpu {
        Some(gpu) if gpu.ollama => {
            "認識に失敗しました。Ollama（ローカルAI）がGPUのメモリを使っていたためと思われます。認識エンジンを準備し直して、もう一度認識します"
        }
        Some(gpu) if gpu.free_mb() < crate::gpu::LOW_FREE_MB => {
            "認識に失敗しました。GPUのメモリが足りなかったためと思われます。認識エンジンを準備し直して、もう一度認識します"
        }
        _ => "認識に失敗しました。認識エンジンを準備し直して、もう一度認識します",
    }
}

/// Restart the engine and recognize the whole recording once more. Takes longer than the
/// usual path (the model loads again), so the limit is generous but bounded.
pub(super) async fn recognize_again(
    app: &App,
    worker: &mut RuntimeEngine,
    hotkeys: &mut mpsc::Receiver<PipelineCommand>,
    id: uuid::Uuid,
    samples: &[f32],
    hints: &[String],
    english: bool,
) -> Transcription {
    let request = local_whole(app, worker, id, samples, hints, english, true);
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
                }
                None => break Transcription::Disconnected,
            }
        }
    }
}

/// Recognize the whole recording on this PC (no recognition while speaking, so with the
/// glossary topics). `prepare`: load the saved model first (a no-op when it is loaded).
/// Takes longer than the usual path when the model loads, so the limit is generous but
/// bounded.
pub(super) async fn local_whole(
    app: &App,
    worker: &mut RuntimeEngine,
    id: uuid::Uuid,
    samples: &[f32],
    hints: &[String],
    english: bool,
    prepare: bool,
) -> Result<crate::worker::TranscriptionResult, crate::worker::WorkerError> {
    use crate::worker::WorkerError;
    if (prepare || worker.handle_mut().is_none()) && prepare_saved_model(app, worker).await.is_err()
    {
        return Err(WorkerError::Launch);
    }
    let seconds = samples.len() as u64 / 16_000;
    let limit = if worker.device() == Some("cuda") {
        Duration::from_secs(30 + seconds / 2)
    } else {
        Duration::from_secs(60 + seconds * 2)
    };
    let Some(active) = worker.handle_mut() else {
        return Err(WorkerError::Launch);
    };
    active.set_topics(glossary_topics(app));
    tokio::time::timeout(limit, async {
        if english {
            active.transcribe_english(id, samples).await
        } else {
            active.transcribe_with_hints(id, samples, hints, "").await
        }
    })
    .await
    .unwrap_or(Err(WorkerError::Timeout))
}

/// A local request still running when the cloud answered gets this long to end: on the GPU
/// it usually has. Left running, its reply would be read as the answer to the next
/// request, so after this the engine is stopped (it loads again when next needed).
pub(super) const LOCAL_FINISH: Duration = Duration::from_millis(1_500);
/// Without a loaded GPU engine, this PC starts only when the cloud has not answered by
/// then (or failed): loading the model, or recognizing on the CPU, costs more than the
/// usual cloud answer takes.
pub(super) const LOCAL_HEDGE: Duration = Duration::from_secs(3);

/// The recording the cloud mode recognizes.
pub(super) struct CloudRecording<'a> {
    pub(super) id: uuid::Uuid,
    pub(super) samples: &'a [f32],
    pub(super) hints: &'a [String],
    pub(super) english: bool,
}

/// What the cloud mode's recognition gave.
pub(super) struct CloudOutcome {
    pub(super) transcription: Transcription,
    /// The Groq model whose text is used (None: this PC's text, or none).
    pub(super) cloud_model: Option<&'static str>,
    /// Why the cloud's text is not used (None: it is, or the wait was cancelled).
    pub(super) cloud_error: Option<crate::cloud::CloudError>,
    /// Whether this PC recognized the recording too (Some), and its result was used (true).
    pub(super) local_used: Option<bool>,
    pub(super) traces: Vec<crate::cloud::CloudTrace>,
}

/// What one side of the cloud mode's recognition gave.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Answer {
    Text,
    /// A valid answer with no words (silence, or nothing caught).
    Empty,
    Failed,
}

impl Answer {
    fn of(text: Option<&str>) -> Self {
        match text {
            Some(text) if !text.trim().is_empty() => Self::Text,
            Some(_) => Self::Empty,
            None => Self::Failed,
        }
    }
}

/// Which result the cloud mode takes, from what has come back so far (None while
/// waiting). Groq's large-v3 makes fewer errors than the PC's model, so its text wins
/// whenever it is in time. An empty answer does not win over words from the other side
/// (review 2026-12-10, C3-05): the side with words is used.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum RaceStep {
    Cloud,
    Local,
    /// Both failed: this PC's failure goes on (the usual failure handling).
    Failed,
    /// The cloud answered while this PC's request runs: give it LOCAL_FINISH.
    FinishLocal,
    /// The cloud failed before this PC started: start it now.
    StartLocal,
    Wait,
}

pub(super) fn race_step(
    cloud: Option<Answer>,
    local: Option<Answer>,
    local_started: bool,
    grace_over: bool,
) -> RaceStep {
    use Answer::*;
    match (cloud, local) {
        (Some(Text), Some(_)) => RaceStep::Cloud,
        (Some(Text), None) if !local_started => RaceStep::Cloud,
        (Some(Text), None) => RaceStep::FinishLocal,
        // Nothing heard in the cloud: this PC's words if it caught any. This PC is not
        // started for it; a request already running gets its moment to end.
        (Some(Empty), Some(Text)) => RaceStep::Local,
        (Some(Empty), Some(_)) => RaceStep::Cloud,
        (Some(Empty), None) if !local_started => RaceStep::Cloud,
        (Some(Empty), None) => RaceStep::FinishLocal,
        (Some(Failed), Some(Text | Empty)) => RaceStep::Local,
        (Some(Failed), Some(Failed)) => RaceStep::Failed,
        (Some(Failed), None) if !local_started => RaceStep::StartLocal,
        // This PC's words after the grace; nothing heard here waits for the cloud.
        (None, Some(Text)) if grace_over => RaceStep::Local,
        _ => RaceStep::Wait,
    }
}

/// Recognize the whole recording on Groq (the cloud mode), with this PC as the stand-in:
/// it starts at once when its GPU engine is loaded, else after LOCAL_HEDGE without an
/// answer or as soon as the cloud fails. The cloud's text is used if it comes within
/// `cloud_grace` (or before this PC's); otherwise this PC's. The cloud is never waited for
/// past `transcribe_deadline` (a request still running is left to end on its own; its
/// answer is dropped). Esc cancels the whole wait.
pub(super) async fn recognize_cloud_first(
    app: &App,
    worker: &mut RuntimeEngine,
    hotkeys: &mut mpsc::Receiver<PipelineCommand>,
    recording: CloudRecording<'_>,
    abandoned: &super::compose::Abandon,
) -> CloudOutcome {
    let CloudRecording {
        id,
        samples,
        hints,
        english,
    } = recording;
    use crate::cloud::CloudError;
    use std::sync::atomic::AtomicBool;
    // The hints (dictionary words, registered words seen on screen) leave the PC with the
    // voice only when the user turned that on (R-04). This PC always uses them.
    let send_hints = app
        .settings()
        .load()
        .ok()
        .is_some_and(|loaded| loaded.into_settings().recognition.cloud_hints);
    let cloud_hints = if send_hints {
        hints.to_vec()
    } else {
        Vec::new()
    };
    let traces: Arc<Mutex<Vec<Arc<Mutex<crate::cloud::CloudTrace>>>>> = Arc::default();
    let started = Instant::now();
    let begun = tokio::time::Instant::now();
    let deadline = begun + crate::cloud::transcribe_deadline(samples.len());
    let grace = begun + crate::cloud::cloud_grace(samples.len());
    let ready_now = worker.device() == Some("cuda") && worker.handle_mut().is_some();
    let go = tokio::sync::Notify::new();
    let local_started = AtomicBool::new(false);
    enum End {
        Cloud(String, &'static str),
        Local(crate::worker::TranscriptionResult, CloudError),
        Failed(crate::worker::WorkerError, CloudError),
        Cancelled,
        Disconnected,
    }
    let (end, local_running) = {
        // None: not sent, Esc came before the voice left (review 2026-12-10, C3-04).
        // The cancel itself arrives as a command below.
        let request = {
            let samples = samples.to_vec();
            let traces = traces.clone();
            let abandoned = abandoned.clone();
            tokio::task::spawn_blocking(move || {
                (!abandoned.is_set()).then(|| {
                    crate::cloud::transcribe(&samples, &cloud_hints, english, &traces, &|| {
                        abandoned.is_set()
                    })
                })
            })
        };
        let mut skipped = false;
        tokio::pin!(request);
        let local = async {
            if !ready_now {
                tokio::select! {
                    _ = tokio::time::sleep(LOCAL_HEDGE) => {}
                    _ = go.notified() => {}
                }
            }
            local_started.store(true, Ordering::Release);
            local_whole(app, worker, id, samples, hints, english, !ready_now).await
        };
        tokio::pin!(local);
        let mut cloud: Option<Result<(String, &'static str), CloudError>> = None;
        let mut mine: Option<
            Result<crate::worker::TranscriptionResult, crate::worker::WorkerError>,
        > = None;
        let mut finish_by: Option<tokio::time::Instant> = None;
        let end = loop {
            let now = tokio::time::Instant::now();
            let step = race_step(
                cloud
                    .as_ref()
                    .map(|answer| Answer::of(answer.as_ref().ok().map(|(text, _)| text.as_str()))),
                mine.as_ref().map(|result| {
                    Answer::of(result.as_ref().ok().map(|result| result.text.as_str()))
                }),
                local_started.load(Ordering::Acquire),
                now >= grace,
            );
            match step {
                RaceStep::Cloud => break None,
                RaceStep::Local | RaceStep::Failed => break None,
                RaceStep::FinishLocal => {
                    let by = *finish_by.get_or_insert(now + LOCAL_FINISH);
                    if now >= by {
                        break None;
                    }
                }
                RaceStep::StartLocal => go.notify_one(),
                RaceStep::Wait => {}
            }
            tokio::select! {
                biased;
                answer = &mut request, if cloud.is_none() && !skipped => match answer {
                    Ok(None) => skipped = true,
                    Ok(Some(answer)) => cloud = Some(answer),
                    Err(_) => cloud = Some(Err(CloudError::BadResponse)),
                },
                result = &mut local, if mine.is_none() => mine = Some(result),
                _ = tokio::time::sleep_until(deadline), if cloud.is_none() => {
                    cloud = Some(Err(CloudError::Timeout));
                }
                _ = tokio::time::sleep_until(grace), if cloud.is_none() && now < grace
                    && matches!(mine, Some(Ok(_))) => {}
                _ = tokio::time::sleep_until(finish_by.unwrap_or(deadline)), if finish_by.is_some() => {}
                command = hotkeys.recv() => match command {
                    Some(PipelineCommand::Cancel) => break Some(End::Cancelled),
                    // Already stopped: the result is only copied (keep_after_lock).
                    Some(PipelineCommand::LockStop(_)) => {}
                    Some(command) => {
                        reject_settings(command);
                        notice(app, "認識中です");
                    }
                    None => break Some(End::Disconnected),
                }
            }
        };
        let local_running = local_started.load(Ordering::Acquire) && mine.is_none();
        let end = end.unwrap_or_else(|| match (cloud, mine) {
            // Nothing heard in the cloud, words here (C3-05).
            (Some(Ok((text, _))), Some(Ok(result)))
                if text.trim().is_empty() && !result.text.trim().is_empty() =>
            {
                End::Local(result, CloudError::Empty)
            }
            (Some(Ok((text, model))), _) => End::Cloud(text, model),
            // The cloud had not answered when this PC's words were taken after the grace:
            // late, not timed out (C3-08).
            (None, Some(Ok(result))) => End::Local(result, CloudError::Late),
            (cloud, Some(Ok(result))) => End::Local(
                result,
                cloud.and_then(Result::err).unwrap_or(CloudError::Timeout),
            ),
            (cloud, Some(Err(error))) => End::Failed(
                error,
                cloud.and_then(Result::err).unwrap_or(CloudError::Timeout),
            ),
            (cloud, None) => End::Failed(
                crate::worker::WorkerError::Timeout,
                cloud.and_then(Result::err).unwrap_or(CloudError::Timeout),
            ),
        });
        (end, local_running)
    };
    let local_asked = local_started.load(Ordering::Acquire);
    if local_running {
        // Never leave a reply in the pipe for the next request.
        let _ = worker.clear().await;
    }
    let traces: Vec<crate::cloud::CloudTrace> = traces
        .lock()
        .map(|traces| {
            traces
                .iter()
                .filter_map(|trace| {
                    trace.lock().ok().map(|mut trace| {
                        trace.abandon();
                        trace.clone()
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let (transcription, cloud_model, cloud_error, local_used) = match end {
        End::Cloud(text, model) => (
            Transcription::Completed(Ok(crate::worker::TranscriptionResult {
                text,
                timings: crate::worker::WorkerTimings {
                    total_ms: Some(diagnostics::elapsed_ms(started)),
                    ..Default::default()
                },
                topic_pass: false,
                echo: Default::default(),
            })),
            Some(model),
            None,
            local_asked.then_some(false),
        ),
        End::Local(result, error) => (
            Transcription::Completed(Ok(result)),
            None,
            Some(error),
            Some(true),
        ),
        // Both failed: no result was used (review 2026-12-14, C4-09).
        End::Failed(local, error) => (
            Transcription::Completed(Err(local)),
            None,
            Some(error),
            None,
        ),
        // Nothing used: not "the cloud's result" (C4-09).
        End::Cancelled => (Transcription::Cancelled, None, None, None),
        End::Disconnected => (Transcription::Disconnected, None, None, None),
    };
    CloudOutcome {
        transcription,
        cloud_model,
        cloud_error,
        local_used,
        traces,
    }
}

/// The parts recognized while speaking, with the dictionary's spellings and rule
/// punctuation, for copying when the recording could not be finished.
pub(super) fn salvage_text(
    app: &App,
    stream: &crate::streaming::StreamState,
    dictionary: &[crate::settings::DictionaryEntry],
) -> String {
    let (text, _) = crate::dictionary::apply_aliases(&stream.text(), dictionary);
    let (text, _) = crate::glossary::align(&text, &glossary_terms(app));
    // A term with a space keeps it, as in a finished recording (review 2026-12-17, A5-06).
    crate::dictionary::keep_term_spaces(
        &crate::postprocess::tidy_marks(&crate::postprocess::punctuate(&text).text),
        &text,
        dictionary,
    )
}

pub(super) async fn prepare_saved_model(
    app: &App,
    worker: &mut RuntimeEngine,
) -> Result<(), String> {
    let settings = app
        .settings()
        .load()
        .map_err(|error| error.to_string())?
        .into_settings();
    let model = verified_model(app, &settings.recognition.preset).await?;
    worker.backend_mut().english_dir = english_dir(app, &settings).await;
    // A local model left on the GPU (Ollama keeps one for 30 minutes, also from an
    // earlier run of the app) can leave too little memory for the recognizer, which then
    // falls back to the CPU and is several times slower (seen 2026-10-11). Take the
    // local models off the GPU first; they load again when next used.
    let endpoint = settings.polish.endpoint.clone();
    let models = [
        settings.punctuation.model.clone(),
        settings.polish.model.clone(),
    ];
    let _ = tokio::task::spawn_blocking(move || {
        for model in models {
            let _ = crate::polish::unload(&endpoint, &model);
        }
    })
    .await;
    worker
        .apply(model, || Ok(()))
        .await
        .map_err(|failure| failure.message)?;
    // With the recognizer loaded and this app's local models off the GPU, what is left
    // is the room recognition has to work in (before the punctuation model loads below).
    if worker.device() == Some("cuda") {
        let gpu = tokio::task::spawn_blocking(crate::gpu::snapshot)
            .await
            .ok()
            .flatten();
        if let Some(message) = gpu.and_then(crowded_gpu_notice) {
            notice(app, message);
        }
    }
    // Load the punctuation model now, after the recognizer, while nobody is speaking: at
    // the first recording it is then ready, and Ollama fits it into the GPU memory the
    // recognizer left (loading it at F8 made the first recordings slow, 2026-10-11).
    // Through the same memory check as a recording: when the PC is short of memory the
    // model stays off, so recovering the recognizer does not bring the shortage back.
    if let Some(punctuation) = punctuation_settings(app) {
        let endpoint = settings.polish.endpoint.clone();
        std::thread::spawn(move || {
            let _ = crate::polish::warm_up(&endpoint, &punctuation.model);
        });
    }
    Ok(())
}
