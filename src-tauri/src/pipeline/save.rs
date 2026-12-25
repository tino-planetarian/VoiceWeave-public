//! A settings change: checked, the recognizer switched to it when it needs another model,
//! and saved only if all of that worked.

use super::recognizer::{english_dir, verified_model};
use super::run::Pipeline;
use crate::pipeline::coordinator::EngineState;
use crate::recognizer::engine::{ApplyFailure, EngineBackend as _};
use crate::settings::Settings;

impl Pipeline {
    pub(super) async fn save_settings(
        &mut self,
        candidate: Settings,
        revision: u64,
    ) -> Result<Settings, String> {
        let app = self.desk.app.clone();
        if !self.desk.is_idle() || self.desk.coordinator.engine == EngineState::Loading {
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
        let english = english_dir(&app, &candidate).await;
        let backend = self.recognizer.slot.backend_mut();
        let english_changed = backend.english_dir != english;
        backend.stage_english(english);
        if candidate.recognition.mode == "cloud" {
            let saved = self.store(&candidate, revision)?;
            if current.recognition.mode != "cloud" && !self.recognizer.on_gpu() {
                // Free the memory this PC's recognizer used on the CPU; it is loaded again only
                // if the cloud is slow or fails. On the GPU it stays, to stand in for the cloud
                // at once (its requests stalled now and then, 2026-12-09).
                self.recognizer.clear().await;
            }
            self.desk.coordinator.engine = EngineState::Ready;
            self.desk.follow();
            self.desk.publish(&self.recognizer);
            return Ok(saved);
        }
        let preset = &candidate.recognition.preset;
        let preset_changed = *preset != current.recognition.preset;
        let fixed = app.fixed_model().is_some();
        if preset_changed && fixed {
            self.recognizer.slot.backend_mut().rollback_config();
            return Err("開発用のモデル指定を解除してからプリセットを変更してください".into());
        }
        let loaded = self
            .recognizer
            .preset()
            .is_some_and(|loaded| loaded == preset || (loaded == "external" && fixed));
        if loaded && !preset_changed && !english_changed {
            return self.store(&candidate, revision);
        }
        self.desk.coordinator.engine = EngineState::Loading;
        self.desk.follow();
        self.desk.publish(&self.recognizer);
        let switched = match verified_model(&app, preset).await {
            Ok(model) => {
                let switched = self
                    .recognizer
                    .slot
                    .apply(model, || {
                        app.settings()
                            .save(&candidate, revision)
                            .map_err(|error| error.to_string())
                    })
                    .await;
                switched.map_err(explain)
            }
            Err(message) => {
                self.recognizer.slot.backend_mut().rollback_config();
                Err(message)
            }
        };
        self.desk.coordinator.engine = self.recognizer.state();
        if switched.is_ok() {
            // Also on screen: switching takes a while and the settings window may be behind.
            app.flash("認識エンジンの準備ができました");
        }
        switched
    }

    /// Saves, and keeps the staged English setting only if that worked.
    fn store(&mut self, candidate: &Settings, revision: u64) -> Result<Settings, String> {
        let saved = self.desk.app.settings().save(candidate, revision);
        let backend = self.recognizer.slot.backend_mut();
        match &saved {
            Ok(_) => backend.confirm_config(),
            Err(_) => backend.rollback_config(),
        }
        saved.map_err(|error| error.to_string())
    }
}

fn explain(failure: ApplyFailure) -> String {
    let recovery = if failure.restored {
        "以前の認識エンジンに戻しました"
    } else if failure.restart_required {
        "エンジンの終了状態を確認できないため、アプリを再起動してください"
    } else {
        "エンジンは利用できません。再準備してください"
    };
    format!("{}。{}", failure.message, recovery)
}
