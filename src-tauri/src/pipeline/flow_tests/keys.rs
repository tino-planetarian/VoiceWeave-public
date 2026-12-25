//! Keys, the lock screen and Esc: a recording is typed, one stopped by the lock screen is
//! only copied, a cancelled one gives nothing, a lock stop for an ended recording leaves
//! the next one alone, Esc is given back before any text is typed, and a lock right after
//! the key never records on the lock screen.

use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn a_recording_is_recognized_and_typed() {
    let harness = Harness::start().await;
    harness.record().await;
    harness.press_record().await;
    assert_eq!(harness.delivered(1).await, vec![typed()]);
    // Esc is taken when the recording starts and given back before the text is typed,
    // not at the next tick (review 2026-12-09, A2-04).
    assert_eq!(
        harness.fake.escape_and_delivery(),
        vec![Some(true), Some(false), None]
    );
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recording_stopped_by_the_lock_screen_is_only_copied() {
    let harness = Harness::start().await;
    harness.record().await;
    assert!(harness.lock());
    assert_eq!(harness.delivered(1).await, vec![copied()]);
    // The next recording types again.
    harness.unlock();
    harness.record().await;
    harness.press_record().await;
    assert_eq!(harness.delivered(2).await, vec![copied(), typed()]);
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancelled_recording_gives_nothing() {
    let harness = Harness::start().await;
    harness.record().await;
    harness.send(Command::Cancel).await;
    harness.wait_for(Stage::Idle).await;
    // Esc goes back as soon as the recording is cancelled.
    assert_eq!(
        harness.fake.escape_and_delivery(),
        vec![Some(true), Some(false)]
    );
    // Still nothing after the next recording's text arrives.
    harness.record().await;
    harness.press_record().await;
    assert_eq!(harness.delivered(1).await, vec![typed()]);
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancel_from_the_tray_while_idle_is_answered_but_a_late_esc_is_not() {
    let harness = Harness::start().await;
    harness.pipeline.cancel_from(&harness.app());
    harness
        .wait_until("the answer", |harness| !harness.story().is_empty())
        .await;
    assert_eq!(harness.story(), ["> 取り消す録音はありません"]);
    // Esc during a recording: its own message is the last word.
    harness.record().await;
    harness.press_esc();
    harness.wait_ended(1).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let told = harness.fake.notices();
    assert_eq!(
        told.last().map(String::as_str),
        Some("録音を取り消しました")
    );
    harness.send(Command::Cancel).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(harness.fake.notices().len(), told.len());
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lock_stop_for_an_ended_recording_leaves_the_next_alone() {
    let harness = Harness::start().await;
    harness.record().await;
    let ended = harness.pipeline.shared.session.current();
    harness.press_record().await;
    assert_eq!(harness.delivered(1).await, vec![typed()]);
    // Late, while idle: nothing starts.
    harness.send(Command::LockStop(ended)).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(harness.phase(), Stage::Idle);
    // Late, during the next recording: it keeps recording.
    harness.record().await;
    harness.send(Command::LockStop(ended)).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(harness.phase(), Stage::Recording);
    harness.press_record().await;
    assert_eq!(harness.delivered(2).await, vec![typed(), typed()]);
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_typed_when_the_screen_locks_right_after_the_key() {
    let harness = Harness::start().await;
    harness.press_record().await;
    // Before the pipeline has even started the microphone, the key has reserved the start:
    // the lock watcher stops it (review 2026-12-10, C3-01/A3-01).
    assert_ne!(harness.phase(), Stage::Idle);
    assert!(harness.lock());
    harness.wait_for(Stage::Idle).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(harness.phase(), Stage::Idle);
    assert!(harness
        .fake
        .delivered()
        .iter()
        .all(|delivered| !delivered.typed));
    // Locked: the key starts nothing.
    harness.press_record().await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(harness.phase(), Stage::Idle);
    harness.unlock();
    harness.record().await;
    harness.press_record().await;
    harness
        .wait_until("a typed recording", |harness| {
            harness.fake.delivered().last() == Some(&typed())
        })
        .await;
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wake_up_right_after_the_key_records_nothing() {
    let harness = Harness::start().await;
    harness.press_record().await;
    // Woken from sleep (the screen is not locked) while the key is on its way: its stop
    // may come before the key, and the key then starts nothing (review 2026-12-14, A4-03).
    assert!(harness.pipeline.keep_after_lock_for(&harness.app(), true));
    harness.wait_for(Stage::Idle).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(harness.phase(), Stage::Idle);
    assert!(harness
        .fake
        .delivered()
        .iter()
        .all(|delivered| !delivered.typed));
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_re_paste_asked_for_before_a_lock_is_not_typed_after_it() {
    let harness = Harness::start().await;
    harness.record().await;
    harness.press_record().await;
    assert_eq!(harness.delivered(1).await, vec![typed()]);
    // A re-paste taken before the lock (or a wake-up) and handled after it, as when it
    // waited for the recognizer (review 2026-12-14, C4-04).
    let cancel = harness.pipeline.shared.cancellation.token();
    assert!(!harness.pipeline.keep_after_lock_for(&harness.app(), true));
    harness
        .send(Command::Repaste {
            target: Some(Target::fake()),
            cancel,
        })
        .await;
    harness
        .wait_until("the refused re-paste", |harness| {
            harness
                .fake
                .notices()
                .contains(&"再貼り付けを取り消しました".to_owned())
        })
        .await;
    assert_eq!(harness.fake.delivered().len(), 1);
    // On the lock screen the key types nothing.
    harness.lock();
    harness.pipeline.dispatch_to(
        &harness.app(),
        HotkeyEvent::Repaste,
        || Some(Target::fake()),
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(harness.fake.delivered().len(), 1);
    harness.unlock();
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_press_while_starting_does_not_begin_another_session() {
    let harness = Harness::start().await;
    let before = harness.pipeline.shared.session.current();
    harness.press_record().await;
    harness.press_record().await;
    assert_eq!(harness.pipeline.shared.session.current(), before + 1);
    assert_eq!(harness.delivered(1).await, vec![typed()]);
    harness.finish().await;
}

const ESCAPE_WARNING: &str = "Escを他のアプリが使っていたため";

fn warned_about_escape(harness: &Harness) -> bool {
    harness
        .fake
        .notices()
        .iter()
        .any(|notice| notice.starts_with(ESCAPE_WARNING))
}

#[tokio::test(flavor = "multi_thread")]
async fn esc_held_by_another_program_all_along_is_told_once_the_recording_ends() {
    let harness = Harness::start().await;
    harness.fake.escape_refused.store(true, Ordering::Release);
    harness.record().await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    // Not while recording: Esc may still be taken later (review 2026-12-10, A3-02).
    assert!(!warned_about_escape(&harness));
    harness.press_record().await;
    assert_eq!(harness.delivered(1).await, vec![typed()]);
    assert!(warned_about_escape(&harness));
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn esc_windows_did_not_give_back_is_asked_back_again() {
    let harness = Harness::start().await;
    harness.fake.escape_kept.store(true, Ordering::Release);
    harness.record().await;
    harness.press_record().await;
    assert_eq!(harness.delivered(1).await, vec![typed()]);
    // Still ours after the text: given back again each second (review 2026-12-14,
    // C4-03/A4-01), not only at the next recording.
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    let after = harness.fake.escape_and_delivery();
    let delivered = after.iter().position(Option::is_none).expect("delivered");
    assert!(after[delivered + 1..].contains(&Some(false)));
    harness.fake.escape_kept.store(false, Ordering::Release);
    tokio::time::sleep(Duration::from_millis(1_300)).await;
    let settled = harness.fake.escape_and_delivery().len();
    tokio::time::sleep(Duration::from_millis(1_300)).await;
    assert_eq!(harness.fake.escape_and_delivery().len(), settled);
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn esc_taken_later_in_the_recording_needs_no_warning() {
    let harness = Harness::start().await;
    harness.fake.escape_refused.store(true, Ordering::Release);
    harness.record().await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    // The other program let Esc go; the retry got it.
    harness.fake.escape_refused.store(false, Ordering::Release);
    tokio::time::sleep(Duration::from_millis(100)).await;
    harness.press_record().await;
    assert_eq!(harness.delivered(1).await, vec![typed()]);
    assert!(!warned_about_escape(&harness));
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_last_result_is_pasted_while_the_recognizer_is_prepared_again() {
    let harness = Harness::start().await;
    harness.record().await;
    harness.press_record().await;
    assert_eq!(harness.delivered(1).await, vec![typed()]);
    // A slow preparation, as after Esc during recognition.
    harness.fake.hold_prepare(true);
    harness.send(Command::ReloadEngine).await;
    harness.wait_for(Stage::Loading).await;
    // Recording still waits for the recognizer.
    harness
        .pipeline
        .dispatch_to(&harness.app(), HotkeyEvent::Record, || Some(Target::fake()));
    assert!(harness
        .fake
        .notices()
        .contains(&"認識エンジンを準備中です".to_owned()));
    // The last result is pasted at once, and the preparation goes on.
    harness.pipeline.dispatch_to(
        &harness.app(),
        HotkeyEvent::Repaste,
        || Some(Target::fake()),
    );
    harness
        .wait_until("the re-paste", |harness| {
            harness.fake.delivered().len() == 2
        })
        .await;
    harness.wait_for(Stage::Loading).await;
    assert_eq!(harness.fake.delivered(), vec![typed(), typed()]);
    harness.fake.hold_prepare(false);
    harness.wait_for(Stage::Idle).await;
    // The refused recording key left nothing behind.
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(harness.phase(), Stage::Idle);
    assert_eq!(harness.fake.delivered().len(), 2);
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recording_that_won_the_settings_race_keeps_its_cancel() {
    let harness = Harness::start().await;
    harness.record().await;
    // The settings change was queued before the recording was seen, the cancel after it.
    let (reply, answer) = tokio::sync::oneshot::channel();
    harness
        .send(Command::SaveSettings {
            settings: Box::default(),
            revision: 0,
            reply,
        })
        .await;
    harness.press_esc();
    assert!(answer.await.expect("an answer").is_err());
    harness.wait_ended(1).await;
    assert_eq!(harness.fake.report().outcome, Outcome::Cancelled);
    assert!(harness.fake.delivered().is_empty());
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_esc_while_the_recording_is_being_cancelled_changes_nothing() {
    let harness = Harness::start().await;
    harness.record().await;
    harness.press_esc();
    harness.press_esc();
    harness.wait_ended(1).await;
    assert_eq!(harness.fake.report().outcome, Outcome::Cancelled);
    // It is not taken for a cancel of a recording that is only starting.
    assert!(!harness
        .fake
        .notices()
        .contains(&"録音開始後に取り消します".to_owned()));
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancel_right_after_the_key_gives_nothing() {
    let harness = Harness::start().await;
    // The microphone has not started yet (review 2026-12-25, A6-04).
    harness.press_record().await;
    assert_eq!(harness.phase(), Stage::Starting);
    harness.pipeline.cancel_from(&harness.app());
    harness.wait_for(Stage::Idle).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(harness.phase(), Stage::Idle);
    assert!(harness.fake.delivered().is_empty());
    assert!(harness.fake.asked("transcribe").is_empty());
    // The next recording is typed.
    harness.say(HotkeyEvent::Record).await;
    assert_eq!(harness.fake.delivered(), vec![typed()]);
    harness.finish().await;
}
