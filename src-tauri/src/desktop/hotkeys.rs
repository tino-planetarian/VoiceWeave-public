use crate::desktop::shortcut::{Bindings, Shortcut};
use serde::{Deserialize, Serialize};
use std::sync::{mpsc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_NOREPEAT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetMessageW, PostThreadMessageW, MSG, WM_APP, WM_HOTKEY, WM_QUIT,
};

const RECORD_ID: i32 = 1;
const REPASTE_ID: i32 = 2;
const POLISH_ID: i32 = 3;
const ESCAPE_ID: i32 = 4;
const COMPOSE_ID: i32 = 5;
const ENGLISH_ID: i32 = 6;
/// Wakes the hotkey thread to apply a queued rebind request.
const WM_REBIND: u32 = WM_APP + 1;
/// Registers (wParam 1) or releases (wParam 0) Esc as the cancel key.
const WM_ESCAPE: u32 = WM_APP + 2;
const VK_ESCAPE: u32 = 0x1B;

/// Whether Windows gave Esc to this app, as last set by the hotkey thread (review
/// 2026-12-09, C2-04: the pipeline assumed it had).
static ESCAPE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(ESCAPE_RELEASED);
pub const ESCAPE_RELEASED: u8 = 0;
pub const ESCAPE_HELD: u8 = 1;
/// Asked for, refused: another program holds Esc.
pub const ESCAPE_REFUSED: u8 = 2;
/// Esc requests posted to the hotkey thread and not yet handled: a "released" state
/// with one waiting may be about to change (review 2026-12-10, C3-02).
static ESCAPE_PENDING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// Windows refused the last release of Esc (UnregisterHotKey failed).
static ESCAPE_UNREGISTER_FAILED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyEvent {
    Record,
    Repaste,
    /// Record like `Record`, then turn the transcript into an email-style draft.
    Polish,
    /// Record like `Record`, then write a text from the spoken request (compose mode).
    Compose,
    /// Record like `Record`, recognized as English.
    English,
    /// Esc while recording: discard the recording and enter nothing.
    Cancel,
}

/// While the settings screen waits for a key combination, pressing a registered
/// shortcut fills the field instead of recording or re-pasting. The window holds the
/// capture only while a field has focus; a capture left behind (for example the window
/// hid while a field was focused) lapses after `CAPTURE_LIMIT` so the keys never stay dead.
#[derive(Default)]
pub struct ShortcutCapture(Mutex<Option<Instant>>);

const CAPTURE_LIMIT: Duration = Duration::from_secs(60);

impl ShortcutCapture {
    pub fn set(&self, active: bool) {
        *self.0.lock().expect("shortcut capture lock") = active.then(Instant::now);
    }

    pub fn active(&self) -> bool {
        self.active_at(Instant::now())
    }

    fn active_at(&self, now: Instant) -> bool {
        self.0
            .lock()
            .expect("shortcut capture lock")
            .is_some_and(|started| now.saturating_duration_since(started) < CAPTURE_LIMIT)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct HotkeyStatus {
    pub record: bool,
    pub repaste: bool,
    /// False also when no polish shortcut is requested.
    pub polish: bool,
    /// False also when no compose shortcut is requested.
    pub compose: bool,
    /// False also when English recording is off.
    pub english: bool,
}

impl HotkeyStatus {
    /// Every requested shortcut is registered.
    pub fn covers(self, bindings: Bindings) -> bool {
        self.record
            && self.repaste
            && (bindings.polish.is_none() || self.polish)
            && (bindings.compose.is_none() || self.compose)
            && (bindings.english.is_none() || self.english)
    }
}

/// Whether saving `requested` must touch Windows registrations. The same pair as the
/// one bound is skipped only when both keys are actually held; otherwise saving the
/// same pair retries (for example after a start-up fallback or another app released it).
pub fn needs_rebind(requested: Bindings, bound: Bindings, held: HotkeyStatus) -> bool {
    requested != bound || !held.covers(requested)
}

type RebindRequest = (Bindings, mpsc::SyncSender<Result<(), HotkeyStatus>>);

pub struct HotkeyService {
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
    requests: Mutex<mpsc::Sender<RebindRequest>>,
    status: Mutex<HotkeyStatus>,
    /// The pair last requested successfully (or at start), whether or not Windows
    /// granted it; compared against new settings to decide whether to rebind.
    bound: Mutex<Bindings>,
}

fn register(id: i32, shortcut: Shortcut) -> bool {
    // Hotkeys belong to the thread that registers them, so this runs on the hotkey thread.
    unsafe {
        RegisterHotKey(
            std::ptr::null_mut(),
            id,
            shortcut.modifiers | MOD_NOREPEAT,
            shortcut.virtual_key,
        ) != 0
    }
}

/// Whether Windows released the shortcut.
fn unregister(id: i32) -> bool {
    unsafe { UnregisterHotKey(std::ptr::null_mut(), id) != 0 }
}

fn release(held: HotkeyStatus) {
    if held.record {
        unregister(RECORD_ID);
    }
    if held.repaste {
        unregister(REPASTE_ID);
    }
    if held.polish {
        unregister(POLISH_ID);
    }
    if held.compose {
        unregister(COMPOSE_ID);
    }
    if held.english {
        unregister(ENGLISH_ID);
    }
}

fn shortcut_keys(bindings: Bindings) -> [Option<u32>; 5] {
    [
        Some(bindings.record.virtual_key),
        Some(bindings.repaste.virtual_key),
        bindings.polish.map(|key| key.virtual_key),
        bindings.compose.map(|key| key.virtual_key),
        bindings.english.map(|key| key.virtual_key),
    ]
}

fn register_all(bindings: Bindings) -> HotkeyStatus {
    crate::desktop::input::set_shortcut_keys(shortcut_keys(bindings));
    HotkeyStatus {
        record: register(RECORD_ID, bindings.record),
        repaste: register(REPASTE_ID, bindings.repaste),
        polish: bindings
            .polish
            .is_some_and(|polish| register(POLISH_ID, polish)),
        compose: bindings
            .compose
            .is_some_and(|compose| register(COMPOSE_ID, compose)),
        english: bindings
            .english
            .is_some_and(|english| register(ENGLISH_ID, english)),
    }
}

/// Replace all shortcuts, or keep the old ones. Returns the registered state.
fn rebind(
    current: Bindings,
    held: HotkeyStatus,
    wanted: Bindings,
) -> Result<HotkeyStatus, HotkeyStatus> {
    release(held);
    let status = register_all(wanted);
    if status.covers(wanted) {
        return Ok(status);
    }
    // One of them is taken by another program: put the previous set back.
    release(status);
    crate::desktop::input::set_shortcut_keys(shortcut_keys(current));
    Err(HotkeyStatus {
        record: held.record && register(RECORD_ID, current.record),
        repaste: held.repaste && register(REPASTE_ID, current.repaste),
        polish: held.polish
            && current
                .polish
                .is_some_and(|polish| register(POLISH_ID, polish)),
        compose: held.compose
            && current
                .compose
                .is_some_and(|compose| register(COMPOSE_ID, compose)),
        english: held.english
            && current
                .english
                .is_some_and(|english| register(ENGLISH_ID, english)),
    })
}

/// How giving Esc back before input went (review 2026-12-10, C3-02). Input still goes
/// ahead either way; these are counted to see whether a failure happens at all.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum EscapeRelease {
    /// Windows confirmed it.
    Released,
    /// The request could not be handed to the shortcut thread.
    NotPosted,
    /// Not given back within the 200 ms wait.
    TimedOut,
    /// Windows refused to release it (UnregisterHotKey failed).
    UnregisterFailed,
}

impl HotkeyService {
    pub fn start<F>(bindings: Bindings, on_key: F) -> Result<Self, String>
    where
        F: Fn(HotkeyEvent) + Send + 'static,
    {
        let (sender, receiver) = mpsc::sync_channel(1);
        let (requests, incoming) = mpsc::channel::<RebindRequest>();
        let thread = thread::Builder::new()
            .name("voiceweave-hotkeys".into())
            .spawn(move || {
                let thread_id = unsafe { GetCurrentThreadId() };
                // RegisterHotKey creates this thread's message queue before the caller can send WM_QUIT.
                let mut held = register_all(bindings);
                let mut current = bindings;
                // Esc is taken from other programs only while a recording runs.
                let mut escape = false;
                if sender.send((thread_id, held)).is_err() {
                    release(held);
                    return;
                }
                let mut msg = MSG::default();
                loop {
                    let result = unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) };
                    if result <= 0 {
                        break;
                    }
                    if msg.message == WM_HOTKEY {
                        match msg.wParam as i32 {
                            RECORD_ID if held.record => on_key(HotkeyEvent::Record),
                            REPASTE_ID if held.repaste => on_key(HotkeyEvent::Repaste),
                            POLISH_ID if held.polish => on_key(HotkeyEvent::Polish),
                            COMPOSE_ID if held.compose => on_key(HotkeyEvent::Compose),
                            ENGLISH_ID if held.english => on_key(HotkeyEvent::English),
                            ESCAPE_ID if escape => on_key(HotkeyEvent::Cancel),
                            _ => {}
                        }
                    } else if msg.message == WM_ESCAPE {
                        let wanted = msg.wParam != 0;
                        if wanted && !escape {
                            escape = unsafe {
                                RegisterHotKey(
                                    std::ptr::null_mut(),
                                    ESCAPE_ID,
                                    MOD_NOREPEAT,
                                    VK_ESCAPE,
                                ) != 0
                            };
                        } else if !wanted && escape {
                            // Refused: Esc is still ours. It stays held (and is asked
                            // back again), and the refusal stays noted until counted
                            // (review 2026-12-14, C4-03/A4-01).
                            if unregister(ESCAPE_ID) {
                                escape = false;
                            } else {
                                ESCAPE_UNREGISTER_FAILED
                                    .store(true, std::sync::atomic::Ordering::Release);
                            }
                        }
                        ESCAPE.store(
                            match (wanted, escape) {
                                (_, true) => ESCAPE_HELD,
                                (true, false) => ESCAPE_REFUSED,
                                (false, false) => ESCAPE_RELEASED,
                            },
                            std::sync::atomic::Ordering::Release,
                        );
                        let _ = ESCAPE_PENDING.fetch_update(
                            std::sync::atomic::Ordering::AcqRel,
                            std::sync::atomic::Ordering::Acquire,
                            |pending| pending.checked_sub(1),
                        );
                    } else if msg.message == WM_REBIND {
                        while let Ok((wanted, reply)) = incoming.try_recv() {
                            let outcome = rebind(current, held, wanted);
                            match outcome {
                                Ok(status) => {
                                    held = status;
                                    current = wanted;
                                    let _ = reply.send(Ok(()));
                                }
                                Err(status) => {
                                    held = status;
                                    let _ = reply.send(Err(status));
                                }
                            }
                        }
                    }
                }
                release(held);
                if escape {
                    unregister(ESCAPE_ID);
                }
                ESCAPE.store(ESCAPE_RELEASED, std::sync::atomic::Ordering::Release);
            })
            .map_err(|_| "Could not start hotkey thread")?;
        let (thread_id, status) = receiver
            .recv()
            .map_err(|_| "Hotkey thread failed to initialize")?;
        Ok(Self {
            thread_id,
            thread: Some(thread),
            requests: Mutex::new(requests),
            status: Mutex::new(status),
            bound: Mutex::new(bindings),
        })
    }

    /// Take Esc as the cancel key (while recording) or give it back to other programs.
    /// Asynchronous: `escape` tells the outcome once the hotkey thread has handled it.
    /// Returns whether the request was posted.
    pub fn set_escape(&self, active: bool) -> bool {
        ESCAPE_PENDING.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        let posted =
            unsafe { PostThreadMessageW(self.thread_id, WM_ESCAPE, usize::from(active), 0) != 0 };
        if !posted {
            let _ = ESCAPE_PENDING.fetch_update(
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Acquire,
                |pending| pending.checked_sub(1),
            );
        }
        posted
    }

    /// Whether Esc is held, released or was refused (ESCAPE_*).
    pub fn escape(&self) -> u8 {
        ESCAPE.load(std::sync::atomic::Ordering::Acquire)
    }

    /// Give Esc back and wait (up to 200 ms) until it is: before text is entered, so the
    /// key is not taken from the window being typed into (C2-04).
    /// Returns how it went, for the diagnostics; None when Esc was already given back
    /// and no request was waiting. Input goes ahead either way: the failures are counted
    /// first, to see whether they happen at all (review 2026-12-10, C3-02).
    ///
    /// A refusal is counted even when it answered an earlier request (the one sent as
    /// text delivery began) or a retry then succeeded: it stays noted until read here
    /// (review 2026-12-14, C4-03/A4-01).
    pub fn release_escape_now(&self) -> Option<EscapeRelease> {
        use std::sync::atomic::Ordering;
        let refused_before = || ESCAPE_UNREGISTER_FAILED.swap(false, Ordering::AcqRel);
        if self.escape() == ESCAPE_RELEASED && ESCAPE_PENDING.load(Ordering::Acquire) == 0 {
            return refused_before().then_some(EscapeRelease::UnregisterFailed);
        }
        if !self.set_escape(false) {
            refused_before();
            return Some(EscapeRelease::NotPosted);
        }
        // Every request handled (this release is the last one).
        let handled = || ESCAPE_PENDING.load(Ordering::Acquire) == 0;
        let until = Instant::now() + Duration::from_millis(200);
        while !handled() && Instant::now() < until {
            thread::sleep(Duration::from_millis(2));
        }
        let refused = refused_before();
        Some(if !handled() {
            EscapeRelease::TimedOut
        } else if refused || self.escape() != ESCAPE_RELEASED {
            EscapeRelease::UnregisterFailed
        } else {
            EscapeRelease::Released
        })
    }

    pub fn bound(&self) -> Bindings {
        *self.bound.lock().expect("hotkey bound lock")
    }

    pub fn status(&self) -> HotkeyStatus {
        *self.status.lock().expect("hotkey status lock")
    }

    /// Switch all shortcuts. On failure the previous set stays registered (as far
    /// as Windows allows) and the resulting state is returned as the error.
    pub fn rebind(&self, bindings: Bindings) -> Result<(), HotkeyStatus> {
        let (reply, response) = mpsc::sync_channel(1);
        let sent = self
            .requests
            .lock()
            .expect("hotkey request lock")
            .send((bindings, reply))
            .is_ok()
            && unsafe { PostThreadMessageW(self.thread_id, WM_REBIND, 0, 0) } != 0;
        let outcome = if sent {
            response
                .recv_timeout(Duration::from_secs(2))
                .unwrap_or(Err(self.status()))
        } else {
            Err(self.status())
        };
        let status = match outcome {
            Ok(()) => HotkeyStatus {
                record: true,
                repaste: true,
                polish: bindings.polish.is_some(),
                compose: bindings.compose.is_some(),
                english: bindings.english.is_some(),
            },
            Err(status) => status,
        };
        *self.status.lock().expect("hotkey status lock") = status;
        if outcome.is_ok() {
            *self.bound.lock().expect("hotkey bound lock") = bindings;
        }
        outcome
    }
}

impl Drop for HotkeyService {
    fn drop(&mut self) {
        if unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0) } != 0 {
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::shortcut::parse;

    #[test]
    fn shortcut_capture_lapses_and_ends() {
        let capture = ShortcutCapture::default();
        assert!(!capture.active());
        capture.set(true);
        assert!(capture.active());
        assert!(!capture.active_at(Instant::now() + CAPTURE_LIMIT));
        capture.set(false);
        assert!(!capture.active());
    }

    #[test]
    fn rebinding_is_skipped_only_for_the_same_set_fully_held() {
        let set = |record: &str, polish: Option<&str>| Bindings {
            record: parse(record).unwrap(),
            repaste: parse("Ctrl+Alt+V").unwrap(),
            polish: polish.map(|key| parse(key).unwrap()),
            compose: None,
            english: None,
        };
        let status = |record, repaste, polish| HotkeyStatus {
            record,
            repaste,
            polish,
            compose: false,
            english: false,
        };
        let f8 = set("F8", None);
        assert!(!needs_rebind(f8, f8, status(true, true, false)));
        assert!(needs_rebind(
            set("Ctrl+Alt+R", None),
            f8,
            status(true, true, false)
        ));
        // Same set but Windows did not grant a key: saving again retries.
        assert!(needs_rebind(f8, f8, status(false, true, false)));
        // Turning the polish shortcut on or off is a change; a missing one is retried.
        let with_polish = set("F8", Some("F9"));
        assert!(needs_rebind(with_polish, f8, status(true, true, false)));
        assert!(needs_rebind(f8, with_polish, status(true, true, true)));
        assert!(needs_rebind(
            with_polish,
            with_polish,
            status(true, true, false)
        ));
        assert!(!needs_rebind(
            with_polish,
            with_polish,
            status(true, true, true)
        ));
    }
}
