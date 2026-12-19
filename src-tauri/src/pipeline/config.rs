//! Settings read for each recording, and applying a saved settings change to the engine.

use super::*;

/// The saved dictionary and text options, read for each recognition so edits apply to
/// the next one. A failed read means no dictionary and no filler removal.
/// The field glossary's terms.
pub(super) fn glossary_terms(app: &App) -> Vec<String> {
    app.settings()
        .load()
        .map(|loaded| crate::glossary::terms(&loaded.into_settings().dictionary.glossary))
        .unwrap_or_default()
}

/// The field glossary by topic, for the worker's second pass.
pub(super) fn glossary_topics(app: &App) -> Vec<Vec<String>> {
    app.settings()
        .load()
        .map(|loaded| crate::glossary::topics(&loaded.into_settings().dictionary.glossary))
        .unwrap_or_default()
}

/// Whether the saved settings ask for the number and restatement rules. A failed read
/// means neither (the text stays as recognized).
pub(super) fn spoken_settings(app: &App) -> (bool, bool) {
    app.settings()
        .load()
        .map(|loaded| {
            let settings = loaded.into_settings();
            (settings.tidy_numbers, settings.fix_restatements)
        })
        .unwrap_or_default()
}

pub(super) fn text_settings(app: &App) -> (Vec<crate::settings::DictionaryEntry>, bool) {
    app.settings()
        .load()
        .map(|loaded| {
            let settings = loaded.into_settings();
            (settings.dictionary.entries, settings.remove_fillers)
        })
        .unwrap_or_default()
}

/// The saved microphone, read at each recording start so a settings change applies to
/// the next recording. A failed read falls back to the system default.
/// Recognition while speaking, unless the user turned it off.
/// Whether the parts recognized while speaking are shown live (needs streaming).
pub(super) fn live_preview_enabled(app: &App) -> bool {
    app.settings().load().ok().is_some_and(|loaded| {
        let settings = loaded.into_settings();
        settings.streaming && settings.live_preview && settings.recognition.mode != "cloud"
    })
}

/// A guess needs this much unconfirmed speech, and is never longer than the last
/// `GUESS_MAX_SECONDS` (longer audio would take the worker too long while speaking).
pub(super) const GUESS_MIN_SECONDS: f32 = 0.8;
pub(super) const GUESS_MAX_SECONDS: usize = 20;
/// A guess that took this long stops the guesses for the rest of the recording: the
/// GPU is too busy, and the confirmed parts and the final text come first.
pub(super) const GUESS_GIVE_UP: Duration = Duration::from_millis(2_500);

pub(super) fn screen_context_enabled(app: &App) -> bool {
    app.settings()
        .load()
        .ok()
        .is_some_and(|loaded| loaded.into_settings().screen_context)
}

pub(super) fn paragraphs_enabled(app: &App) -> bool {
    app.settings()
        .load()
        .ok()
        .is_none_or(|loaded| loaded.into_settings().paragraphs)
}

pub(super) fn streaming_enabled(app: &App) -> bool {
    app.settings().load().ok().is_none_or(|loaded| {
        let settings = loaded.into_settings();
        // In the cloud mode the whole recording is sent once, after stop.
        settings.streaming && settings.recognition.mode != "cloud"
    })
}

/// Whether the loaded recognizer is fit for recognition while speaking. Whisper on the
/// CPU cannot keep up with speech: a 5 s part took about 6 s on an office-class CPU, the
/// wait after stopping did not shrink, and the CPU was busy all through the recording
/// (VALIDATION 2026-10-17), so it is skipped there whatever the setting. Parakeet is made
/// for the CPU and keeps it.
pub(super) fn streams_while_speaking(preset: Option<&str>, device: Option<&str>) -> bool {
    !(preset.is_some_and(|preset| models::engine(preset) == "whisper") && device == Some("cpu"))
}

/// "クラウドで認識": recordings go to Groq; this PC's recognizer is only the fallback.
pub(super) fn cloud_mode(app: &App) -> bool {
    app.settings()
        .load()
        .ok()
        .is_some_and(|loaded| loaded.into_settings().recognition.mode == "cloud")
}

/// Same threshold as the rule-based punctuation: shorter texts are left as they are.
pub(super) const PUNCTUATION_RUN: usize = 24;

/// Recognition while speaking waits for a local model being loaded at most this long:
/// a large model (14B) takes far longer, and the recording would miss it entirely.
pub(super) const MAX_WARM_UP_WAIT: Duration = Duration::from_secs(10);

/// Time allowed for a cloud draft. Cloud models answer in seconds; this only bounds a
/// stalled connection.
pub(super) const CLOUD_TIMEOUT: Duration = Duration::from_secs(60);

/// Punctuate `text` with the local model in the background (polish::punctuate_with_model).
pub(super) fn spawn_punctuation(
    app: &App,
    punctuation: crate::settings::PunctuationSettings,
    text: String,
    abandoned: super::compose::Abandon,
) -> std::thread::JoinHandle<(
    String,
    crate::diagnostics::PunctuationCalls,
    crate::diagnostics::PunctuationSteps,
)> {
    let endpoint = polish_endpoint(app);
    std::thread::spawn(move || {
        crate::polish::punctuate_with_model(
            &endpoint,
            &punctuation.model,
            &text,
            PUNCTUATION_RUN,
            crate::polish::PUNCTUATION_BUDGET,
            &|| abandoned.is_set(),
        )
    })
}

/// Local-model punctuation settings when that option is chosen.
pub(super) fn punctuation_settings(app: &App) -> Option<crate::settings::PunctuationSettings> {
    punctuation_settings_gated(app, false)
}

/// Whether the PC is short of memory, shared by all recordings (src/memory_gate.rs).
pub(super) static MEMORY_GATE: Mutex<crate::memory_gate::Gate> =
    Mutex::new(crate::memory_gate::Gate::new());

/// What each model takes of the PC's memory (RAM) when loaded, in MB: its size on disk
/// until it has been seen loaded, then the part Ollama keeps outside the GPU's memory
/// (on a PC with a GPU most of it sits there; review 2026-12-17, A5-03). Updated each
/// time it is seen loaded.
static MODEL_SIZES: Mutex<Vec<(String, u64)>> = Mutex::new(Vec::new());
/// How long the memory check waits for Ollama: it runs as a recording starts and ends.
const OLLAMA_ASK_TIMEOUT: Duration = Duration::from_millis(400);

/// Memory the punctuation model still needs, in MB: 0 when it is loaded already, what it
/// takes of the PC's memory otherwise, and 0 when Ollama does not answer (the model
/// cannot be used then anyway).
fn model_still_needs_mb(endpoint: &str, model: &str) -> u64 {
    let loaded = crate::polish::loaded_ram_mb(endpoint, model, OLLAMA_ASK_TIMEOUT);
    let mut sizes = MODEL_SIZES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    match loaded {
        None => return 0,
        Some(Some(ram)) => {
            sizes.retain(|(name, _)| name != model);
            sizes.push((model.to_owned(), ram));
            return 0;
        }
        Some(None) => {}
    }
    if let Some((_, size)) = sizes.iter().find(|(name, _)| name == model) {
        return *size;
    }
    let Some(size) = crate::polish::model_size_mb(endpoint, model, OLLAMA_ASK_TIMEOUT) else {
        return 0;
    };
    sizes.push((model.to_owned(), size));
    size
}

/// The local-AI punctuation settings, or None when the rules are to be used: the user
/// chose the rules, or the PC is short of memory (unless the user turned that off).
/// `recording`: a finished recording is asking (counted toward the question to the user).
pub(super) fn punctuation_settings_gated(
    app: &App,
    recording: bool,
) -> Option<crate::settings::PunctuationSettings> {
    punctuation_decision(app, recording).0
}

/// As `punctuation_settings_gated`, with the amounts behind it when low memory held the
/// AI back, for the diagnostics (review 2026-12-17, A5-03/C5-08).
pub(super) fn punctuation_decision(
    app: &App,
    recording: bool,
) -> (
    Option<crate::settings::PunctuationSettings>,
    Option<crate::diagnostics::MemoryHold>,
) {
    use crate::memory_gate::Event;
    let Some(punctuation) = app
        .settings()
        .load()
        .ok()
        .map(|loaded| loaded.into_settings().punctuation)
        .filter(|punctuation| punctuation.mode == "local_ai")
    else {
        return (None, None);
    };
    if !punctuation.auto_rules_when_low_memory {
        return (Some(punctuation), None);
    }
    let model_mb = model_still_needs_mb(&polish_endpoint(app), &punctuation.model);
    let memory = crate::diagnostics::MemoryState::now();
    let (short, event, (needed_free_mb, needed_commit_mb)) = {
        let mut gate = MEMORY_GATE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let needed = gate.needed_mb(model_mb);
        let (short, event) = gate.observe(memory, model_mb, recording);
        (short, event, needed)
    };
    let hold = short.then(|| crate::diagnostics::MemoryHold {
        at_end: recording,
        free_mb: memory.map_or(0, |memory| memory.available_mb),
        needed_free_mb,
        model_mb,
        commit_free_mb: memory.and_then(|memory| memory.commit_free_mb),
        needed_commit_mb,
    });
    if event != Event::Nothing {
        // Take the model off now: it is the largest user of memory.
        let (endpoint, model) = (polish_endpoint(app), punctuation.model.clone());
        std::thread::spawn(move || {
            let _ = crate::polish::unload(&endpoint, &model);
        });
    }
    match event {
        Event::Nothing => {}
        Event::BecameTight => {
            let message =
                "メモリが少ないため、句読点は規則で打ちます（PC内のAIは一時的にやめました）";
            app.emit("user_notice", message);
            // This runs as a recording ends, while the indicator is still up: a plain
            // flash would be dropped then, so keep it until the indicator closes.
            app.flash_outcome(message);
        }
        Event::AskUser => {
            app.ask_about_memory();
        }
    }
    ((!short).then_some(punctuation), hold)
}

/// The Ollama address shared by polishing and punctuation.
pub(super) fn polish_endpoint(app: &App) -> String {
    app.settings()
        .load()
        .ok()
        .map(|loaded| loaded.into_settings().polish.endpoint)
        .unwrap_or_else(|| crate::polish::DEFAULT_ENDPOINT.into())
}

/// The polishing settings when that mode is turned on.
pub(super) fn polish_settings(app: &App) -> Option<crate::settings::PolishSettings> {
    app.settings()
        .load()
        .ok()
        .map(|loaded| loaded.into_settings().polish)
        .filter(|polish| polish.enabled)
}

pub(super) fn preferred_device(app: &App) -> Option<String> {
    let settings = app.settings().load().ok()?.into_settings();
    match settings.input_device {
        crate::settings::InputDevice::Endpoint { id, .. } => Some(id),
        crate::settings::InputDevice::SystemDefault => None,
    }
}

/// The English recognizer's folder to load next to the main one: only when the English
/// shortcut is on, the main recognizer cannot listen in English itself (Parakeet Japanese;
/// Whisper is multilingual and takes the English recordings itself), and Parakeet English
/// is installed. Otherwise None.
/// The model's files are checked against the catalog (size and hash) like the main model,
/// off the async runtime; files that are there but do not match are reported, not loaded.
pub(super) async fn english_dir(
    app: &App,
    settings: &crate::settings::Settings,
) -> Option<std::path::PathBuf> {
    if !settings.shortcuts.english_enabled
        || models::engine(&settings.recognition.preset) == "whisper"
    {
        return None;
    }
    let selection = app
        .model_roots()
        .ok()?
        .resolve(models::ENGLISH_PRESET)
        .ok()?;
    let (present, verified) = tokio::task::spawn_blocking(move || {
        let present = models::installed(&selection);
        let verified = present && models::verify(&selection).is_ok();
        (present, verified.then_some(selection.directory))
    })
    .await
    .ok()?;
    if present && verified.is_none() {
        notice(
            app,
            "英語のモデルのファイルが壊れているか、想定と違う版です。英語の認識は使えません。設定からモデルを入れ直してください",
        );
    }
    verified
}

/// The loaded main recognizer cannot take English recordings itself (Parakeet Japanese).
pub(super) fn needs_english_model(engine: &RuntimeEngine) -> bool {
    engine
        .selection()
        .is_some_and(|model| models::engine(&model.preset) != "whisper")
}

pub(super) fn selected_model(app: &App, preset: &str) -> Result<ModelSelection, String> {
    if let Some(model) = app.fixed_model() {
        return Ok(model);
    }
    if let Some(directory) = std::env::var_os("VOICEWEAVE_MODEL_DIR") {
        return Ok(ModelSelection {
            preset: "external".into(),
            directory: directory.into(),
        });
    }
    app.model_roots()?
        .resolve(preset)
        .map_err(|error| error.message().to_owned())
}

pub(super) async fn verified_model(app: &App, preset: &str) -> Result<ModelSelection, String> {
    let selection = selected_model(app, preset)?;
    tokio::task::spawn_blocking(move || {
        models::verify(&selection).map_err(|error| error.message().to_owned())?;
        Ok(selection)
    })
    .await
    .map_err(|_| "認識モデルの検査を完了できませんでした".to_owned())?
}

pub(super) fn engine_state(engine: &RuntimeEngine) -> EngineState {
    if engine.selection().is_some() {
        EngineState::Ready
    } else {
        EngineState::Unavailable
    }
}

pub(super) async fn apply_settings(
    app: &App,
    engine: &mut RuntimeEngine,
    coordinator: &mut Coordinator,
    phase: &Phase,
    status: &Mutex<EngineStatus>,
    candidate: Settings,
    revision: u64,
) -> Result<Settings, String> {
    if !matches!(coordinator.session, SessionState::Idle)
        || coordinator.engine == EngineState::Loading
    {
        return Err("処理中です。設定は変更していません".into());
    }
    candidate.validate().map_err(|error| error.to_string())?;
    let current = app
        .settings()
        .load()
        .map_err(|error| error.to_string())?
        .into_settings();
    if current.revision != revision {
        return Err("設定が別の操作で変更されました。再読み込みしてください".into());
    }
    // A later (fallback) preparation loads the English recognizer too, when it is wanted.
    // Turning English on or off with Parakeet as the main recognizer loads or frees the
    // English one: the engine is prepared again.
    // Staged, not set: whichever way this goes wrong, the previous setting comes back.
    use crate::engine::EngineBackend as _;
    let english = english_dir(app, &candidate).await;
    let english_changed = engine.backend_mut().english_dir != english;
    engine.backend_mut().stage_english(english);
    if candidate.recognition.mode == "cloud" {
        let saved = match app.settings().save(&candidate, revision) {
            Ok(saved) => {
                engine.backend_mut().confirm_config();
                saved
            }
            Err(error) => {
                engine.backend_mut().rollback_config();
                return Err(error.to_string());
            }
        };
        if current.recognition.mode != "cloud" && engine.device() != Some("cuda") {
            // Free the memory this PC's recognizer used on the CPU; it is loaded again only
            // if the cloud is slow or fails. On the GPU it stays, to stand in for the cloud
            // at once (its requests stalled now and then, 2026-12-09).
            let _ = engine.clear().await;
        }
        coordinator.engine = EngineState::Ready;
        phase.follow(coordinator);
        publish_engine(app, coordinator, engine, status);
        return Ok(saved);
    }
    let preset_changed = candidate.recognition.preset != current.recognition.preset;
    // Turning English on or off loads or frees its recognizer: the engine is prepared again.
    if preset_changed && std::env::var_os("VOICEWEAVE_MODEL_DIR").is_some() {
        engine.backend_mut().rollback_config();
        return Err("開発用のモデル指定を解除してからプリセットを変更してください".into());
    }
    let active_matches = engine.selection().is_some_and(|model| {
        model.preset == candidate.recognition.preset
            || (model.preset == "external" && std::env::var_os("VOICEWEAVE_MODEL_DIR").is_some())
    });
    if !preset_changed && !english_changed && active_matches {
        let saved = app.settings().save(&candidate, revision);
        match &saved {
            Ok(_) => engine.backend_mut().confirm_config(),
            Err(_) => engine.backend_mut().rollback_config(),
        }
        return saved.map_err(|error| error.to_string());
    }
    coordinator.engine = EngineState::Loading;
    phase.follow(coordinator);
    publish_engine(app, coordinator, engine, status);
    let selection = match verified_model(app, &candidate.recognition.preset).await {
        Ok(selection) => selection,
        Err(message) => {
            engine.backend_mut().rollback_config();
            coordinator.engine = engine_state(engine);
            return Err(message);
        }
    };
    let result = engine
        .apply(selection, || {
            app.settings()
                .save(&candidate, revision)
                .map_err(|error| error.to_string())
        })
        .await;
    coordinator.engine = engine_state(engine);
    if result.is_ok() {
        // Also on screen: switching takes a while and the settings window may be behind.
        app.flash("認識エンジンの準備ができました");
    }
    result.map_err(|failure| {
        let recovery = if failure.restored {
            "以前の認識エンジンに戻しました"
        } else if failure.restart_required {
            "エンジンの終了状態を確認できないため、アプリを再起動してください"
        } else {
            "エンジンは利用できません。再準備してください"
        };
        format!("{}。{}", failure.message, recovery)
    })
}

#[cfg(test)]
mod tests {
    use super::streams_while_speaking;

    #[test]
    fn whisper_on_the_cpu_does_not_recognize_while_speaking() {
        assert!(streams_while_speaking(Some("standard"), Some("cuda")));
        assert!(streams_while_speaking(Some("accurate"), Some("cuda")));
        assert!(!streams_while_speaking(Some("standard"), Some("cpu")));
        assert!(!streams_while_speaking(Some("accurate"), Some("cpu")));
        // Parakeet is made for the CPU.
        assert!(streams_while_speaking(Some("parakeet-ja"), Some("cpu")));
        // Nothing loaded yet: the setting alone decides.
        assert!(streams_while_speaking(None, None));
    }
}
