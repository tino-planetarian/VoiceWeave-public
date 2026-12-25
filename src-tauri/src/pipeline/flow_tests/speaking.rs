//! Recognition while the user speaks: the parts, the rest after the stop, and what is
//! kept when something fails.

use super::*;
use crate::audio::recording::Ends;
use crate::diagnostics::{Outcome, Recovery, StopDuring};
use serde_json::json;

const SECONDS: usize = 12;
const FIRST: &str = "前半の話をしています。";
/// The first part ends after five seconds.
const CUT: usize = 5 * 16_000;

/// Twelve seconds of speech, with the recognizer on the GPU (Whisper on the CPU does not
/// recognize while speaking).
async fn speaking(fake: FakeApp) -> Harness {
    fake.gpu.store(true, Ordering::Release);
    Harness::with(
        fake,
        vec![Take {
            seconds: SECONDS,
            ends: Ends::WhenStopped,
        }],
    )
    .await
}

fn first_part() -> serde_json::Value {
    json!({"cut": CUT, "text": FIRST})
}

fn failure() -> serde_json::Value {
    json!({"error": "WORKER_OPERATION_FAILED"})
}

#[tokio::test(flavor = "multi_thread")]
async fn the_parts_go_in_front_of_the_rest() {
    let harness = speaking(FakeApp::new()).await;
    harness.fake.recognizer("stream_step", [first_part()]);
    harness.fake.hears(&["後半の話です"]);
    harness.record().await;
    // The second request finds no finished pause: the first part is in.
    harness.wait_asked("stream_step", 2).await;
    harness.press_record().await;
    harness.wait_ended(1).await;
    assert_eq!(
        harness.story(),
        by_hand(&[
            "typed: 前半の話をしています。後半の話です。",
            "> 貼り付けを実行しました",
            "closed]",
        ])
    );
    let steps = harness.fake.asked("stream_step");
    assert_eq!(steps[0]["samples"], SECONDS * 16_000);
    assert_eq!(steps[0]["context"], "");
    assert_eq!(steps[1]["samples"], SECONDS * 16_000 - CUT);
    assert_eq!(steps[1]["context"], FIRST);
    let rest = harness.fake.asked("transcribe");
    assert_eq!(rest.len(), 1);
    assert_eq!(rest[0]["samples"], SECONDS * 16_000 - CUT);
    assert_eq!(rest[0]["context"], FIRST);
    // Topics are for a recording recognized in one go.
    assert_eq!(rest[0]["topics"], json!([]));
    let report = harness.fake.report();
    assert_eq!(report.stream_parts, Some(1));
    assert_eq!(report.stream_rescued, Some(0));
    assert_eq!(report.stream_failure, None);
    assert!(report.echo_checks.is_some());
    assert_eq!(report.device.as_deref(), Some("cuda"));
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rest_too_short_for_words_is_not_sent() {
    let harness = speaking(FakeApp::new()).await;
    harness.fake.recognizer(
        "stream_step",
        [json!({"cut": SECONDS * 16_000 - 4_000, "text": FIRST})],
    );
    harness.record().await;
    harness
        .wait_until("the first part", |harness| {
            harness.fake.asked("stream_step").len() == 1
        })
        .await;
    // Taken in before the stop comes.
    tokio::time::sleep(Duration::from_millis(300)).await;
    harness.press_record().await;
    harness.wait_ended(1).await;
    assert_eq!(harness.fake.delivered()[0].text, FIRST);
    assert!(harness.fake.asked("transcribe").is_empty());
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_doubtful_part_is_recognized_again_the_careful_way() {
    let harness = speaking(FakeApp::new()).await;
    harness.fake.recognizer(
        "stream_step",
        [json!({"cut": CUT, "text": "", "reject": "dense"})],
    );
    harness.fake.hears(&[FIRST, "後半の話です"]);
    harness.record().await;
    harness.wait_asked("stream_step", 2).await;
    harness.press_record().await;
    harness.wait_ended(1).await;
    assert_eq!(
        harness.fake.delivered()[0].text,
        "前半の話をしています。後半の話です。"
    );
    assert_eq!(harness.fake.asked("transcribe")[0]["samples"], CUT);
    let report = harness.fake.report();
    assert_eq!(report.stream_parts, Some(1));
    assert_eq!(report.stream_rescued, Some(1));
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_part_leaves_the_whole_recording_to_the_end() {
    let harness = speaking(FakeApp::new()).await;
    harness
        .fake
        .recognizer("stream_step", [first_part(), failure()]);
    harness.fake.hears(&["全体を認識した文章です"]);
    harness.record().await;
    harness.wait_asked("stream_step", 2).await;
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    // Given up for this recording: not asked again.
    assert_eq!(harness.fake.asked("stream_step").len(), 2);
    harness.press_record().await;
    harness.wait_ended(1).await;
    assert_eq!(harness.fake.delivered()[0].text, "全体を認識した文章です。");
    let whole = &harness.fake.asked("transcribe")[0];
    assert_eq!(whole["samples"], SECONDS * 16_000);
    assert_eq!(whole["context"], "");
    assert_ne!(whole["topics"], json!([]));
    let report = harness.fake.report();
    assert_eq!(report.stream_parts, None);
    assert_eq!(report.stream_failure.as_deref(), Some("worker_error"));
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_parts_are_copied_when_the_rest_fails_twice() {
    let harness = speaking(FakeApp::new()).await;
    harness.fake.recognizer("stream_step", [first_part()]);
    harness
        .fake
        .recognizer("transcribe", [failure(), failure()]);
    harness.record().await;
    harness.wait_asked("stream_step", 2).await;
    harness.press_record().await;
    harness.wait_ended(1).await;
    assert_eq!(
        harness.story(),
        by_hand(&[
            "> 認識に失敗しました。認識エンジンを準備し直して、もう一度認識します",
            "copied: 前半の話をしています。",
            ">> 認識に失敗しました。話している間に認識できた部分（最後の部分を除く）をクリップボードにコピーしました。Ctrl+Vで貼り付けられます",
            "closed]",
        ])
    );
    let report = harness.fake.report();
    assert_eq!(report.outcome, Outcome::Failed);
    assert_eq!(report.recovery, Some(Recovery::Salvaged));
    // Kept as the last result too: re-paste types it, also without the recognizer.
    harness.press(HotkeyEvent::Repaste);
    harness
        .wait_until("the re-paste", |harness| {
            harness.fake.delivered().len() == 2
        })
        .await;
    assert_eq!(
        harness.fake.delivered()[1],
        Delivered {
            text: FIRST.into(),
            typed: true
        }
    );
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_whole_recording_that_succeeds_the_second_time_leaves_out_the_parts() {
    let harness = speaking(FakeApp::new()).await;
    harness.fake.recognizer("stream_step", [first_part()]);
    harness.fake.recognizer(
        "transcribe",
        [failure(), json!({"text": "全体を認識した文章です"})],
    );
    harness.record().await;
    harness.wait_asked("stream_step", 2).await;
    harness.press_record().await;
    harness.wait_ended(1).await;
    assert_eq!(harness.fake.delivered()[0].text, "全体を認識した文章です。");
    let asked = harness.fake.asked("transcribe");
    assert_eq!(asked[1]["samples"], SECONDS * 16_000);
    assert_eq!(asked[1]["context"], "");
    assert_eq!(harness.fake.report().recovery, Some(Recovery::Retried));
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_while_a_part_is_recognized_acts_at_once_and_keeps_the_part() {
    let harness = speaking(FakeApp::new()).await;
    harness.fake.hold_answer(true);
    harness.fake.recognizer(
        "stream_step",
        [json!({"cut": CUT, "text": FIRST, "hold": true})],
    );
    harness.fake.hears(&["後半の話です"]);
    harness.record().await;
    harness.wait_asked("stream_step", 1).await;
    harness.press_record().await;
    // The microphone stops while the part is still being recognized.
    harness
        .wait_until("the stop", |harness| harness.phase() == Stage::Busy)
        .await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    harness.fake.hold_answer(false);
    harness.wait_ended(1).await;
    assert_eq!(
        harness.fake.delivered()[0].text,
        "前半の話をしています。後半の話です。"
    );
    let report = harness.fake.report();
    assert_eq!(report.stopped_during, Some(StopDuring::Part));
    assert!(report.stop_waits.is_some());
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn esc_while_a_part_is_recognized_gives_nothing() {
    let harness = speaking(FakeApp::new()).await;
    harness.fake.hold_answer(true);
    harness.fake.recognizer(
        "stream_step",
        [json!({"cut": CUT, "text": FIRST, "hold": true})],
    );
    harness.record().await;
    harness.wait_asked("stream_step", 1).await;
    harness.press_esc();
    harness
        .wait_until("the indicator to close", |harness| {
            harness.story().contains(&"closed]".to_owned())
        })
        .await;
    harness.fake.hold_answer(false);
    harness.wait_ended(1).await;
    assert_eq!(
        harness.story(),
        [
            "[recording",
            "> 録音中です。もう一度押すと停止します",
            "closed]",
            "> 録音を取り消しています",
            "> 録音を取り消しました",
        ]
    );
    assert_eq!(harness.fake.report().outcome, Outcome::Cancelled);
    // The recognizer was not stopped, and nothing of the part is left for the next one.
    harness.say(HotkeyEvent::Record).await;
    assert_eq!(harness.fake.delivered(), vec![typed()]);
    assert_eq!(harness.fake.asked("prepare").len(), 1);
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lock_while_a_part_is_recognized_copies_the_whole_text() {
    let harness = speaking(FakeApp::new()).await;
    harness.fake.hold_answer(true);
    harness.fake.recognizer(
        "stream_step",
        [json!({"cut": CUT, "text": FIRST, "hold": true})],
    );
    harness.fake.hears(&["後半の話です"]);
    harness.record().await;
    harness.wait_asked("stream_step", 1).await;
    assert!(harness.lock());
    harness
        .wait_until("the stop", |harness| harness.phase() == Stage::Busy)
        .await;
    harness.fake.hold_answer(false);
    harness.wait_ended(1).await;
    assert_eq!(
        harness.fake.delivered(),
        vec![Delivered {
            text: "前半の話をしています。後半の話です。".into(),
            typed: false
        }]
    );
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_live_text_shows_the_parts_and_a_guess_of_the_rest() {
    let fake = FakeApp::new();
    fake.change_settings(|settings| settings.live_preview = true);
    let harness = speaking(fake).await;
    harness.fake.recognizer("stream_step", [first_part()]);
    harness.fake.hears(&["推測の文章", "後半の話です"]);
    harness.record().await;
    // The part, then the guess after it.
    harness
        .wait_until("the live text", |harness| {
            harness.fake.events("preview_text").len() >= 2
        })
        .await;
    harness.press_record().await;
    harness.wait_ended(1).await;
    let text = &harness.fake.delivered()[0].text;
    assert!(text.starts_with(FIRST), "{text}");
    assert!(!text.contains("推測"), "{text}");
    let report = harness.fake.report();
    assert!(report.tentative_previews.is_some_and(|count| count >= 1));
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_recognized_while_speaking_when_it_is_off_or_cannot_keep_up() {
    // Turned off.
    let fake = FakeApp::new();
    fake.change_settings(|settings| settings.streaming = false);
    let harness = speaking(fake).await;
    harness.record().await;
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    harness.press_record().await;
    harness.wait_ended(1).await;
    assert!(harness.fake.asked("stream_step").is_empty());
    assert_eq!(harness.fake.delivered(), vec![typed()]);
    harness.finish().await;
    // English: the whole recording after the stop.
    let harness = speaking(FakeApp::new()).await;
    harness.record_with(HotkeyEvent::English).await;
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    harness.press(HotkeyEvent::English);
    harness.wait_ended(1).await;
    assert!(harness.fake.asked("stream_step").is_empty());
    harness.finish().await;
    // Whisper on the CPU.
    let harness = Harness::with(
        FakeApp::new(),
        vec![Take {
            seconds: SECONDS,
            ends: Ends::WhenStopped,
        }],
    )
    .await;
    harness.record().await;
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    harness.press_record().await;
    harness.wait_ended(1).await;
    assert!(harness.fake.asked("stream_step").is_empty());
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn esc_after_the_failure_leaves_the_last_result_as_it_was() {
    let fake = FakeApp::new();
    fake.gpu.store(true, Ordering::Release);
    let long = Take {
        seconds: SECONDS,
        ends: Ends::WhenStopped,
    };
    let harness = Harness::with(fake, vec![Take::default(), long]).await;
    harness.say(HotkeyEvent::Record).await;
    assert_eq!(harness.fake.delivered(), vec![typed()]);

    // The next one fails twice; Esc comes while its first part waits to be copied (review
    // 2026-12-25, C6-03).
    harness.fake.recognizer("stream_step", [first_part()]);
    harness
        .fake
        .recognizer("transcribe", [failure(), failure()]);
    harness.fake.hold_clipboard(true);
    harness.record().await;
    harness.wait_asked("stream_step", 2).await;
    harness.press_record().await;
    harness
        .wait_until("the copy", |harness| {
            !harness.fake.events("clipboard_busy").is_empty()
        })
        .await;
    harness.press_esc();
    harness.wait_ended(2).await;
    harness.fake.hold_clipboard(false);
    let report = harness.fake.report();
    assert_eq!(report.outcome, Outcome::Cancelled);
    assert_eq!(report.recovery, None);
    let told = harness.fake.notices();
    assert!(told.contains(&"認識を取り消しました。認識エンジンを準備し直しています".to_owned()));
    assert!(!told.iter().any(|notice| notice.contains("認識できた部分")));
    // Nothing of it is kept, and the recognizer is prepared again.
    harness.press(HotkeyEvent::Repaste);
    harness
        .wait_until("the re-paste", |harness| {
            harness.fake.delivered().len() == 2
        })
        .await;
    assert_eq!(harness.fake.delivered()[1], typed());
    harness.wait_for(Stage::Idle).await;
    harness.say(HotkeyEvent::Record).await;
    assert_eq!(harness.fake.delivered()[2], typed());
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_guess_that_comes_after_esc_is_not_shown() {
    let fake = FakeApp::new();
    fake.change_settings(|settings| settings.live_preview = true);
    let harness = speaking(fake).await;
    harness.fake.hold_answer(true);
    harness
        .fake
        .recognizer("transcribe", [json!({"text": "推測の文章", "hold": true})]);
    harness.record().await;
    harness.wait_asked("transcribe", 1).await;
    harness.press_esc();
    harness
        .wait_until("the indicator to close", |harness| {
            harness.story().contains(&"closed]".to_owned())
        })
        .await;
    harness.fake.hold_answer(false);
    harness.wait_ended(1).await;
    // Review 2026-12-25, A6-07.
    assert!(harness.fake.events("preview_text").is_empty());
    harness.finish().await;
}
