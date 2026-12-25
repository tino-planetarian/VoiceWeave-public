//! Typing or copying a text, and telling the user what came of it.

use super::cancel::CancelToken;
use super::desk::{Desk, Failure};
use super::session::StopNote;
use crate::desktop::input::{CopiedReason, DeliveryOutcome, Target};
use crate::diagnostics::{FailureCode, FailureStage, Outcome};

const NO_LAST_RESULT: &str = "直前の結果はありません";

/// The outcome message for a session whose recording stopped by itself, if any.
fn stop_outcome_message(note: StopNote, outcome: &DeliveryOutcome) -> Option<String> {
    let reason = match note {
        StopNote::MaxDuration => "300秒の上限で録音が自動的に止まりました",
        StopNote::Gap => "録音中に音声が途切れたため、録音を止めました",
        StopNote::Locked => "画面がロックされたため、録音・入力を止めました",
        StopNote::Resumed => "スリープから復帰したため、録音・入力を止めました",
    };
    // Stopped by the PC, not the user: a cancel it caused is said with the reason.
    let by_pc = matches!(note, StopNote::Locked | StopNote::Resumed);
    let copied = match note {
        StopNote::Gap => "途切れるまでの部分をクリップボードにコピーしました（入力はしていません）。確かめてからCtrl+Vで貼り付けてください",
        StopNote::MaxDuration => "そこまでの内容をコピーしました（入力はしていません）。確かめてからCtrl+Vで貼り付けてください",
        _ => "結果はクリップボードにコピーしました（入力はしていません）。確かめてからCtrl+Vで貼り付けてください",
    };
    let tail = match outcome {
        // The keys were sent; whether the window took them is not known (review 2026-12,
        // N-14). Only the time limit types: the others are copy-only.
        DeliveryOutcome::SentUnverified if note == StopNote::MaxDuration => {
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

impl Desk {
    /// Types `text` into `target`, or only copies it: without a target, and in a session
    /// that may not type (`SessionFlags::copy_only`). None: the task for it failed.
    pub(super) async fn deliver(
        &self,
        text: String,
        target: Option<Target>,
        cancel: &CancelToken,
    ) -> Option<DeliveryOutcome> {
        let copy_only = self.shared.session.copy_only();
        let target = target.filter(|_| !copy_only);
        let (app, cancel) = (self.app.clone(), cancel.clone());
        let delivered = tokio::task::spawn_blocking(move || {
            // Esc goes back to the window being typed into before any key is sent, not at
            // the pipeline's next tick (review 2026-12-09, C2-04).
            let released = app
                .hotkeys()
                .and_then(|service| service.release_escape_now());
            (released, app.deliver(&text, target, &cancel))
        })
        .await
        .ok();
        let outcome = delivered.map(|(released, outcome)| {
            // Counted, kept across restarts (review 2026-12-10, C3-02).
            if let Some(result) = released {
                let state = self.app.diagnostics().escape_released(result);
                self.app.emit_to("main", "diagnostics", state);
            }
            outcome
        });
        self.tell_delivered(outcome.as_ref(), copy_only);
        outcome
    }

    fn tell_delivered(&self, outcome: Option<&DeliveryOutcome>, copy_only: bool) {
        let Some(outcome) = outcome else {
            self.app.outcome_notice("入力処理を完了できませんでした");
            return;
        };
        let stopped = self
            .shared
            .session
            .note()
            .and_then(|note| stop_outcome_message(note, outcome));
        if let Some(message) = stopped {
            self.app.outcome_notice(&message);
            return;
        }
        self.app.outcome_notice(match outcome {
            // Advice is said once the indicator closes, at most every ten minutes, and never
            // in place of a warning this recording already gave (review 2026-12, G-10): then
            // the ten minutes are not used up either.
            DeliveryOutcome::SentUnverified => {
                let quiet = !crate::desktop::overlay::outcome_given();
                match quiet.then(|| self.app.memory_advice()).flatten() {
                    Some(advice) => advice,
                    None => return self.app.notice("貼り付けを実行しました"),
                }
            }
            DeliveryOutcome::Cancelled => "入力を取り消しました。直前の結果は保持しています",
            DeliveryOutcome::CopiedOnly(CopiedReason::Cancelled) => {
                "入力を取り消しました。結果はクリップボードと直前の結果にあります"
            }
            DeliveryOutcome::CopiedOnly(CopiedReason::NoTarget) if copy_only => {
                "結果をクリップボードにコピーしました（入力はしていません）。確かめてからCtrl+Vで貼り付けてください"
            }
            // Something else is on the clipboard now: Ctrl+V would enter that (review
            // 2026-12-09, C2-06).
            DeliveryOutcome::CopiedOnly(CopiedReason::ClipboardChanged) => {
                "クリップボードが別の内容に変わったため、入力していません（クリップボードの内容は今回の結果ではありません）。直前の結果は再入力のショートカットで入力できます"
            }
            DeliveryOutcome::CopiedOnly(_) => {
                "入力先が変わったため、入力せずに結果をコピーしました。確かめてからCtrl+Vで貼り付けてください"
            }
            DeliveryOutcome::ClipboardUnavailable => {
                "クリップボードを使用できません。直前の結果は保持しています"
            }
            // Copied first, then the keys failed part way: some may have arrived.
            DeliveryOutcome::SendFailed(_) => {
                "貼り付けの送信が途中で失敗しました。入力先を確かめてから、必要ならCtrl+Vで貼り付けてください（結果はクリップボードと直前の結果にあります）"
            }
        });
    }

    /// The recording's outcome from what came of its text; a failure is recorded.
    pub(super) fn outcome_of(&self, delivered: Option<DeliveryOutcome>) -> Outcome {
        let code = match delivered {
            Some(DeliveryOutcome::SentUnverified) => return Outcome::SentUnverified,
            Some(DeliveryOutcome::Cancelled)
            | Some(DeliveryOutcome::CopiedOnly(CopiedReason::Cancelled)) => {
                return Outcome::Cancelled
            }
            Some(DeliveryOutcome::CopiedOnly(_)) => return Outcome::CopiedOnly,
            Some(DeliveryOutcome::ClipboardUnavailable) => FailureCode::ClipboardUnavailable,
            Some(DeliveryOutcome::SendFailed(_)) => FailureCode::SendFailed,
            None => FailureCode::DeliveryTask,
        };
        self.failed(Failure::new(FailureStage::Delivery, code));
        Outcome::Failed
    }

    /// Copies `text` without typing: a missing target makes the input service copy only, and
    /// no key can be sent. None: the task for it failed.
    pub(super) async fn copy(&self, text: String, cancel: &CancelToken) -> Option<DeliveryOutcome> {
        let (app, cancel) = (self.app.clone(), cancel.clone());
        tokio::task::spawn_blocking(move || app.deliver(&text, None, &cancel))
            .await
            .ok()
    }

    /// The text of the last recording, when nothing else is going on.
    fn last_text(&self) -> Option<String> {
        self.coordinator
            .last_result
            .clone()
            .filter(|_| self.coordinator.can_repaste())
    }

    /// Types the last result again. Returns whether it was tried.
    pub(super) async fn repaste(&self, target: Option<Target>, cancel: &CancelToken) -> bool {
        if cancel.cancelled() {
            self.app.notice("再貼り付けを取り消しました");
            return false;
        }
        let Some(text) = self.last_text() else {
            self.app.notice(NO_LAST_RESULT);
            return false;
        };
        self.delivering();
        self.deliver(text, target, cancel).await;
        true
    }

    pub(super) async fn copy_last_result(&self, cancel: &CancelToken) {
        if cancel.cancelled() {
            self.app.notice("コピーを取り消しました");
            return;
        }
        let Some(text) = self.last_text() else {
            self.app.notice(NO_LAST_RESULT);
            return;
        };
        self.delivering();
        self.app.notice(match self.copy(text, cancel).await {
            Some(DeliveryOutcome::CopiedOnly(CopiedReason::NoTarget)) => {
                "直前の結果をコピーしました。必要な場所へ手動で貼り付けてください"
            }
            Some(DeliveryOutcome::CopiedOnly(CopiedReason::Cancelled)) => {
                "取消前にコピー済みです。直前の結果も保持しています"
            }
            Some(DeliveryOutcome::Cancelled) => "コピーを取り消しました",
            Some(DeliveryOutcome::CopiedOnly(CopiedReason::ClipboardChanged)) => {
                "コピー後にクリップボードが変わった可能性があります"
            }
            Some(DeliveryOutcome::ClipboardUnavailable) | None => {
                "クリップボードへコピーできませんでした"
            }
            Some(_) => "コピーの結果を確認できませんでした",
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTES: [StopNote; 4] = [
        StopNote::MaxDuration,
        StopNote::Gap,
        StopNote::Locked,
        StopNote::Resumed,
    ];

    #[test]
    fn a_recording_that_stopped_by_itself_says_why_with_its_outcome() {
        let sent = DeliveryOutcome::SentUnverified;
        let copied = DeliveryOutcome::CopiedOnly(CopiedReason::NoTarget);
        let cancelled = DeliveryOutcome::CopiedOnly(CopiedReason::Cancelled);
        assert!(stop_outcome_message(StopNote::MaxDuration, &sent)
            .is_some_and(|message| message.contains("300秒")
                && message.contains("貼り付けを実行しました")
                && message.contains("確かめて")));
        // Neither typed nor copied: the stop is still explained.
        for note in NOTES {
            for failed in [
                DeliveryOutcome::ClipboardUnavailable,
                DeliveryOutcome::SendFailed(5),
            ] {
                assert!(stop_outcome_message(note, &failed)
                    .is_some_and(|message| message.contains("直前の結果は保持")));
            }
        }
        assert!(stop_outcome_message(StopNote::MaxDuration, &copied)
            .is_some_and(|message| message.contains("コピーしました")));
        assert!(stop_outcome_message(StopNote::Gap, &copied)
            .is_some_and(|message| message.contains("入力はしていません")));
        // A gap is never typed, so no message claims it was; cancels keep their own.
        assert_eq!(stop_outcome_message(StopNote::Gap, &sent), None);
        assert_eq!(
            stop_outcome_message(StopNote::MaxDuration, &cancelled),
            None
        );
        // A lock or a wake-up is said with the outcome, as the notice at the stop is not
        // shown while the indicator is up.
        assert!(stop_outcome_message(StopNote::Locked, &copied)
            .is_some_and(|message| message.starts_with("画面がロックされた")));
        assert!(stop_outcome_message(StopNote::Resumed, &copied)
            .is_some_and(|message| message.starts_with("スリープから復帰")));
        // A cancel caused by the lock is said with it; one by the user keeps its own.
        assert!(stop_outcome_message(StopNote::Locked, &cancelled)
            .is_some_and(|message| message.contains("クリップボードにコピー")));
        assert!(
            stop_outcome_message(StopNote::Resumed, &DeliveryOutcome::Cancelled)
                .is_some_and(|message| message.contains("直前の結果は保持"))
        );
        assert_eq!(
            stop_outcome_message(StopNote::Gap, &DeliveryOutcome::Cancelled),
            None
        );
        // Another text on the clipboard: never "paste it" (C2-06).
        let changed = DeliveryOutcome::CopiedOnly(CopiedReason::ClipboardChanged);
        for note in NOTES {
            assert!(stop_outcome_message(note, &changed)
                .is_some_and(|message| !message.contains("Ctrl+V")
                    && message.contains("今回の結果ではありません")));
        }
    }
}
