use crate::audio::capture::{
    AudioCapture, AudioError, AudioTap, BackendKind, CaptureStopTimings, CapturedAudio, Microphone,
    MAX_CAPTURE_SECONDS,
};
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use uuid::Uuid;

const POLL_INTERVAL: Duration = Duration::from_millis(20);
const COMMAND_CAPACITY: usize = 4;
const EVENT_CAPACITY: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureStopReason {
    User,
    MaxDuration,
    Fault,
    /// Stopped at a gap in the middle of the recording (an Xrun). The audio up to it is
    /// kept; the result is copied only, never typed.
    Gap,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureDispatchError {
    Busy,
    Disconnected,
}

#[derive(Clone, Debug)]
pub struct CaptureDiagnostics {
    pub callbacks: usize,
    pub frames: usize,
    pub startup_xruns: usize,
    pub stream_error: Option<String>,
    pub stream_error_kind: Option<BackendKind>,
    pub fault_position: Option<(usize, u64, usize)>,
    /// What the first fatal error was (see `capture`), and fatal errors after it.
    pub first_fault: Option<crate::audio::capture::FirstFault>,
    pub later_faults: usize,
    /// The longest time between two audio callbacks, and the longest up to the first
    /// fatal error (ms; see `capture::CallbackWaits`).
    pub longest_wait_ms: u64,
    pub fault_wait_ms: Option<u64>,
    /// None: Windows did not say.
    pub microphone: Option<Microphone>,
    pub timings: CaptureStopTimings,
}

// One event per recording passes through a channel: its size does not matter.
#[allow(clippy::large_enum_variant)]
pub enum CaptureEvent {
    Started(Uuid),
    /// The saved microphone was not present; this recording uses the system default.
    PreferredDeviceMissing(Uuid),
    StartFailed(Uuid, AudioError),
    Stopped {
        session_id: Uuid,
        reason: CaptureStopReason,
        diagnostics: CaptureDiagnostics,
        result: Result<CapturedAudio, AudioError>,
    },
    Cancelled(Uuid),
    Rejected(Uuid),
}

enum Command {
    /// Session id and the preferred device id (None = system default).
    Start(Uuid, Option<String>),
    Stop(Uuid),
    Cancel(Uuid),
}

pub struct CaptureService {
    commands: SyncSender<Command>,
    events: Receiver<CaptureEvent>,
    level_bits: Arc<AtomicU32>,
    callbacks: Arc<AtomicUsize>,
    frames: Arc<AtomicUsize>,
    /// Milliseconds left before the recording in progress stops by itself, on the clock
    /// that stops it (u64::MAX: nothing is being recorded).
    left_ms: Arc<AtomicU64>,
    /// The recording in progress, for reading its audio while it continues.
    tap: Arc<Mutex<Option<AudioTap>>>,
}

impl CaptureService {
    pub fn spawn() -> std::io::Result<Self> {
        Self::spawn_with_duration(Duration::from_secs(MAX_CAPTURE_SECONDS))
    }

    pub fn spawn_with_duration(max_duration: Duration) -> std::io::Result<Self> {
        crate::audio::capture::prepare_capture_priority();
        if !(Duration::from_millis(300)..=Duration::from_secs(MAX_CAPTURE_SECONDS))
            .contains(&max_duration)
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "capture duration must be between 300 ms and 300 seconds",
            ));
        }
        let (commands, incoming) = mpsc::sync_channel(COMMAND_CAPACITY);
        let (outgoing, events) = mpsc::sync_channel(EVENT_CAPACITY);
        let level_bits = Arc::new(AtomicU32::new(0));
        let worker_level = level_bits.clone();
        let callbacks = Arc::new(AtomicUsize::new(0));
        let frames = Arc::new(AtomicUsize::new(0));
        let worker_callbacks = callbacks.clone();
        let worker_frames = frames.clone();
        let left_ms = Arc::new(AtomicU64::new(u64::MAX));
        let worker_left = left_ms.clone();
        let tap: Arc<Mutex<Option<AudioTap>>> = Arc::new(Mutex::new(None));
        let worker_tap = tap.clone();
        thread::Builder::new()
            .name("voiceweave-audio".into())
            .spawn(move || {
                run_capture_thread(
                    incoming,
                    outgoing,
                    worker_level,
                    (worker_callbacks, worker_frames),
                    worker_left,
                    worker_tap,
                    max_duration,
                )
            })?;
        Ok(Self {
            commands,
            events,
            level_bits,
            callbacks,
            frames,
            left_ms,
            tap,
        })
    }

    /// A microphone for the pipeline's tests: each recording holds two seconds of a
    /// steady tone, and stops and cancels answer at once.
    #[cfg(test)]
    pub fn scripted() -> Self {
        Self::scripted_takes(Vec::new(), || ())
    }

    /// The same, with the first recordings going as `takes` says. `released` runs when the
    /// service has been let go: the real capture thread turns the microphone off there.
    #[cfg(test)]
    pub fn scripted_takes(takes: Vec<Take>, released: impl FnOnce() + Send + 'static) -> Self {
        let (commands, incoming) = mpsc::sync_channel::<Command>(COMMAND_CAPACITY);
        let (outgoing, events) = mpsc::sync_channel(EVENT_CAPACITY);
        let tap: Arc<Mutex<Option<AudioTap>>> = Arc::new(Mutex::new(None));
        let slot = tap.clone();
        thread::spawn(move || {
            let mut takes = takes.into_iter();
            let mut take = Take::default();
            let mut active = None;
            while let Ok(command) = incoming.recv() {
                let mut answers = Vec::new();
                match command {
                    Command::Start(id, _) => {
                        take = takes.next().unwrap_or_default();
                        if let Ends::NeverStarts(error) = take.ends {
                            answers.push(CaptureEvent::StartFailed(id, error));
                        } else {
                            active = Some(id);
                            *slot.lock().expect("scripted tap") =
                                Some(AudioTap::scripted(16_000, take.samples()));
                            if matches!(take.ends, Ends::AfterALateStart) {
                                answers.push(CaptureEvent::Started(Uuid::new_v4()));
                            }
                            answers.push(CaptureEvent::Started(id));
                        }
                        if let Ends::ByItself(reason) = take.ends {
                            answers.push(take.stopped(id, reason));
                            active = None;
                        }
                    }
                    Command::Stop(id) if active == Some(id) => {
                        answers.push(take.stopped(id, CaptureStopReason::User));
                        active = None;
                    }
                    Command::Cancel(id) if active == Some(id) => {
                        answers.push(CaptureEvent::Cancelled(id));
                        active = None;
                    }
                    Command::Stop(id) | Command::Cancel(id) => {
                        answers.push(CaptureEvent::Rejected(id));
                    }
                }
                let ends = matches!(take.ends, Ends::TheServiceEnds);
                for (index, answer) in answers.into_iter().enumerate() {
                    if index > 0 {
                        // The recording runs for a moment before it stops by itself.
                        thread::sleep(Duration::from_millis(200));
                    }
                    if matches!(answer, CaptureEvent::Stopped { .. }) {
                        *slot.lock().expect("scripted tap") = None;
                    }
                    if outgoing.send(answer).is_err() {
                        return;
                    }
                }
                if ends {
                    thread::sleep(Duration::from_millis(200));
                    return;
                }
            }
            released();
        });
        Self {
            commands,
            events,
            level_bits: Arc::new(AtomicU32::new(0)),
            callbacks: Arc::new(AtomicUsize::new(0)),
            frames: Arc::new(AtomicUsize::new(0)),
            left_ms: Arc::new(AtomicU64::new(u64::MAX)),
            tap,
        }
    }

    /// Whole seconds left (rounded up) before the recording in progress stops by itself,
    /// measured where the stop is decided; None when nothing is being recorded.
    pub fn seconds_left(&self) -> Option<u64> {
        match self.left_ms.load(Ordering::Acquire) {
            u64::MAX => None,
            left => Some(left.div_ceil(1000)),
        }
    }

    /// Read access to the recording in progress, if any.
    pub fn tap(&self) -> Option<AudioTap> {
        self.tap.lock().ok().and_then(|slot| slot.clone())
    }

    pub fn start(&self, session_id: Uuid) -> Result<(), CaptureDispatchError> {
        self.send(Command::Start(session_id, None))
    }

    /// Start on the preferred microphone, falling back to the system default.
    pub fn start_with(
        &self,
        session_id: Uuid,
        preferred: Option<String>,
    ) -> Result<(), CaptureDispatchError> {
        self.send(Command::Start(session_id, preferred))
    }

    pub fn stop(&self, session_id: Uuid) -> Result<(), CaptureDispatchError> {
        self.send(Command::Stop(session_id))
    }

    pub fn cancel(&self, session_id: Uuid) -> Result<(), CaptureDispatchError> {
        self.send(Command::Cancel(session_id))
    }

    pub fn recv_timeout(&self, duration: Duration) -> Result<CaptureEvent, RecvTimeoutError> {
        self.events.recv_timeout(duration)
    }

    pub fn try_recv(&self) -> Result<CaptureEvent, TryRecvError> {
        self.events.try_recv()
    }

    pub fn level(&self) -> f32 {
        f32::from_bits(self.level_bits.load(Ordering::Acquire))
    }

    pub fn capture_counts(&self) -> (usize, usize) {
        (
            self.callbacks.load(Ordering::Acquire),
            self.frames.load(Ordering::Acquire),
        )
    }

    fn send(&self, command: Command) -> Result<(), CaptureDispatchError> {
        self.commands
            .try_send(command)
            .map_err(|error| match error {
                TrySendError::Full(_) => CaptureDispatchError::Busy,
                TrySendError::Disconnected(_) => CaptureDispatchError::Disconnected,
            })
    }
}

/// One recording of the scripted microphone.
#[cfg(test)]
#[derive(Clone, Copy)]
pub struct Take {
    pub seconds: usize,
    pub ends: Ends,
}

#[cfg(test)]
#[derive(Clone, Copy)]
pub enum Ends {
    /// When it is told to, with its audio.
    WhenStopped,
    /// A moment after it began: the limit, a gap (audio kept), or a fault (none kept).
    ByItself(CaptureStopReason),
    NeverStarts(AudioError),
    /// When it is told to; the start of an earlier recording is reported first, late.
    AfterALateStart,
    /// The capture thread itself ends a moment after it began.
    TheServiceEnds,
}

#[cfg(test)]
impl Default for Take {
    fn default() -> Self {
        Self {
            seconds: 2,
            ends: Ends::WhenStopped,
        }
    }
}

#[cfg(test)]
impl Take {
    fn samples(&self) -> Vec<f32> {
        (0..self.seconds * 16_000)
            .map(|i| 0.2 * (i as f32 * 440.0 * std::f32::consts::TAU / 16_000.0).sin())
            .collect()
    }

    fn stopped(&self, session_id: Uuid, reason: CaptureStopReason) -> CaptureEvent {
        use crate::audio::capture::FirstFault;
        let gap = reason == CaptureStopReason::Gap;
        let fault = reason == CaptureStopReason::Fault;
        let samples = self.samples();
        CaptureEvent::Stopped {
            session_id,
            reason,
            diagnostics: CaptureDiagnostics {
                callbacks: 1,
                frames: samples.len(),
                startup_xruns: 0,
                stream_error: None,
                stream_error_kind: match reason {
                    CaptureStopReason::Gap => Some(BackendKind::Xrun),
                    CaptureStopReason::Fault => Some(BackendKind::DeviceNotAvailable),
                    _ => None,
                },
                fault_position: (gap || fault).then_some((100, 1_000, usize::from(gap))),
                first_fault: match reason {
                    CaptureStopReason::Gap => Some(FirstFault::MidGap),
                    CaptureStopReason::Fault => Some(FirstFault::Other),
                    _ => None,
                },
                later_faults: 0,
                longest_wait_ms: 0,
                fault_wait_ms: None,
                microphone: None,
                timings: CaptureStopTimings {
                    began: Instant::now(),
                    stream_stop_ms: 0,
                    conversion_ms: 0,
                },
            },
            result: if fault {
                Err(AudioError::CaptureFailed)
            } else {
                Ok(CapturedAudio {
                    samples,
                    startup_xrun: false,
                    mid_xrun: gap,
                    max_duration_reached: reason == CaptureStopReason::MaxDuration,
                    peak: None,
                })
            },
        }
    }
}

fn finish(
    session_id: Uuid,
    capture: AudioCapture,
    requested_reason: CaptureStopReason,
    max_duration: Duration,
    outgoing: &SyncSender<CaptureEvent>,
    level_bits: &AtomicU32,
) -> bool {
    let reason = if capture.has_gap_only() {
        CaptureStopReason::Gap
    } else if capture.has_capture_fault() {
        CaptureStopReason::Fault
    } else if capture.max_duration_reached() {
        CaptureStopReason::MaxDuration
    } else {
        requested_reason
    };
    let (callbacks, frames) = capture.capture_counts();
    let startup_xruns = capture.startup_xrun_count();
    let stream_error = capture.capture_error();
    let stream_error_kind = capture.capture_error_kind();
    let fault_position = capture.fault_position();
    let (first_fault, later_faults) = capture.first_fault();
    let (longest_wait_ms, fault_wait_ms) = capture.callback_waits();
    let microphone = capture.microphone();
    let (result, timings) = capture.stop_measured();
    let diagnostics = CaptureDiagnostics {
        callbacks,
        frames,
        startup_xruns,
        stream_error,
        stream_error_kind,
        fault_position,
        first_fault,
        later_faults,
        longest_wait_ms,
        fault_wait_ms,
        microphone,
        timings,
    };
    let result = result.and_then(|audio| {
        if reason == CaptureStopReason::MaxDuration {
            let expected = (max_duration.as_secs_f64() * 16_000.0).round() as usize;
            let tolerance = (expected / 100).clamp(800, 16_000);
            if audio.samples.len().saturating_add(tolerance) < expected {
                return Err(AudioError::CaptureFailed);
            }
        }
        Ok(audio)
    });
    level_bits.store(0, Ordering::Release);
    outgoing
        .send(CaptureEvent::Stopped {
            session_id,
            reason,
            diagnostics,
            result,
        })
        .is_ok()
}

fn run_capture_thread(
    incoming: Receiver<Command>,
    outgoing: SyncSender<CaptureEvent>,
    level_bits: Arc<AtomicU32>,
    // Callbacks and frames received by the recording in progress.
    (callbacks, frames): (Arc<AtomicUsize>, Arc<AtomicUsize>),
    left_ms: Arc<AtomicU64>,
    tap: Arc<Mutex<Option<AudioTap>>>,
    max_duration: Duration,
) {
    let mut active: Option<(Uuid, AudioCapture)> = None;
    let mut started_at: Option<Instant> = None;
    loop {
        // Publish or withdraw the running recording for reading while it continues.
        if let Ok(mut slot) = tap.lock() {
            if active.is_some() != slot.is_some() {
                *slot = active.as_ref().map(|(_, capture)| capture.tap());
            }
        }
        let command = if active.is_some() {
            match incoming.recv_timeout(POLL_INTERVAL) {
                Ok(command) => Some(command),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        } else {
            match incoming.recv() {
                Ok(command) => Some(command),
                Err(_) => break,
            }
        };

        match command {
            Some(Command::Start(session_id, preferred)) if active.is_none() => {
                match AudioCapture::start_preferred(preferred.as_deref()) {
                    Ok((capture, fell_back)) => {
                        if fell_back
                            && outgoing
                                .send(CaptureEvent::PreferredDeviceMissing(session_id))
                                .is_err()
                        {
                            break;
                        }
                        active = Some((session_id, capture));
                        started_at = Some(Instant::now());
                        callbacks.store(0, Ordering::Release);
                        frames.store(0, Ordering::Release);
                        if outgoing.send(CaptureEvent::Started(session_id)).is_err() {
                            break;
                        }
                        if let Some((_, capture)) = active.as_mut() {
                            capture.identify();
                        }
                    }
                    Err(error) => {
                        if outgoing
                            .send(CaptureEvent::StartFailed(session_id, error))
                            .is_err()
                        {
                            break;
                        }
                    }
                }
            }
            Some(Command::Stop(session_id)) => {
                if active.as_ref().is_some_and(|(id, _)| *id == session_id) {
                    let (_, capture) = active.take().expect("matching active capture");
                    started_at = None;
                    if !finish(
                        session_id,
                        capture,
                        CaptureStopReason::User,
                        max_duration,
                        &outgoing,
                        &level_bits,
                    ) {
                        break;
                    }
                } else if outgoing.send(CaptureEvent::Rejected(session_id)).is_err() {
                    break;
                }
            }
            Some(Command::Cancel(session_id)) => {
                if active.as_ref().is_some_and(|(id, _)| *id == session_id) {
                    let (_, capture) = active.take().expect("matching active capture");
                    started_at = None;
                    capture.cancel();
                    level_bits.store(0, Ordering::Release);
                    if outgoing.send(CaptureEvent::Cancelled(session_id)).is_err() {
                        break;
                    }
                } else if outgoing.send(CaptureEvent::Rejected(session_id)).is_err() {
                    break;
                }
            }
            Some(Command::Start(session_id, _)) => {
                let sent = outgoing.send(CaptureEvent::Rejected(session_id));
                if sent.is_err() {
                    break;
                }
            }
            None => {}
        }

        if active.is_none() {
            left_ms.store(u64::MAX, Ordering::Release);
        }
        if let Some((session_id, capture)) = active.as_ref() {
            level_bits.store(capture.level().to_bits(), Ordering::Release);
            let (callback_count, frame_count) = capture.capture_counts();
            callbacks.store(callback_count, Ordering::Release);
            frames.store(frame_count, Ordering::Release);
            let time_limit_reached =
                started_at.is_some_and(|start| start.elapsed() >= max_duration);
            let left = started_at.map_or(u64::MAX - 1, |start| {
                max_duration.saturating_sub(start.elapsed()).as_millis() as u64
            });
            left_ms.store(left.min(u64::MAX - 1), Ordering::Release);
            if capture.has_capture_fault() || capture.max_duration_reached() || time_limit_reached {
                let session_id = *session_id;
                let reason = if capture.has_capture_fault() {
                    CaptureStopReason::Fault
                } else {
                    CaptureStopReason::MaxDuration
                };
                let (_, capture) = active.take().expect("active capture at termination");
                started_at = None;
                if !finish(
                    session_id,
                    capture,
                    reason,
                    max_duration,
                    &outgoing,
                    &level_bits,
                ) {
                    break;
                }
            }
        }
    }
    if let Some((_, capture)) = active {
        capture.cancel();
    }
    level_bits.store(0, Ordering::Release);
}
