//! Recognition after the stop: the ways a recording can end, and what a failure leaves.

use super::*;
use crate::audio::capture::AudioError;
use crate::audio::recording::Ends;
use crate::diagnostics::{CaptureFault, Outcome, Recovery};
use serde_json::json;

fn ends(ends: Ends) -> Vec<Take> {
    vec![Take { seconds: 2, ends }]
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recording_is_told_from_start_to_end() {
    let harness = Harness::start().await;
    harness.say(HotkeyEvent::Record).await;
    assert_eq!(
        harness.story(),
        by_hand(&[
            "typed: 試験の文章です。",
            "> 貼り付けを実行しました",
            "closed]"
        ])
    );
    let report = harness.fake.report();
    assert_eq!(report.outcome, Outcome::SentUnverified);
    assert_eq!(report.device.as_deref(), Some("cpu"));
    assert_eq!(report.timings.audio_duration_ms, Some(2_000));
    assert_eq!(report.recovery, None);
    assert_eq!(report.stream_parts, None);
    assert_eq!(report.echo_checks, None);
    assert_eq!(report.polish, None);
    assert_eq!(report.punctuation, None);
    let asked = harness.fake.asked("transcribe");
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0]["samples"], 32_000);
    assert_eq!(asked[0]["context"], "");
    assert_eq!(asked[0]["language"], json!(null));
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_recognition_is_done_again_and_typed() {
    let harness = Harness::start().await;
    // The recognizer dies on the first request.
    harness
        .fake
        .recognizer("transcribe", [json!({"exit": true})]);
    harness.fake.hears(&["やり直して聞こえた言葉です"]);
    harness.say(HotkeyEvent::Record).await;
    assert_eq!(
        harness.story(),
        by_hand(&[
            "> 認識に失敗しました。認識エンジンを準備し直して、もう一度認識します",
            ">> 認識をやり直して成功しました",
            "typed: やり直して聞こえた言葉です。",
            "> 貼り付けを実行しました",
            "closed]",
        ])
    );
    let report = harness.fake.report();
    assert_eq!(report.outcome, Outcome::SentUnverified);
    assert_eq!(report.recovery, Some(Recovery::Retried));
    assert!(report.timings.retry_ms.is_some());
    // Prepared at the start and after the failure; the whole recording was sent twice.
    assert_eq!(harness.fake.asked("prepare").len(), 2);
    let asked = harness.fake.asked("transcribe");
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[0]["samples"], asked[1]["samples"]);
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recording_that_fails_twice_types_nothing() {
    let harness = Harness::start().await;
    let failure = json!({"error": "WORKER_OPERATION_FAILED"});
    harness
        .fake
        .recognizer("transcribe", [failure.clone(), failure]);
    harness.say(HotkeyEvent::Record).await;
    assert_eq!(
        harness.story(),
        by_hand(&[
            "> 認識に失敗しました。認識エンジンを準備し直して、もう一度認識します",
            ">> 認識に失敗しました。入力は行いません",
            "closed]",
        ])
    );
    assert_eq!(harness.phase(), Stage::Unavailable);
    let report = harness.fake.report();
    assert_eq!(report.outcome, Outcome::Failed);
    assert_eq!(report.recovery, Some(Recovery::Lost));
    assert_eq!(harness.fake.diagnostics.snapshot().recent_errors.len(), 1);
    // The recognizer is prepared again when asked, and the next recording works.
    harness.press_record().await;
    assert_eq!(
        harness.story().last().map(String::as_str),
        Some("> 認識エンジンを準備できませんでした")
    );
    harness.send(Command::RetryEngine).await;
    harness.wait_for(Stage::Idle).await;
    harness.say(HotkeyEvent::Record).await;
    assert_eq!(harness.fake.delivered(), vec![typed()]);
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn audio_the_recognizer_refuses_is_not_sent_again() {
    let harness = Harness::start().await;
    harness
        .fake
        .recognizer("transcribe", [json!({"error": "INVALID_AUDIO_VALUES"})]);
    harness.say(HotkeyEvent::Record).await;
    assert_eq!(
        harness.story(),
        by_hand(&[">> 認識に失敗しました。入力は行いません", "closed]"])
    );
    assert_eq!(harness.fake.asked("transcribe").len(), 1);
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn esc_during_recognition_gives_nothing_and_the_recognizer_starts_again() {
    let harness = Harness::start().await;
    harness.fake.hold_answer(true);
    harness.fake.recognizer(
        "transcribe",
        [json!({"text": "取り消した文章です", "hold": true})],
    );
    harness.record().await;
    harness.press_record().await;
    harness.wait_asked("transcribe", 1).await;
    // Another key during the recognition is only answered.
    harness.press_record().await;
    harness.press_esc();
    harness.wait_ended(1).await;
    harness.fake.hold_answer(false);
    harness.wait_asked("prepare", 2).await;
    harness.wait_for(Stage::Idle).await;
    assert_eq!(harness.fake.report().outcome, Outcome::Cancelled);
    harness
        .wait_until("the recognizer to be ready", |harness| {
            harness.story().last().map(String::as_str) == Some("> 認識エンジンを再準備しました")
        })
        .await;
    assert_eq!(
        harness.story(),
        by_hand(&[
            "> 処理中です",
            "closed]",
            "> 認識を取り消しました。認識エンジンを準備し直しています",
            "> 認識エンジンを再準備しました",
        ])
    );
    harness.say(HotkeyEvent::Record).await;
    assert_eq!(harness.fake.delivered(), vec![typed()]);
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recording_at_the_time_limit_is_typed_with_the_reason() {
    let harness = Harness::with(
        FakeApp::new(),
        ends(Ends::ByItself(CaptureStopReason::MaxDuration)),
    )
    .await;
    harness.record().await;
    harness.wait_ended(1).await;
    assert_eq!(
        harness.story(),
        [
            "[recording",
            "> 録音中です。もう一度押すと停止します",
            "> 300秒の上限で録音を停止しました。認識中です",
            "typed: 試験の文章です。",
            ">> 300秒の上限で録音が自動的に止まりました。そこまでの内容の貼り付けを実行しました。入力されたか確かめてください",
            "closed]",
        ]
    );
    assert_eq!(harness.fake.report().audio_gap, None);
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recording_with_a_gap_is_only_copied() {
    let harness = Harness::with(FakeApp::new(), ends(Ends::ByItself(CaptureStopReason::Gap))).await;
    harness.record().await;
    harness.wait_ended(1).await;
    assert_eq!(
        harness.story(),
        [
            "[recording",
            "> 録音中です。もう一度押すと停止します",
            "> 録音中に音声が途切れたため、録音を止めました。途切れるまでの部分を認識し、入力はせずクリップボードにコピーします",
            "copied: 試験の文章です。",
            ">> 録音中に音声が途切れたため、録音を止めました。途切れるまでの部分をクリップボードにコピーしました（入力はしていません）。確かめてからCtrl+Vで貼り付けてください",
            "closed]",
        ]
    );
    let report = harness.fake.report();
    assert_eq!(report.outcome, Outcome::CopiedOnly);
    assert_eq!(report.audio_gap, Some(true));
    let snapshot = harness.fake.diagnostics.snapshot();
    let position = snapshot
        .last_error
        .and_then(|error| error.fault_position)
        .expect("where the gap was");
    assert_eq!(
        (position.callback, position.audio_ms, position.xruns),
        (100, 1_000, 1)
    );
    // The next recording types again.
    harness.say(HotkeyEvent::Record).await;
    assert_eq!(harness.fake.delivered(), vec![copied(), typed()]);
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_microphone_that_fails_gives_nothing() {
    let harness = Harness::with(
        FakeApp::new(),
        vec![
            Take {
                seconds: 2,
                ends: Ends::ByItself(CaptureStopReason::Fault),
            },
            Take {
                seconds: 2,
                ends: Ends::NeverStarts(AudioError::NoInputDevice),
            },
        ],
    )
    .await;
    harness.record().await;
    harness.wait_ended(1).await;
    assert_eq!(
        harness.story(),
        [
            "[recording",
            "> 録音中です。もう一度押すと停止します",
            "closed]",
            "> 録音中に問題が発生しました。設定の「診断」タブを確認してください。入力は行いません",
        ]
    );
    let report = harness.fake.report();
    assert_eq!(report.outcome, Outcome::Failed);
    assert_eq!(report.capture_fault, Some(CaptureFault::Other));
    assert_eq!(report.audio_gap, None);
    harness.press_record().await;
    harness.wait_ended(2).await;
    assert_eq!(
        harness.story().last().map(String::as_str),
        Some("> マイクから録音を開始できませんでした。設定の「診断」タブを確認してください")
    );
    // The microphone is back: the next recording works.
    harness.say(HotkeyEvent::Record).await;
    assert_eq!(harness.fake.delivered(), vec![typed()]);
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_capture_thread_that_ended_ends_the_voice_input() {
    let harness = Harness::with(FakeApp::new(), ends(Ends::TheServiceEnds)).await;
    harness.record().await;
    harness.wait_for(Stage::Unavailable).await;
    harness
        .wait_until("the end of the pipeline", |harness| {
            harness.pipeline.sender.is_closed()
        })
        .await;
    assert_eq!(
        harness.story(),
        [
            "[recording",
            "> 録音中です。もう一度押すと停止します",
            "closed]",
            "> 録音サービスが停止しました。入力は行いません",
        ]
    );
    let snapshot = harness.fake.diagnostics.snapshot();
    assert_eq!(snapshot.summary.attempts, 1);
    assert_eq!(harness.fake.report().outcome, Outcome::Failed);
    assert_eq!(
        harness.pipeline.status().phase,
        Some(EngineState::Unavailable)
    );
    // Esc went back to the other programs.
    assert_eq!(
        harness.fake.escape_and_delivery().last(),
        Some(&Some(false))
    );
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recording_without_words_types_nothing() {
    let harness = Harness::start().await;
    harness.fake.hears(&[""]);
    harness.say(HotkeyEvent::Record).await;
    assert_eq!(
        harness.story(),
        by_hand(&[
            ">> 声を文字にできませんでした。入力はしていません",
            "closed]"
        ])
    );
    assert_eq!(harness.fake.report().outcome, Outcome::Empty);
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_english_recording_keeps_the_words_as_recognized() {
    let harness = Harness::start().await;
    harness.fake.hears(&["えーと this is a test"]);
    harness.say(HotkeyEvent::English).await;
    assert_eq!(
        harness.fake.delivered(),
        vec![Delivered {
            text: "えーと this is a test".into(),
            typed: true
        }]
    );
    assert_eq!(harness.fake.asked("transcribe")[0]["language"], "en");
    let report = harness.fake.report();
    assert_eq!(report.fillers_removed, None);
    assert_eq!(report.paragraph_breaks, None);
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recognizer_that_cannot_load_is_told_at_the_start() {
    let fake = FakeApp::new();
    fake.recognizer("prepare", [json!({"error": "WORKER_OPERATION_FAILED"})]);
    let fake = Arc::new(fake);
    let (pipeline, inbox) = PipelineSender::new();
    let task = tokio::spawn(serve(
        App::Fake(fake.clone()),
        CaptureService::scripted(),
        inbox,
        pipeline.shared.clone(),
    ));
    let harness = Harness {
        fake,
        pipeline,
        task,
        began: 0,
    };
    harness.wait_for(Stage::Unavailable).await;
    assert_eq!(
        harness.story(),
        ["> 選択した認識モデルを準備できませんでした"]
    );
    assert_eq!(
        harness.pipeline.status().phase,
        Some(EngineState::Unavailable)
    );
    harness.send(Command::RetryEngine).await;
    harness.wait_for(Stage::Idle).await;
    assert_eq!(harness.pipeline.status().phase, Some(EngineState::Ready));
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_microphone_is_let_go_before_the_recognizer_is_stopped() {
    // The app closes during a recording. Stopping the recognizer can take seconds: the
    // microphone does not stay on for it (review 2026-12-25, C6-01).
    let harness = Harness::start().await;
    harness.record().await;
    let fake = harness.fake.clone();
    harness.finish().await;
    let started = Instant::now();
    while fake.events("microphone_released").is_empty() && started.elapsed() < WAIT {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(fake.events("microphone_released"), [json!(true)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn english_without_its_model_is_refused_before_anything_is_recorded() {
    // Parakeet hears Japanese only, and the English model is not installed.
    let mut fake = FakeApp::new();
    fake.model.preset = "parakeet-ja".into();
    let harness = Harness::with(fake, Vec::new()).await;
    harness.press(HotkeyEvent::English);
    harness
        .wait_until("the answer", |harness| !harness.story().is_empty())
        .await;
    harness.wait_for(Stage::Idle).await;
    assert_eq!(
        harness.story(),
        ["> Parakeetで英語を使うには英語のモデルが必要です。設定の「基本」タブから導入してください"]
    );
    assert_eq!(harness.ended(), 0);
    // The key left nothing behind: a Japanese recording is typed.
    harness.say(HotkeyEvent::Record).await;
    assert_eq!(harness.fake.delivered(), vec![typed()]);
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_late_start_of_an_earlier_recording_is_not_told() {
    let harness = Harness::with(FakeApp::new(), ends(Ends::AfterALateStart)).await;
    harness.say(HotkeyEvent::Record).await;
    // "録音中です" once, with the indicator (review 2026-12-25, A6-07).
    assert_eq!(
        harness.story(),
        by_hand(&[
            "typed: 試験の文章です。",
            "> 貼り付けを実行しました",
            "closed]"
        ])
    );
    harness.finish().await;
}
