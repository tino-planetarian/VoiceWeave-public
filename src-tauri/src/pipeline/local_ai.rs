//! The local AI (Ollama) that punctuates: whether this PC has the memory for it, loading it
//! ahead of time, and asking it.

use super::cancel::CancelToken;
use super::host::App;
use super::options::Options;
use crate::diagnostics::MemoryHold;
use crate::memory::gate::{Event, Gate};
use crate::ollama;
use crate::punctuation::{self, PunctuationCalls, PunctuationSteps};
use crate::settings::PunctuationSettings;
use std::sync::{Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

/// Same threshold as the rule-based punctuation: shorter texts are left as they are.
const PUNCTUATION_RUN: usize = 24;
/// How long the memory check waits for Ollama: it runs as a recording starts and ends.
const ASK_TIMEOUT: Duration = Duration::from_millis(400);

pub(super) struct LocalAi {
    app: App,
    /// Whether the PC is short of memory, over all recordings (`memory::gate`).
    gate: Mutex<Gate>,
    /// What each model takes of the PC's memory (RAM) when loaded, in MB: its size on disk
    /// until it has been seen loaded, then the part Ollama keeps outside the GPU's memory
    /// (on a PC with a GPU most of it sits there; review 2026-12-17, A5-03). Updated each
    /// time it is seen loaded.
    sizes: Mutex<Vec<(String, u64)>>,
}

impl LocalAi {
    pub(super) fn new(app: App) -> Self {
        Self {
            app,
            gate: Mutex::new(Gate::new()),
            sizes: Mutex::new(Vec::new()),
        }
    }

    /// Memory the model still needs, in MB: 0 when it is loaded already, what it takes of
    /// the PC's memory otherwise, and 0 when Ollama does not answer (the model cannot be
    /// used then anyway).
    fn still_needs_mb(&self, endpoint: &str, model: &str) -> u64 {
        let loaded = ollama::loaded_ram_mb(endpoint, model, ASK_TIMEOUT);
        let mut sizes = self.sizes.lock().unwrap_or_else(PoisonError::into_inner);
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
        let Some(size) = ollama::model_size_mb(endpoint, model, ASK_TIMEOUT) else {
            return 0;
        };
        sizes.push((model.to_owned(), size));
        size
    }

    /// The local AI's punctuation settings, or None when the rules are to be used: the user
    /// chose the rules, or the PC is short of memory (unless the user turned that off). With
    /// it, the amounts behind it when low memory held the AI back, for the diagnostics
    /// (review 2026-12-17, A5-03/C5-08).
    /// `at_end`: a finished recording is asking (counted toward the question to the user).
    /// Asks Ollama (up to `ASK_TIMEOUT` twice).
    pub(super) fn decide(
        &self,
        options: &Options,
        at_end: bool,
    ) -> (Option<PunctuationSettings>, Option<MemoryHold>) {
        let Some(punctuation) = options.punctuation.clone() else {
            return (None, None);
        };
        if !punctuation.auto_rules_when_low_memory {
            return (Some(punctuation), None);
        }
        let model_mb = self.still_needs_mb(&options.ollama, &punctuation.model);
        let memory = self.app.memory_now();
        let (short, event, (needed_free_mb, needed_commit_mb)) = {
            let mut gate = self.gate.lock().unwrap_or_else(PoisonError::into_inner);
            let needed = gate.needed_mb(model_mb);
            let (short, event) = gate.observe(memory, model_mb, at_end);
            (short, event, needed)
        };
        let hold = short.then(|| MemoryHold {
            at_end,
            free_mb: memory.map_or(0, |memory| memory.available_mb),
            needed_free_mb,
            model_mb,
            commit_free_mb: memory.and_then(|memory| memory.commit_free_mb),
            needed_commit_mb,
        });
        if event != Event::Nothing {
            // Take the model off now: it is the largest user of memory.
            let (endpoint, model) = (options.ollama.clone(), punctuation.model.clone());
            std::thread::spawn(move || {
                let _ = ollama::unload(&endpoint, &model);
            });
        }
        match event {
            Event::Nothing => {}
            // This runs as a recording ends, while the indicator is still up: a plain
            // notice would be dropped then, so it is kept until the indicator closes.
            Event::BecameTight => self.app.outcome_notice(
                "メモリが少ないため、句読点は規則で打ちます（PC内のAIは一時的にやめました）",
            ),
            Event::AskUser => self.app.ask_about_memory(),
        }
        ((!short).then_some(punctuation), hold)
    }
}

/// Loads a model in the background; errors surface when it is used.
pub(super) fn warm_up(endpoint: &str, model: &str) -> JoinHandle<()> {
    let (endpoint, model) = (endpoint.to_owned(), model.to_owned());
    std::thread::spawn(move || {
        let _ = ollama::warm_up(&endpoint, &model);
    })
}

/// The model is loaded already: asking it will not wait for that.
pub(super) fn is_loaded(endpoint: &str, model: &str) -> bool {
    ollama::is_loaded(endpoint, model, ASK_TIMEOUT) == Some(true)
}

/// Punctuates `text` in the background (`punctuation::punctuate`).
pub(super) fn punctuate(
    endpoint: &str,
    model: String,
    text: String,
    cancel: CancelToken,
) -> JoinHandle<(String, PunctuationCalls, PunctuationSteps)> {
    let endpoint = endpoint.to_owned();
    std::thread::spawn(move || {
        punctuation::punctuate(
            &endpoint,
            &model,
            &text,
            PUNCTUATION_RUN,
            punctuation::BUDGET,
            &|| cancel.cancelled(),
        )
    })
}
