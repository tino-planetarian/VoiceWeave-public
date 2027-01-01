//! The words corrected in the text box after typing, offered for the dictionary.

use super::*;
use crate::desktop::field::Look;
use crate::text::candidates::Candidate;

fn shown(text: &str) -> Look {
    Look::Text(text.into())
}

async fn harness(on: bool) -> Harness {
    let fake = FakeApp::new();
    fake.change_settings(|settings| settings.watch_corrections = on);
    Harness::with(fake, Vec::new()).await
}

/// How many watches have ended.
fn watches(harness: &Harness) -> u64 {
    let stats = harness.fake.diagnostics.snapshot().corrections;
    stats.unchanged + stats.edited + stats.suggested + stats.unreadable + stats.slow
}

async fn say(harness: &Harness, heard: &str, looks: &[Look]) {
    let before = watches(harness);
    harness.fake.hears(&[heard]);
    harness.fake.field_shows(looks);
    harness.say(HotkeyEvent::Record).await;
    harness
        .wait_until("the watch", |harness| watches(harness) == before + 1)
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_corrected_word_is_offered_once_and_not_registered() {
    let harness = harness(true).await;
    let looks = [
        shown("クロードを使います。"),
        shown("クロードを使います。"),
        // Deleted, and typed again: seen twice, but not how it was left.
        shown("を使います。"),
        shown("を使います。"),
        shown("Clauを使います。"),
        shown("Claudeを使います。"),
        shown("Claudeを使います。"),
        // Sent: the box is empty.
        shown(""),
    ];
    let offered = vec![Candidate {
        term: "Claude".into(),
        alias: "クロード".into(),
        near: Vec::new(),
    }];
    for _ in 0..2 {
        say(&harness, "クロードを使います。", &looks).await;
        assert_eq!(harness.fake.candidates.list(), offered);
    }
    assert_eq!(harness.fake.events("dictionary_candidates").len(), 1);
    let stats = harness.fake.diagnostics.snapshot().corrections;
    assert_eq!((stats.suggested, stats.edited), (1, 1));
    let settings = harness.fake.settings.load().unwrap().into_settings();
    assert!(settings.dictionary.entries.is_empty());
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_box_that_cannot_be_read_only_counts() {
    let harness = harness(true).await;
    say(&harness, "クロードを使います。", &[]).await;
    say(
        &harness,
        "クロードを使います。",
        &[shown("クロードを使います。"), Look::Gone],
    )
    .await;
    let stats = harness.fake.diagnostics.snapshot().corrections;
    assert_eq!((stats.unreadable, stats.unchanged), (1, 1));
    assert!(harness.fake.candidates.list().is_empty());
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_read_unless_turned_on() {
    let harness = harness(false).await;
    harness.say(HotkeyEvent::Record).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(harness.fake.events("field_read").is_empty());
    harness.finish().await;
}
