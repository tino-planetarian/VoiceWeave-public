//! The last step, typing the text: a cancel or a lock while the text waits to be typed, and
//! a text that could not be typed (review 2026-12-25, A6-04).

use super::*;
use crate::desktop::input::{CopiedReason, DeliveryOutcome};
use crate::diagnostics::FailureCode;

/// A recording whose text is copied and waits to be typed (a key is still held down).
async fn waiting_to_type() -> Harness {
    let harness = Harness::start().await;
    harness.fake.hold_typing(true);
    harness.record().await;
    harness.press_record().await;
    harness.wait_for(Stage::Delivering).await;
    harness
}

/// The text is still the last result, and pasting it works.
async fn pastes_the_last_result(harness: &Harness) {
    harness.fake.hold_typing(false);
    harness.press(HotkeyEvent::Repaste);
    harness
        .wait_until("the re-paste", |harness| {
            harness.fake.delivered() == vec![typed()]
        })
        .await;
    harness.wait_for(Stage::Idle).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancel_while_the_text_waits_to_be_typed_types_nothing() {
    let harness = waiting_to_type().await;
    // Esc belongs to the other programs again by now; the tray still cancels.
    harness.pipeline.cancel_from(&harness.app());
    harness.wait_ended(1).await;
    assert!(harness.fake.delivered().is_empty());
    assert_eq!(harness.fake.report().outcome, Outcome::Cancelled);
    let told = harness.fake.notices();
    assert!(told.contains(&"処理の取消を試みます。完了済みの操作は戻せません".to_owned()));
    assert_eq!(
        told.last().map(String::as_str),
        Some("入力を取り消しました。結果はクリップボードと直前の結果にあります")
    );
    pastes_the_last_result(&harness).await;
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lock_while_the_text_waits_to_be_typed_types_nothing() {
    let harness = waiting_to_type().await;
    assert!(harness.lock());
    harness.wait_ended(1).await;
    assert!(harness.fake.delivered().is_empty());
    assert_eq!(
        harness.fake.notices().last().map(String::as_str),
        Some("画面がロックされたため、録音・入力を止めました。結果はクリップボードにコピーしました（入力はしていません）。確かめてからCtrl+Vで貼り付けてください")
    );
    harness.unlock();
    pastes_the_last_result(&harness).await;
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_text_that_was_not_typed_is_said_and_kept_and_never_sent_again() {
    let harness = Harness::start().await;
    let cases = [
        (
            DeliveryOutcome::CopiedOnly(CopiedReason::TargetChanged),
            Outcome::CopiedOnly,
            None,
            "入力先が変わったため、入力せずに結果をコピーしました",
        ),
        (
            DeliveryOutcome::CopiedOnly(CopiedReason::ClipboardChanged),
            Outcome::CopiedOnly,
            None,
            "クリップボードが別の内容に変わったため、入力していません",
        ),
        (
            DeliveryOutcome::ClipboardUnavailable,
            Outcome::Failed,
            Some(FailureCode::ClipboardUnavailable),
            "クリップボードを使用できません",
        ),
        (
            DeliveryOutcome::SendFailed(2),
            Outcome::Failed,
            Some(FailureCode::SendFailed),
            "貼り付けの送信が途中で失敗しました",
        ),
    ];
    for (index, (delivery, outcome, failure, message)) in cases.into_iter().enumerate() {
        harness.fake.delivery_ends(delivery);
        harness.say(HotkeyEvent::Record).await;
        assert_eq!(harness.ended(), index + 1);
        assert_eq!(harness.fake.report().outcome, outcome);
        let last = harness.fake.notices().pop().unwrap_or_default();
        assert!(last.starts_with(message), "{last}");
        let error = harness.fake.diagnostics.snapshot().last_error;
        if let Some(code) = failure {
            assert_eq!(error.map(|error| error.code), Some(code));
        }
        // Whether a key arrived is not known: nothing is tried again by itself.
        assert!(harness.fake.delivered().is_empty());
    }
    pastes_the_last_result(&harness).await;
    harness.finish().await;
}
