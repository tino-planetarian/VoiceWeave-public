//! The steps from the recognized words to the text that is typed, and saving settings.

use super::*;

async fn start(change: impl FnOnce(&mut Settings)) -> Harness {
    let fake = FakeApp::new();
    fake.change_settings(change);
    Harness::with(fake, Vec::new()).await
}

/// One recording heard as `words`: what is typed.
async fn typed_for(harness: &Harness, words: &str) -> String {
    harness.fake.hears(&[words]);
    harness.say(HotkeyEvent::Record).await;
    harness.fake.delivered().last().expect("typed").text.clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_words_go_through_every_rule_in_order() {
    let harness = start(|settings| {
        settings.dictionary.entries = vec![entry("山田 太郎", &["やまだたろう"])];
    })
    .await;
    assert_eq!(
        typed_for(
            &harness,
            "えーと、やまだたろうさんと3時、いや4時に会うので三十分前に出ますご視聴ありがとうございました"
        )
        .await,
        "山田 太郎さんと4時に会うので30分前に出ます。"
    );
    let report = harness.fake.report();
    assert_eq!(report.subtitle_tail_removed, Some(true));
    assert_eq!(report.repeats_collapsed, Some(false));
    assert_eq!(report.fillers_removed, Some(1));
    assert_eq!(report.restatements_fixed, Some(1));
    assert_eq!(report.numbers_tidied, Some(1));
    assert_eq!(report.paragraph_breaks, Some(0));
    // The term was shown to the recognizer.
    assert_eq!(
        harness.fake.asked("transcribe")[0]["hints"],
        serde_json::json!(["山田 太郎"])
    );
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn rules_that_are_off_leave_the_words() {
    let harness = start(|settings| {
        settings.remove_fillers = false;
        settings.fix_restatements = false;
        settings.tidy_numbers = false;
        settings.paragraphs = false;
    })
    .await;
    assert_eq!(
        typed_for(&harness, "えーと、3時、いや4時の三十分前です").await,
        "えーと、3時、いや4時の三十分前です。"
    );
    let report = harness.fake.report();
    assert_eq!(report.fillers_removed, None);
    assert_eq!(report.restatements_fixed, None);
    assert_eq!(report.numbers_tidied, None);
    assert_eq!(report.paragraph_breaks, None);
    harness.finish().await;
}

const LONG: &str = "今日は来週の新製品発表会の準備について話します。まず配布資料ですが、昨日の時点で八割ほどできています。残りは価格表のページだけです。次に会場の方ですが、展示用のパネルがまだ二枚足りません。これは外注先に今週中にお願いする予定です。それから当日の受付についてです。予約の人数が多いので、受付を二人に増やしたいと考えています。最後に、終わった後の片付けは全員でやりましょう。";

#[tokio::test(flavor = "multi_thread")]
async fn a_long_text_is_split_into_paragraphs() {
    let harness = start(|settings| settings.tidy_numbers = false).await;
    let text = typed_for(&harness, LONG).await;
    assert_eq!(text.matches("\n\n").count(), 4);
    assert_eq!(text.replace("\n\n", ""), LONG);
    assert_eq!(harness.fake.report().paragraph_breaks, Some(4));
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_of_the_dictionary_applies_to_the_next_recording() {
    let harness = start(|_| {}).await;
    assert_eq!(
        typed_for(&harness, "ほしのさんが来ます").await,
        "ほしのさんが来ます。"
    );
    // Saved as the settings window does.
    let mut settings = harness.fake.settings.load().unwrap().into_settings();
    settings.dictionary.entries = vec![entry("星野", &["ほしの"])];
    let revision = settings.revision;
    let saved = harness
        .pipeline
        .save_settings(settings.clone(), revision)
        .await
        .expect("saved while idle");
    assert_eq!(saved.revision, revision + 1);
    // Nothing about the recognizer changed: it was not prepared again.
    harness.wait_for(Stage::Idle).await;
    assert_eq!(harness.fake.asked("prepare").len(), 1);
    assert_eq!(
        typed_for(&harness, "ほしのさんが来ます").await,
        "星野さんが来ます。"
    );
    // An old copy of the settings is refused, and so is a change while recording.
    assert!(harness
        .pipeline
        .save_settings(settings.clone(), revision)
        .await
        .is_err());
    harness.wait_for(Stage::Idle).await;
    harness.record().await;
    assert!(harness
        .pipeline
        .save_settings(settings, saved.revision)
        .await
        .is_err());
    harness.press_record().await;
    harness.wait_ended(3).await;
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn switching_to_the_cloud_and_back_frees_and_loads_the_recognizer() {
    let harness = start(|_| {}).await;
    let mut settings = harness.fake.settings.load().unwrap().into_settings();
    settings.recognition.mode = "cloud".into();
    let revision = settings.revision;
    let mut saved = harness
        .pipeline
        .save_settings(settings, revision)
        .await
        .expect("saved");
    harness.wait_for(Stage::Idle).await;
    assert_eq!(harness.pipeline.status().active_preset, None);
    saved.recognition.mode = "local".into();
    let revision = saved.revision;
    harness
        .pipeline
        .save_settings(saved, revision)
        .await
        .expect("saved");
    harness.wait_for(Stage::Idle).await;
    assert_eq!(
        harness.pipeline.status().active_preset.as_deref(),
        Some("external")
    );
    assert_eq!(harness.fake.asked("prepare").len(), 2);
    harness.say(HotkeyEvent::Record).await;
    assert_eq!(harness.fake.delivered(), vec![typed()]);
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn words_on_the_screen_help_the_recognizer() {
    let harness = start(|settings| {
        settings.screen_context = true;
        settings.dictionary.glossary = "減価償却、勘定科目".into();
    })
    .await;
    *harness.fake.screen.lock().unwrap() = vec!["減価償却の計算表 モニタリング".into()];
    harness.record().await;
    // Read within a tick or two.
    tokio::time::sleep(Duration::from_millis(200)).await;
    harness.press_record().await;
    harness.wait_ended(1).await;
    let hints = harness.fake.asked("transcribe")[0]["hints"].clone();
    assert_eq!(hints, serde_json::json!(["減価償却"]));
    assert_eq!(
        harness.fake.report().screen_terms,
        Some(vec!["減価償却".to_owned()])
    );
    harness.finish().await;
}
