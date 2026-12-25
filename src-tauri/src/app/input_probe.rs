//! Development only (`VOICEWEAVE_TEST_INPUT=1`): a key types a fixed text, to try the typing
//! into other apps without recording. `VOICEWEAVE_TEST_INPUT_DELAY_MS` waits before it
//! (at most 10000), to change the window meanwhile.

use crate::desktop::hotkeys::HotkeyEvent;
use crate::desktop::input::{self, DeliveryOutcome};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter};

#[derive(Default)]
pub(super) struct Probe {
    last: Mutex<Option<String>>,
    busy: AtomicBool,
}

pub(super) fn run(app: AppHandle, event: HotkeyEvent, state: Arc<Probe>) {
    if event == HotkeyEvent::Cancel {
        return;
    }
    if state.busy.swap(true, Ordering::AcqRel) {
        let _ = app.emit("user_notice", "入力処理中です");
        return;
    }
    let target = input::capture_target();
    let text = match event {
        HotkeyEvent::Record | HotkeyEvent::Polish | HotkeyEvent::Compose | HotkeyEvent::English => {
            let text = "音声入力の確認です。FDF2026".to_owned();
            if let Ok(mut last) = state.last.lock() {
                *last = Some(text.clone());
            }
            text
        }
        HotkeyEvent::Cancel => unreachable!("returned above"),
        HotkeyEvent::Repaste => match state.last.lock().ok().and_then(|last| last.clone()) {
            Some(text) => text,
            None => {
                state.busy.store(false, Ordering::Release);
                let _ = app.emit("user_notice", "直前の結果はありません");
                return;
            }
        },
    };
    let delay_ms = std::env::var("VOICEWEAVE_TEST_INPUT_DELAY_MS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|value| *value <= 10_000)
        .unwrap_or(0);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(delay_ms));
        let outcome = input::deliver(&text, target, &|| false);
        let message = match outcome {
            DeliveryOutcome::Cancelled => "入力を取り消しました",
            DeliveryOutcome::SentUnverified => "貼り付けを実行しました",
            DeliveryOutcome::CopiedOnly(_) => {
                "コピーしました。対象またはキー状態を確認し、必要なら手動で貼り付けてください"
            }
            DeliveryOutcome::ClipboardUnavailable => "クリップボードを使用できません",
            DeliveryOutcome::SendFailed(_) => {
                "キー送信に失敗しました。必要なら手動で貼り付けてください"
            }
        };
        let _ = app.emit("user_notice", message);
        state.busy.store(false, Ordering::Release);
    });
}
