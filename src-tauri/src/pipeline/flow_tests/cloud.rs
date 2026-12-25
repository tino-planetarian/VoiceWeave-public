//! Recognition on Groq, with this PC standing in.

use super::*;
use crate::cloud::CloudError;
use crate::diagnostics::{DiagnosticModel, Outcome, Recovery};
use crate::pipeline::fake::CloudAnswer;
use serde_json::json;

const FROM_GROQ: &str = "クラウドで認識した文章です。";

async fn start(gpu: bool, answers: &[CloudAnswer]) -> Harness {
    let fake = FakeApp::new();
    fake.gpu.store(gpu, Ordering::Release);
    fake.change_settings(|settings| settings.recognition.mode = "cloud".into());
    fake.cloud.lock().unwrap().extend(answers);
    Harness::with(fake, Vec::new()).await
}

fn text(harness: &Harness, index: usize) -> String {
    harness.fake.delivered()[index].text.clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn groqs_text_is_typed() {
    let harness = start(false, &[CloudAnswer::Text(FROM_GROQ)]).await;
    assert_eq!(
        harness.fake.notices(),
        ["音声入力の準備ができました（クラウドで認識）"]
    );
    harness.say(HotkeyEvent::Record).await;
    assert_eq!(
        harness.story(),
        by_hand(&[
            "typed: クラウドで認識した文章です。",
            "> 貼り付けを実行しました",
            "closed]",
        ])
    );
    let asked = harness.fake.events("asked_groq");
    // The dictionary stays on this PC unless the user turned that on.
    assert_eq!(
        asked,
        [json!({"samples": 32_000, "hints": [], "english": false})]
    );
    // This PC's recognizer was not needed: never started.
    assert!(harness.fake.asked("prepare").is_empty());
    let report = harness.fake.report();
    assert_eq!(report.model, DiagnosticModel::Cloud);
    assert_eq!(report.device.as_deref(), Some("cloud"));
    assert_eq!(report.cloud_model.as_deref(), Some("fake-model"));
    assert_eq!(report.cloud_fallback, None);
    assert_eq!(report.local_used, None);
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn this_pc_recognizes_what_groq_could_not() {
    let harness = start(false, &[CloudAnswer::Fails(CloudError::Unreachable)]).await;
    harness.say(HotkeyEvent::Record).await;
    let told = format!(">> {}", CloudError::Unreachable.transcribe_notice());
    assert_eq!(
        harness.story(),
        by_hand(&[
            &told,
            "typed: 試験の文章です。",
            "> 貼り付けを実行しました",
            "closed]",
        ])
    );
    let report = harness.fake.report();
    assert_eq!(report.cloud_fallback, Some(CloudError::Unreachable));
    assert_eq!(report.cloud_model, None);
    assert_eq!(report.local_used, Some(true));
    assert_eq!(report.device.as_deref(), Some("cpu"));
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_ready_gpu_recognizes_too_and_groqs_text_wins() {
    let harness = start(true, &[CloudAnswer::Text(FROM_GROQ)]).await;
    assert_eq!(harness.fake.asked("prepare").len(), 1);
    harness.say(HotkeyEvent::Record).await;
    assert_eq!(text(&harness, 0), FROM_GROQ);
    let report = harness.fake.report();
    assert_eq!(report.cloud_model.as_deref(), Some("fake-model"));
    assert_eq!(report.device.as_deref(), Some("cloud"));
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn both_failing_types_nothing_and_the_next_recording_goes_to_groq() {
    let harness = start(
        false,
        &[
            CloudAnswer::Fails(CloudError::Limited),
            CloudAnswer::Text(FROM_GROQ),
        ],
    )
    .await;
    harness
        .fake
        .recognizer("transcribe", [json!({"error": "WORKER_OPERATION_FAILED"})]);
    harness.say(HotkeyEvent::Record).await;
    assert_eq!(
        harness.story(),
        by_hand(&[">> 認識に失敗しました。入力は行いません", "closed]"])
    );
    let report = harness.fake.report();
    assert_eq!(report.outcome, Outcome::Failed);
    assert_eq!(report.recovery, Some(Recovery::Lost));
    assert_eq!(report.cloud_fallback, Some(CloudError::Limited));
    assert_eq!(report.local_used, None);
    // Not tried a second time on this PC, and still ready.
    assert_eq!(harness.fake.asked("transcribe").len(), 1);
    assert_eq!(harness.phase(), Stage::Idle);
    harness.say(HotkeyEvent::Record).await;
    assert_eq!(text(&harness, 0), FROM_GROQ);
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn esc_while_waiting_for_groq_gives_nothing() {
    let harness = start(false, &[CloudAnswer::Silent, CloudAnswer::Text(FROM_GROQ)]).await;
    harness.record().await;
    harness.press_record().await;
    harness
        .wait_until("the request to Groq", |harness| {
            !harness.fake.events("asked_groq").is_empty()
        })
        .await;
    harness.press_esc();
    harness.wait_ended(1).await;
    assert_eq!(
        harness.story(),
        by_hand(&["closed]", "> 認識を取り消しました"])
    );
    assert_eq!(harness.fake.report().outcome, Outcome::Cancelled);
    harness.say(HotkeyEvent::Record).await;
    assert_eq!(text(&harness, 0), FROM_GROQ);
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_words_as_hints_and_english_reach_groq_when_asked_for() {
    let fake = FakeApp::new();
    fake.change_settings(|settings| {
        settings.recognition.mode = "cloud".into();
        settings.recognition.cloud_hints = true;
        settings.dictionary.entries = vec![entry("星野", &["ほしの"])];
    });
    fake.cloud
        .lock()
        .unwrap()
        .extend([CloudAnswer::Text("This is a test.")]);
    let harness = Harness::with(fake, Vec::new()).await;
    harness.say(HotkeyEvent::English).await;
    assert_eq!(text(&harness, 0), "This is a test.");
    let asked = &harness.fake.events("asked_groq")[0];
    assert_eq!(asked["english"], true);
    assert_eq!(asked["hints"], json!(["星野"]));
    harness.finish().await;
}
