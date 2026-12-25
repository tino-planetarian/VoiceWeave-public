//! Drafts (polishing and composing) and the local AI's punctuation: used, failed, and
//! cancelled.

use super::*;
use crate::cloud::CloudError;
use crate::diagnostics::{CloudDraft, Outcome};
use crate::ollama::OllamaError;
use crate::pipeline::fake::Reply;
use crate::polish::PolishResult;

const DRAFT: &str = "整えた文章です。";
const RECORDED: &str = "試験の文章です。";
const POLISH_MODEL: &str = "polish-model";
const MARKS_MODEL: &str = "marks-model";
/// The rules mark only the 、 after ので: the stretch before it (`STRETCH`) is long enough
/// for the local AI, which finds one more place (`MARKED`).
const UNMARKED: &str = "昨日は朝から雨が降っていて外に出られなかったので部屋で本を読んでいた";
const STRETCH: &str = "昨日は朝から雨が降っていて外に出られなかったので";
const MARKED: &str = "昨日は朝から雨が降っていて、外に出られなかったので";
const PUNCTUATED: &str =
    "昨日は朝から雨が降っていて、外に出られなかったので、部屋で本を読んでいた。";

fn polishing() -> FakeApp {
    let fake = FakeApp::new();
    fake.change_settings(|settings| {
        settings.polish.enabled = true;
        settings.polish.model = POLISH_MODEL.into();
        settings.polish.append_original = false;
    });
    fake
}

fn with_local_punctuation(fake: FakeApp) -> FakeApp {
    fake.change_settings(|settings| {
        settings.punctuation.mode = "local_ai".into();
        settings.punctuation.model = MARKS_MODEL.into();
    });
    fake
}

async fn start(fake: FakeApp) -> Harness {
    Harness::with(fake, Vec::new()).await
}

fn typed_text(text: &str) -> Vec<Delivered> {
    vec![Delivered {
        text: text.into(),
        typed: true,
    }]
}

/// What the local AI was given to work on in its `index`th request.
fn told(harness: &Harness, index: usize) -> String {
    harness.fake.ollama.chats()[index]["messages"][1]["content"]
        .as_str()
        .expect("the message")
        .to_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_draft_is_typed_in_place_of_the_transcript() {
    let harness = start(polishing()).await;
    harness.fake.ollama.says(DRAFT);
    harness.say(HotkeyEvent::Polish).await;
    assert_eq!(
        harness.story(),
        by_hand(&[
            "polishing",
            "typed: 整えた文章です。",
            "> 貼り付けを実行しました",
            "closed]",
        ])
    );
    assert!(told(&harness, 0).contains(RECORDED));
    // Loaded while the user spoke.
    assert_eq!(harness.fake.ollama.loaded(), [POLISH_MODEL]);
    let report = harness.fake.report();
    assert_eq!(report.polish, Some(PolishResult::Drafted));
    assert_eq!(report.local_model.as_deref(), Some(POLISH_MODEL));
    assert_eq!(report.paragraph_breaks, None);
    assert_eq!(report.cloud_drafts, None);
    // With the transcript below it, when asked for.
    harness
        .fake
        .change_settings(|settings| settings.polish.append_original = true);
    harness.fake.ollama.says(DRAFT);
    harness.say(HotkeyEvent::Polish).await;
    assert_eq!(
        harness.fake.delivered()[1].text,
        "整えた文章です。\n\n――― 元の文 ―――\n試験の文章です。"
    );
    // F8 with polishing on is an ordinary recording.
    harness.say(HotkeyEvent::Record).await;
    assert_eq!(harness.fake.delivered()[2], typed());
    assert_eq!(harness.fake.ollama.chats().len(), 2);
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_draft_types_the_transcript_and_says_so() {
    let harness = start(polishing()).await;
    harness.say(HotkeyEvent::Polish).await;
    let told = format!("> {}", OllamaError::Rejected.notice());
    assert_eq!(
        harness.story(),
        by_hand(&[
            "polishing",
            &told,
            "typed: 試験の文章です。",
            "> 貼り付けを実行しました",
            "closed]",
        ])
    );
    let report = harness.fake.report();
    assert_eq!(report.outcome, Outcome::SentUnverified);
    assert_eq!(report.polish, Some(PolishResult::Rejected));
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn esc_while_the_draft_is_written_keeps_the_transcript_for_a_re_paste() {
    let harness = start(polishing()).await;
    harness
        .fake
        .ollama
        .replies([Reply::Slow(Duration::from_millis(700), DRAFT.into())]);
    harness.record_with(HotkeyEvent::Polish).await;
    harness.press(HotkeyEvent::Polish);
    harness
        .wait_until("the draft request", |harness| {
            harness.fake.ollama.chats().len() == 1
        })
        .await;
    harness.press_esc();
    harness.wait_ended(1).await;
    assert_eq!(
        harness.story(),
        by_hand(&[
            "polishing",
            "closed]",
            "> 整形を取り消しました。元の文は直前の結果として残しています",
        ])
    );
    let report = harness.fake.report();
    assert_eq!(report.outcome, Outcome::Cancelled);
    assert_eq!(report.polish, Some(PolishResult::Cancelled));
    // The transcript, never the draft, is the last result.
    harness.press(HotkeyEvent::Repaste);
    assert_eq!(harness.delivered(1).await, typed_text(RECORDED));
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_outside_services_draft_and_the_backup_are_told_apart() {
    let fake = polishing();
    fake.change_settings(|settings| settings.polish.provider = "openai".into());
    let report = |fallback: bool, model_gone: bool| CloudDraft {
        service: if fallback { "anthropic" } else { "openai" }.into(),
        model: "fake-model".into(),
        ms: 1_000,
        ok: !model_gone,
        fallback,
        model_gone,
    };
    fake.drafts.lock().unwrap().extend([
        (Ok(DRAFT.to_owned()), vec![report(false, false)]),
        (Ok(DRAFT.to_owned()), vec![report(true, false)]),
        (
            Ok(DRAFT.to_owned()),
            vec![report(false, true), report(true, false)],
        ),
        (Err(DraftError::Cloud(CloudError::Unauthorized)), Vec::new()),
    ]);
    let harness = start(fake).await;
    harness.say(HotkeyEvent::Polish).await;
    assert_eq!(
        harness.story(),
        by_hand(&[
            "polishing",
            "typed: 整えた文章です。",
            "> 貼り付けを実行しました",
            "closed]",
        ])
    );
    let first = harness.fake.report();
    assert_eq!(first.cloud_drafts.map(|drafts| drafts.len()), Some(1));
    assert_eq!(first.local_model, None);
    harness.say(HotkeyEvent::Polish).await;
    assert!(harness
        .fake
        .notices()
        .contains(&"選んだAIの応答が遅いため、もう一方のAIで整形しました".to_owned()));
    harness.say(HotkeyEvent::Polish).await;
    assert!(harness.fake.notices().contains(
        &"選んだAIのモデルを使えないため、もう一方のAIで整形しました。VoiceWeaveを新しい版に更新してください".to_owned()
    ));
    harness.say(HotkeyEvent::Polish).await;
    assert!(harness
        .fake
        .notices()
        .contains(&CloudError::Unauthorized.notice().to_owned()));
    let texts: Vec<String> = harness
        .fake
        .delivered()
        .into_iter()
        .map(|delivered| delivered.text)
        .collect();
    assert_eq!(texts, [DRAFT, DRAFT, DRAFT, RECORDED]);
    // The outside service was given the transcript; the local AI nothing.
    assert_eq!(harness.fake.events("asked_draft")[0], RECORDED);
    assert!(harness.fake.ollama.chats().is_empty());
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_polish_key_records_as_usual_when_polishing_is_off() {
    let harness = start(FakeApp::new()).await;
    harness.say(HotkeyEvent::Polish).await;
    let story = harness.story();
    assert!(
        story.contains(&"> 整形モードは設定でオフのため、通常の音声入力で録音します".to_owned())
    );
    assert!(!story.contains(&"polishing".to_owned()));
    assert_eq!(harness.fake.delivered(), vec![typed()]);
    assert_eq!(harness.fake.report().polish, None);
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_corrected_term_is_offered_for_the_dictionary() {
    let fake = polishing();
    fake.change_settings(|settings| settings.dictionary.glossary = "減価償却、計算".into());
    let harness = start(fake).await;
    harness.fake.hears(&["月末には減価焼却の計算をまとめるよ"]);
    harness
        .fake
        .ollama
        .says("月末には、減価償却の計算をまとめます。");
    harness.say(HotkeyEvent::Polish).await;
    let found: Vec<(String, String)> = harness
        .fake
        .candidates
        .list()
        .into_iter()
        .map(|candidate| (candidate.term, candidate.alias))
        .collect();
    assert_eq!(found, [("減価償却".to_owned(), "減価焼却".to_owned())]);
    assert_eq!(harness.fake.events("dictionary_candidates").len(), 1);
    harness.finish().await;
}

/// All of compose mode in one test: each recording goes on from the text composed before.
#[tokio::test(flavor = "multi_thread")]
async fn composing_uses_the_copied_text_and_revises_its_last_one() {
    let harness = start(polishing()).await;
    *harness.fake.copied.lock().unwrap() = Some("会議は何時からですか。".into());
    harness.fake.hears(&["三時からと返事して"]);
    harness.fake.ollama.says("会議は3時からです。");
    harness.say(HotkeyEvent::Compose).await;
    assert_eq!(harness.fake.delivered(), typed_text("会議は3時からです。"));
    assert!(harness
        .story()
        .contains(&"> 作文モード：コピーした文章を参考にして作ります".to_owned()));
    assert!(told(&harness, 0).contains("会議は何時からですか。"));
    let report = harness.fake.report();
    assert_eq!(report.compose_reference_chars, Some(11));
    assert_eq!(report.compose_revision, Some(false));

    // Nothing copied since: the text just composed is revised, with its reference.
    *harness.fake.copied.lock().unwrap() = None;
    harness.fake.hears(&["もっと丁寧に"]);
    harness.fake.ollama.says("会議は3時から始まります。");
    harness.say(HotkeyEvent::Compose).await;
    assert!(harness
        .story()
        .contains(&"> 作文モード：直前の文章を直すか、新しく作ります".to_owned()));
    assert!(told(&harness, 1).contains("会議は3時からです。"));
    assert!(told(&harness, 1).contains("会議は何時からですか。"));
    assert_eq!(harness.fake.report().compose_revision, Some(true));

    // A cancelled one is not kept: the next revision still starts from the second text.
    harness.fake.hears(&["短くして"]);
    harness
        .fake
        .ollama
        .replies([Reply::Slow(Duration::from_millis(700), "3時です。".into())]);
    harness.record_with(HotkeyEvent::Compose).await;
    harness.press(HotkeyEvent::Compose);
    harness
        .wait_until("the third request", |harness| {
            harness.fake.ollama.chats().len() == 3
        })
        .await;
    harness.press_esc();
    harness.wait_ended(3).await;
    harness.fake.hears(&["短くして"]);
    harness.fake.ollama.says("3時からです。");
    harness.say(HotkeyEvent::Compose).await;
    assert!(told(&harness, 3).contains("会議は3時から始まります。"));
    // Composed texts teach the dictionary nothing.
    assert!(harness.fake.candidates.list().is_empty());

    // Turned off: an ordinary recording.
    harness
        .fake
        .change_settings(|settings| settings.polish.compose_enabled = false);
    harness.say(HotkeyEvent::Compose).await;
    assert_eq!(harness.fake.delivered().last(), Some(&typed()));
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_local_ai_places_the_marks() {
    let harness = start(with_local_punctuation(FakeApp::new())).await;
    harness.fake.hears(&[UNMARKED]);
    harness.fake.ollama.says(MARKED);
    harness.say(HotkeyEvent::Record).await;
    assert_eq!(harness.fake.delivered(), typed_text(PUNCTUATED));
    assert_eq!(told(&harness, 0), STRETCH);
    let report = harness.fake.report();
    assert_eq!(report.punctuation, Some(PolishResult::Drafted));
    assert_eq!(report.local_model.as_deref(), Some(MARKS_MODEL));
    let calls = report.punctuation_calls.expect("counted");
    assert_eq!((calls.asked, calls.used), (1, 1));
    assert!(report.timings.punctuation_ms.is_some());
    // A text that needs no marks asks nothing.
    harness.say(HotkeyEvent::Record).await;
    assert_eq!(harness.fake.delivered()[1], typed());
    assert_eq!(harness.fake.ollama.chats().len(), 1);
    assert_eq!(harness.fake.report().punctuation, None);
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn esc_during_the_punctuation_gives_nothing_and_keeps_the_recognizer() {
    let harness = start(with_local_punctuation(FakeApp::new())).await;
    harness.fake.hears(&[UNMARKED]);
    harness
        .fake
        .ollama
        .replies([Reply::Slow(Duration::from_millis(700), MARKED.into())]);
    harness.record().await;
    harness.press_record().await;
    harness
        .wait_until("the request for marks", |harness| {
            harness.fake.ollama.chats().len() == 1
        })
        .await;
    harness.press_esc();
    harness.wait_ended(1).await;
    assert_eq!(
        harness.story(),
        by_hand(&["closed]", "> 認識を取り消しました"])
    );
    assert_eq!(harness.fake.report().outcome, Outcome::Cancelled);
    // The text did not become the last result.
    harness.press(HotkeyEvent::Repaste);
    harness
        .wait_until("the refused re-paste", |harness| {
            harness
                .fake
                .notices()
                .contains(&"直前の結果はありません".to_owned())
        })
        .await;
    harness.say(HotkeyEvent::Record).await;
    assert_eq!(harness.fake.delivered(), vec![typed()]);
    assert_eq!(harness.fake.asked("prepare").len(), 1);
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_draft_is_punctuated_by_the_local_ai_when_it_is_loaded() {
    let harness = start(with_local_punctuation(polishing())).await;
    harness
        .wait_until("the punctuation model", |harness| {
            harness.fake.ollama.loaded() == [MARKS_MODEL]
        })
        .await;
    harness.fake.hears(&[UNMARKED]);
    harness
        .fake
        .ollama
        .replies([Reply::Refused, Reply::Text(MARKED.into())]);
    harness.say(HotkeyEvent::Polish).await;
    assert_eq!(harness.fake.delivered(), typed_text(PUNCTUATED));
    let report = harness.fake.report();
    assert_eq!(report.polish, Some(PolishResult::Rejected));
    assert_eq!(report.punctuation, Some(PolishResult::Drafted));
    assert_eq!(report.local_model.as_deref(), Some(MARKS_MODEL));
    harness.finish().await;
}

/// The local AI punctuates, unless the PC is short of memory.
fn with_the_memory_check(fake: FakeApp) -> FakeApp {
    let fake = with_local_punctuation(fake);
    fake.change_settings(|settings| settings.punctuation.auto_rules_when_low_memory = true);
    fake
}

#[tokio::test(flavor = "multi_thread")]
async fn after_a_local_draft_the_punctuation_model_is_loaded_again_only_with_memory_for_it() {
    for short in [false, true] {
        let harness = start(with_the_memory_check(polishing())).await;
        harness
            .wait_until("the punctuation model", |harness| {
                harness.fake.ollama.loaded() == [MARKS_MODEL]
            })
            .await;
        harness.fake.ollama.forget_models();
        if short {
            harness.fake.short_of_memory();
        }
        harness.fake.ollama.says(DRAFT);
        harness.say(HotkeyEvent::Polish).await;
        assert_eq!(harness.fake.delivered(), typed_text(DRAFT));
        // It would be loaded in the background: time for it to show.
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(
            harness.fake.ollama.loaded().contains(&MARKS_MODEL.into()),
            !short
        );
        harness.finish().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_draft_is_punctuated_by_the_rules_when_the_pc_is_short_of_memory() {
    let harness = start(with_the_memory_check(polishing())).await;
    harness
        .wait_until("the punctuation model", |harness| {
            harness.fake.ollama.loaded() == [MARKS_MODEL]
        })
        .await;
    harness.fake.hears(&[UNMARKED]);
    harness.fake.short_of_memory();
    harness
        .fake
        .ollama
        .replies([Reply::Refused, Reply::Text(MARKED.into())]);
    harness.say(HotkeyEvent::Polish).await;
    assert_eq!(
        harness.fake.delivered(),
        typed_text("昨日は朝から雨が降っていて外に出られなかったので、部屋で本を読んでいた。")
    );
    // Only the draft was asked for.
    assert_eq!(harness.fake.ollama.chats().len(), 1);
    assert_eq!(harness.fake.report().punctuation, None);
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn after_a_failed_draft_the_memory_is_checked_once() {
    let harness = start(with_the_memory_check(polishing())).await;
    harness
        .wait_until("the punctuation model", |harness| {
            harness.fake.ollama.loaded() == [MARKS_MODEL]
        })
        .await;
    harness.fake.hears(&[UNMARKED]);
    harness
        .fake
        .ollama
        .replies([Reply::Refused, Reply::Text(MARKED.into())]);
    harness.say(HotkeyEvent::Polish).await;
    assert_eq!(harness.fake.delivered(), typed_text(PUNCTUATED));
    // Between the draft and the punctuation: what the model needs, and whether it is loaded
    // (review 2026-12-25, A6-07).
    let requests = harness.fake.ollama.requests();
    let asked = requests
        .split(|path| path == "/api/chat")
        .nth(1)
        .expect("a draft was asked for")
        .iter()
        .filter(|path| *path == "/api/ps")
        .count();
    assert_eq!(asked, 2);
    harness.finish().await;
}
