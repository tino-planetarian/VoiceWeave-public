//! The shortcut keys: which are registered, and what a press does.

use crate::desktop::hotkeys::{self, HotkeyEvent, HotkeyService, ShortcutCapture};
use crate::desktop::shortcut::{self, Bindings, ShortcutError};
use crate::pipeline::PipelineSender;
use crate::settings::{Settings, SettingsStore};
use tauri::{AppHandle, Emitter, Manager};

/// The shortcuts a settings value asks for; the polish key only while that mode is on.
fn bindings_of(settings: &Settings) -> Result<Bindings, ShortcutError> {
    let bindings = shortcut::parse_bindings(
        &settings.shortcuts.record,
        &settings.shortcuts.repaste,
        settings
            .polish
            .enabled
            .then_some(settings.polish.shortcut.as_str()),
    )?;
    let bindings = shortcut::with_compose(
        bindings,
        (settings.polish.enabled && settings.polish.compose_enabled)
            .then_some(settings.polish.compose_shortcut.as_str()),
    )?;
    shortcut::with_english(
        bindings,
        settings
            .shortcuts
            .english_enabled
            .then_some(settings.shortcuts.english.as_str()),
    )
}

/// Registers the saved shortcuts if they parse, otherwise the defaults; a set that another
/// program holds at start-up falls back to the defaults too.
pub(super) fn start(app: &AppHandle, pipeline: Option<PipelineSender>) -> Result<(), String> {
    let saved = app
        .state::<SettingsStore>()
        .load()
        .ok()
        .and_then(|loaded| bindings_of(&loaded.into_settings()).ok());
    let defaults = bindings_of(&Settings::default()).expect("default shortcuts parse");
    let requested = saved.unwrap_or(defaults);
    app.manage(ShortcutCapture::default());
    let hotkeys = HotkeyService::start(requested, on_press(app.clone(), pipeline))?;
    let held = hotkeys.status();
    if !held.covers(requested) && requested != defaults && hotkeys.rebind(defaults).is_ok() {
        let _ = app.emit(
            "user_notice",
            "保存したショートカットを登録できなかったため、F8 と Ctrl+Alt+V を使います",
        );
    }
    app.manage(hotkeys);
    Ok(())
}

fn on_press(app: AppHandle, pipeline: Option<PipelineSender>) -> impl Fn(HotkeyEvent) + Send {
    #[cfg(debug_assertions)]
    let probe = std::sync::Arc::new(super::input_probe::Probe::default());
    move |event| {
        // A shortcut field is waiting for keys: report the press, do not act on it.
        if app.state::<ShortcutCapture>().active() {
            let _ = app.emit("shortcut_captured", name(event));
            return;
        }
        #[cfg(debug_assertions)]
        if super::input_probe_enabled() {
            super::input_probe::run(app.clone(), event, probe.clone());
            return;
        }
        if let Some(pipeline) = &pipeline {
            pipeline.dispatch(&app, event);
            return;
        }
        let message = match event {
            HotkeyEvent::Record
            | HotkeyEvent::Polish
            | HotkeyEvent::Compose
            | HotkeyEvent::English => "録音機能は準備中です",
            HotkeyEvent::Repaste => "直前の認識結果はありません",
            HotkeyEvent::Cancel => return,
        };
        let _ = app.emit("user_notice", message);
    }
}

/// The settings screen's name for a key.
fn name(event: HotkeyEvent) -> &'static str {
    match event {
        HotkeyEvent::Record => "record",
        HotkeyEvent::Repaste => "repaste",
        HotkeyEvent::Polish => "polish",
        HotkeyEvent::Compose => "compose",
        HotkeyEvent::English => "english",
        HotkeyEvent::Cancel => "cancel",
    }
}

/// Register changed shortcuts before saving them. Returns the previous pair to restore
/// if the save then fails; an error leaves the old shortcuts registered and unsaved.
pub(super) fn apply(app: &AppHandle, candidate: &Settings) -> Result<Option<Bindings>, String> {
    let requested = bindings_of(candidate).map_err(|error| error.message())?;
    // Compare with what is actually registered, not with the saved file: after a
    // start-up fallback to the defaults, saving the same set retries registration.
    let service = app.state::<HotkeyService>();
    let previous = service.bound();
    let held = service.status();
    if !hotkeys::needs_rebind(requested, previous, held) {
        return Ok(None);
    }
    service
        .rebind(requested)
        .map_err(|_| {
            "ショートカットを登録できませんでした。ほかのアプリが使っている可能性があります。以前のショートカットのままです"
                .to_owned()
        })?;
    Ok(Some(previous))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mode_that_is_off_asks_for_no_key() {
        let mut settings = Settings::default();
        settings.polish.enabled = false;
        settings.polish.compose_enabled = true;
        settings.shortcuts.english_enabled = false;
        let bindings = bindings_of(&settings).unwrap();
        assert!(bindings.polish.is_none() && bindings.compose.is_none());
        assert!(bindings.english.is_none());
        settings.polish.enabled = true;
        settings.shortcuts.english_enabled = true;
        let bindings = bindings_of(&settings).unwrap();
        assert!(bindings.polish.is_some() && bindings.compose.is_some());
        assert!(bindings.english.is_some());
        settings.polish.compose_enabled = false;
        assert!(bindings_of(&settings).unwrap().compose.is_none());
    }
}
