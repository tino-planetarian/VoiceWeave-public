//! The settings one recording works with, read once when it starts: a save is refused until
//! it has ended, so they cannot change meanwhile.

use super::host::App;
use crate::settings::{InputDevice, PolishSettings, PunctuationSettings, Settings};
use crate::text::dictionary::DictionaryEntry;

#[derive(Clone, Debug)]
pub(super) struct Options {
    /// "クラウドで認識": recordings go to Groq; this PC's recognizer is only the fallback.
    pub(super) cloud: bool,
    /// The words told to this PC's recognizer go to Groq too.
    pub(super) cloud_hints: bool,
    /// Recognition while speaking. Off in the cloud mode: there the whole recording is sent
    /// once, after the stop.
    pub(super) streaming: bool,
    /// The text recognized while speaking is shown live.
    pub(super) live_preview: bool,
    pub(super) screen_context: bool,
    /// The text box is followed after typing, for the words the user corrects.
    pub(super) watch_corrections: bool,
    pub(super) paragraphs: bool,
    pub(super) remove_fillers: bool,
    pub(super) tidy_numbers: bool,
    pub(super) fix_restatements: bool,
    pub(super) dictionary: Vec<DictionaryEntry>,
    /// The field glossary's terms, and the same by topic for the recognizer's second pass.
    pub(super) glossary: Vec<String>,
    pub(super) glossary_topics: Vec<Vec<String>>,
    /// Polishing, when that mode is turned on.
    pub(super) polish: Option<PolishSettings>,
    /// The local AI's punctuation, when it is chosen.
    pub(super) punctuation: Option<PunctuationSettings>,
    /// Punctuation at all, by the rules or the local AI. Turned off with
    /// VOICEWEAVE_PUNCTUATION=off, for before/after comparisons (review 2026-12-14, C4-12);
    /// the tidying of marks and the closing 。 stay.
    pub(super) punctuate: bool,
    /// The Ollama address shared by polishing and punctuation.
    pub(super) ollama: String,
    /// The chosen microphone; None: the system's default.
    pub(super) microphone: Option<String>,
}

/// What holds when the settings cannot be read: the words stay as they were recognized
/// (no dictionary, no rules that remove or rewrite), and nothing optional is turned on.
impl Default for Options {
    fn default() -> Self {
        Self {
            cloud: false,
            cloud_hints: false,
            streaming: true,
            live_preview: false,
            screen_context: false,
            watch_corrections: false,
            paragraphs: true,
            remove_fillers: false,
            tidy_numbers: false,
            fix_restatements: false,
            dictionary: Vec::new(),
            glossary: Vec::new(),
            glossary_topics: Vec::new(),
            polish: None,
            punctuation: None,
            punctuate: true,
            ollama: crate::ollama::DEFAULT_ENDPOINT.into(),
            microphone: None,
        }
    }
}

impl From<Settings> for Options {
    fn from(settings: Settings) -> Self {
        let cloud = settings.recognition.mode == "cloud";
        let streaming = settings.streaming && !cloud;
        Self {
            cloud,
            cloud_hints: settings.recognition.cloud_hints,
            streaming,
            live_preview: streaming && settings.live_preview,
            screen_context: settings.screen_context,
            watch_corrections: settings.watch_corrections,
            paragraphs: settings.paragraphs,
            remove_fillers: settings.remove_fillers,
            tidy_numbers: settings.tidy_numbers,
            fix_restatements: settings.fix_restatements,
            glossary: crate::text::glossary::terms(&settings.dictionary.glossary),
            glossary_topics: crate::text::glossary::topics(&settings.dictionary.glossary),
            dictionary: settings.dictionary.entries,
            ollama: settings.polish.endpoint.clone(),
            polish: Some(settings.polish).filter(|polish| polish.enabled),
            punctuation: Some(settings.punctuation)
                .filter(|punctuation| punctuation.mode == "local_ai"),
            punctuate: true,
            microphone: match settings.input_device {
                InputDevice::Endpoint { id, .. } => Some(id),
                InputDevice::SystemDefault => None,
            },
        }
    }
}

impl Options {
    pub(super) fn load(app: &App) -> Self {
        let mut options = app
            .settings()
            .load()
            .map(|loaded| Self::from(loaded.into_settings()))
            .unwrap_or_default();
        options.punctuate = std::env::var("VOICEWEAVE_PUNCTUATION").as_deref() != Ok("off");
        options
    }

    /// The words told to the recognizer: the dictionary's, then those seen on the screen.
    pub(super) fn hints(&self, screen: &[String]) -> Vec<String> {
        crate::desktop::screen::with_hints(crate::text::dictionary::hints(&self.dictionary), screen)
    }
}

/// "クラウドで認識", as saved now (between recordings).
pub(super) fn cloud_mode(app: &App) -> bool {
    Options::load(app).cloud
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cloud_mode_sends_the_recording_once_so_nothing_runs_while_speaking() {
        let mut settings = Settings {
            live_preview: true,
            ..Settings::default()
        };
        let options = Options::from(settings.clone());
        assert!(options.streaming && options.live_preview && !options.cloud);
        settings.recognition.mode = "cloud".into();
        let options = Options::from(settings.clone());
        assert!(options.cloud && !options.streaming && !options.live_preview);
        // Without recognition while speaking there is nothing to show live.
        settings.recognition.mode = "local".into();
        settings.streaming = false;
        assert!(!Options::from(settings).live_preview);
    }

    #[test]
    fn a_mode_that_is_off_has_no_settings() {
        let mut settings = Settings::default();
        settings.polish.enabled = false;
        settings.punctuation.mode = "rules".into();
        let options = Options::from(settings.clone());
        assert!(options.polish.is_none() && options.punctuation.is_none());
        settings.polish.enabled = true;
        settings.punctuation.mode = "local_ai".into();
        let options = Options::from(settings);
        assert!(options.polish.is_some() && options.punctuation.is_some());
    }

    #[test]
    fn unreadable_settings_leave_the_words_as_recognized() {
        let options = Options::default();
        assert!(options.dictionary.is_empty() && options.glossary.is_empty());
        assert!(!options.remove_fillers && !options.tidy_numbers && !options.fix_restatements);
        assert!(options.polish.is_none() && options.punctuation.is_none());
        assert!(!options.cloud && !options.screen_context && !options.live_preview);
        assert!(!options.watch_corrections);
        // These only change how the text is laid out, or how soon it comes.
        assert!(options.streaming && options.paragraphs);
    }
}
