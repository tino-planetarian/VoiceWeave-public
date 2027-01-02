//! One recording from the microphone. The stream is opened here (`AudioCapture`); the audio
//! arrives on the capture thread (`shared`), which must never wait for anything.

mod devices;
mod faults;
mod priority;
mod resample;
mod samples;
mod shared;
mod waits;

pub use devices::{input_devices, InputDeviceInfo, Microphone, MicrophoneKind};
pub use faults::{backend_kind, BackendKind, FirstFault, MAX_STARTUP_XRUNS};
pub use priority::prepare_capture_priority;
pub use resample::resample_mono;

use crate::audio::levels::{peak_detail, PeakDetail};
use crate::clock::elapsed_ms;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream};
use faults::{first_fault, gap_only, mark_stream_error};
use samples::{CaptureSample, RawSamples};
use shared::{consume, Shared};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Instant;

pub const MAX_CAPTURE_SECONDS: u64 = 300;
/// How much audio WASAPI may hold for us. The callback still runs every device period
/// (about 10 ms); a larger buffer only gives a held-up capture thread more time before
/// audio is lost. The default (0) leaves about one period of slack, so a thread held up
/// for some tens of ms lost audio and stopped the recording (6 gaps in 535 recordings
/// with free memory, 2026-12; hypothesis, to be checked with `CallbackWaits`).
const CAPTURE_BUFFER_MS: u32 = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioError {
    NoInputDevice,
    UnsupportedFormat,
    CaptureFailed,
    Overflow,
    TooShort,
    ConversionFailed,
    InputConfigFailed(cpal::ErrorKind),
    BuildStreamFailed(cpal::ErrorKind),
    PlayStreamFailed(cpal::ErrorKind),
}

#[derive(Clone, Copy, Debug)]
pub struct CaptureStopTimings {
    pub began: Instant,
    pub stream_stop_ms: u64,
    pub conversion_ms: u64,
}

pub struct AudioCapture {
    stream: Stream,
    device: cpal::Device,
    microphone: Option<Microphone>,
    shared: Arc<Shared>,
    sample_rate: u32,
}

/// The mono copy of the recording in progress, for recognition while speaking.
#[derive(Clone)]
pub struct AudioTap {
    shared: Arc<Shared>,
    pub sample_rate: u32,
}

impl AudioTap {
    /// The frames recorded since the last call, at the device rate. None if the copy
    /// stopped (nobody read it for too long): the recording then goes the usual way.
    pub fn drain(&self) -> Option<Vec<f32>> {
        if self.shared.tap_overflow.load(Ordering::Acquire) {
            return None;
        }
        // Swapping the vector out keeps the lock for an instant.
        self.shared
            .tap
            .lock()
            .ok()
            .map(|mut tap| std::mem::take(&mut *tap))
    }
}

#[cfg(test)]
impl AudioTap {
    /// A recording in progress that holds `samples` already, for the pipeline's tests.
    pub fn scripted(sample_rate: u32, samples: Vec<f32>) -> Self {
        let shared = Shared::new(RawSamples::F32(Vec::new()), 0, 1, sample_rate);
        *shared.tap.lock().expect("a new lock") = samples;
        Self {
            shared: Arc::new(shared),
            sample_rate,
        }
    }
}

pub struct CapturedAudio {
    pub samples: Vec<f32>,
    pub startup_xrun: bool,
    /// The recording stopped at a gap in the middle (an Xrun): the result must only be
    /// copied, never typed, since words near the gap may be missing.
    pub mid_xrun: bool,
    pub max_duration_reached: bool,
    /// The loudest moment and samples near full scale, before resampling (numbers only).
    pub peak: Option<PeakDetail>,
}

fn build_stream<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    shared: Arc<Shared>,
) -> Result<Stream, AudioError>
where
    T: CaptureSample,
{
    let on_data = shared.clone();
    let on_error = shared;
    // Room for a second of copy frames, so handing them over rarely allocates.
    let mut carry = Vec::with_capacity(config.sample_rate as usize);
    device
        .build_input_stream::<T, _, _>(
            config,
            move |data, _| consume(data, &on_data, &mut carry),
            move |error| {
                if let Ok(mut slot) = on_error.last_error.lock() {
                    *slot = Some(error.to_string());
                }
                if let Ok(mut slot) = on_error.last_error_kind.lock() {
                    *slot = Some(backend_kind(error.kind()));
                }
                mark_stream_error(&on_error, error.kind());
            },
            None,
        )
        .map_err(|error| AudioError::BuildStreamFailed(error.kind()))
}

impl AudioCapture {
    pub fn start_default() -> Result<Self, AudioError> {
        let device = cpal::default_host()
            .default_input_device()
            .ok_or(AudioError::NoInputDevice)?;
        Self::start_device(device)
    }

    /// Start on the preferred device when it is present, otherwise on the system
    /// default. The flag reports that the preferred device was missing, so the caller
    /// can tell the user; the preference itself is kept for when it returns.
    pub fn start_preferred(preferred: Option<&str>) -> Result<(Self, bool), AudioError> {
        let Some(preferred) = preferred else {
            return Ok((Self::start_default()?, false));
        };
        let host = cpal::default_host();
        let device = preferred
            .parse::<cpal::DeviceId>()
            .ok()
            .and_then(|id| host.device_by_id(&id));
        match device {
            Some(device) => Ok((Self::start_device(device)?, false)),
            None => Ok((Self::start_default()?, true)),
        }
    }

    pub fn start_device(device: cpal::Device) -> Result<Self, AudioError> {
        let supported = device
            .default_input_config()
            .map_err(|error| AudioError::InputConfigFailed(error.kind()))?;
        let sample_rate = supported.sample_rate();
        let channels = usize::from(supported.channels());
        if sample_rate == 0 || sample_rate > 96_000 || channels == 0 {
            return Err(AudioError::UnsupportedFormat);
        }
        let max_frames = sample_rate as usize * MAX_CAPTURE_SECONDS as usize;
        let max_values = max_frames
            .checked_mul(channels)
            .ok_or(AudioError::UnsupportedFormat)?;
        const MAX_RAW_BYTES: usize = 256 * 1024 * 1024;
        if max_values
            .checked_mul(std::mem::size_of::<f32>())
            .is_none_or(|bytes| bytes > MAX_RAW_BYTES)
        {
            return Err(AudioError::UnsupportedFormat);
        }
        let samples = match supported.sample_format() {
            SampleFormat::F32 => RawSamples::F32(Vec::with_capacity(max_values)),
            SampleFormat::I16 => RawSamples::I16(Vec::with_capacity(max_values)),
            SampleFormat::U16 => RawSamples::U16(Vec::with_capacity(max_values)),
            _ => return Err(AudioError::UnsupportedFormat),
        };
        let shared = Arc::new(Shared::new(samples, max_frames, channels, sample_rate));
        let build = |config: cpal::StreamConfig| match supported.sample_format() {
            SampleFormat::F32 => build_stream::<f32>(&device, config, shared.clone()),
            SampleFormat::I16 => build_stream::<i16>(&device, config, shared.clone()),
            SampleFormat::U16 => build_stream::<u16>(&device, config, shared.clone()),
            _ => Err(AudioError::UnsupportedFormat),
        };
        let mut config = supported.config();
        config.buffer_size = cpal::BufferSize::Fixed(sample_rate * CAPTURE_BUFFER_MS / 1000);
        // A device that refuses the larger buffer records as before.
        let stream = match build(config) {
            Ok(stream) => stream,
            Err(_) => build(supported.config())?,
        };
        stream
            .play()
            .map_err(|error| AudioError::PlayStreamFailed(error.kind()))?;
        Ok(Self {
            stream,
            device,
            microphone: None,
            shared,
            sample_rate,
        })
    }

    /// Notes which microphone this is, once the recording runs: asking takes a moment.
    pub fn identify(&mut self) {
        self.microphone = Microphone::of(&self.device);
    }

    pub fn microphone(&self) -> Option<Microphone> {
        self.microphone
    }

    pub fn level(&self) -> f32 {
        f32::from_bits(self.shared.level_bits.load(Ordering::Acquire))
    }

    pub fn tap(&self) -> AudioTap {
        AudioTap {
            shared: self.shared.clone(),
            sample_rate: self.sample_rate,
        }
    }

    pub fn capture_counts(&self) -> (usize, usize) {
        (
            self.shared.callback_count.load(Ordering::Acquire),
            self.shared.frame_count.load(Ordering::Acquire),
        )
    }

    pub fn max_duration_reached(&self) -> bool {
        self.shared.max_duration_reached.load(Ordering::Acquire)
    }

    pub fn has_capture_fault(&self) -> bool {
        self.shared.failed.load(Ordering::Acquire) || self.shared.overflow.load(Ordering::Acquire)
    }

    /// The only fault is a gap in the middle (Xrun): the audio up to now is kept.
    pub fn has_gap_only(&self) -> bool {
        gap_only(&self.shared)
    }

    /// Whether the capture thread was promoted. Meaningful once a callback has run.
    pub fn priority_boosted(&self) -> bool {
        self.shared.priority_boosted.load(Ordering::Acquire)
    }

    pub fn startup_xrun_count(&self) -> usize {
        self.shared.startup_xruns.load(Ordering::Acquire)
    }

    pub fn capture_error(&self) -> Option<String> {
        self.shared
            .last_error
            .lock()
            .ok()
            .and_then(|slot| slot.clone())
    }

    /// Callback index, milliseconds of captured audio, and total Xruns at the first
    /// fatal stream error. None when no fatal stream error happened.
    pub fn fault_position(&self) -> Option<(usize, u64, usize)> {
        let callback = self.shared.fault_callback.load(Ordering::Acquire);
        if callback == usize::MAX {
            return None;
        }
        let frames = self.shared.fault_frames.load(Ordering::Acquire);
        let audio_ms = (frames as u64).saturating_mul(1000) / u64::from(self.sample_rate.max(1));
        Some((
            callback,
            audio_ms,
            self.shared.xruns.load(Ordering::Acquire),
        ))
    }

    /// The longest time between two data callbacks (ms), and the longest up to the first
    /// fatal error (ms), if there was one after audio began.
    pub fn callback_waits(&self) -> (u64, Option<u64>) {
        self.shared.waits.report()
    }

    /// What the first fatal error was, and how many fatal errors followed it.
    pub fn first_fault(&self) -> (Option<FirstFault>, usize) {
        (
            first_fault(&self.shared),
            self.shared.later_faults.load(Ordering::Acquire),
        )
    }

    /// The kind of the first fatal error, or of the last tolerated one when none was fatal.
    pub fn capture_error_kind(&self) -> Option<BackendKind> {
        let first = self.shared.fault_kind.lock().ok().and_then(|kind| *kind);
        first.or_else(|| {
            self.shared
                .last_error_kind
                .lock()
                .ok()
                .and_then(|kind| *kind)
        })
    }

    pub fn stop(self) -> Result<CapturedAudio, AudioError> {
        self.stop_measured().0
    }

    pub fn stop_measured(self) -> (Result<CapturedAudio, AudioError>, CaptureStopTimings) {
        let began = Instant::now();
        drop(self.stream);
        let stream_stop_ms = elapsed_ms(began);
        let conversion = Instant::now();
        let result = (|| {
            if self.shared.failed.load(Ordering::Acquire) && !gap_only(&self.shared) {
                return Err(AudioError::CaptureFailed);
            }
            if self.shared.overflow.load(Ordering::Acquire) {
                return Err(AudioError::Overflow);
            }
            let mut guard = self
                .shared
                .samples
                .lock()
                .map_err(|_| AudioError::CaptureFailed)?;
            let samples = std::mem::replace(&mut *guard, RawSamples::F32(Vec::new()));
            if samples.frame_len(self.shared.channels) < (self.sample_rate as usize * 3 / 10) {
                return Err(AudioError::TooShort);
            }
            let mono = samples.into_mono(self.shared.channels);
            let fault_frames = self.shared.fault_frames.load(Ordering::Acquire);
            let peak = peak_detail(
                &mono,
                self.sample_rate,
                self.shared.startup_xruns.load(Ordering::Acquire),
                self.shared.startup_frames,
                (fault_frames != usize::MAX).then_some(fault_frames),
                self.shared.xruns.load(Ordering::Acquire),
            );
            let samples = resample_mono(mono, self.sample_rate)?;
            Ok(CapturedAudio {
                samples,
                peak: Some(peak),
                startup_xrun: self.shared.startup_xruns.load(Ordering::Acquire) != 0,
                mid_xrun: self.shared.mid_xrun.load(Ordering::Acquire),
                max_duration_reached: self.shared.max_duration_reached.load(Ordering::Acquire),
            })
        })();
        (
            result,
            CaptureStopTimings {
                began,
                stream_stop_ms,
                conversion_ms: elapsed_ms(conversion),
            },
        )
    }

    pub fn cancel(self) {
        drop(self.stream);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn reading_the_copy_never_fails_the_recording() {
        let shared = Arc::new(Shared {
            callback_count: AtomicUsize::new(1),
            tap_limit: 8,
            ..Shared::new(RawSamples::F32(Vec::with_capacity(16)), 16, 1, 48_000)
        });
        let tap = AudioTap {
            shared: shared.clone(),
            sample_rate: 16_000,
        };
        let mut carry = Vec::new();
        consume(&[0.1_f32, 0.2], &shared, &mut carry);
        // The reader holds the copy while the next block arrives: the recording goes on
        // and the block waits in `carry`.
        {
            let _held = shared.tap.lock().unwrap();
            consume(&[0.3_f32], &shared, &mut carry);
        }
        assert!(!shared.overflow.load(Ordering::Acquire));
        assert_eq!(carry, vec![0.3]);
        consume(&[0.4_f32], &shared, &mut carry);
        assert_eq!(tap.drain(), Some(vec![0.1, 0.2, 0.3, 0.4]));
        assert_eq!(tap.drain(), Some(vec![]));
        assert_eq!(shared.frame_count.load(Ordering::Acquire), 4);
        // Nobody reads: the copy stops at its limit, the recording itself goes on.
        consume(&[0.0_f32; 9], &shared, &mut carry);
        assert_eq!(tap.drain(), None);
        assert!(!shared.overflow.load(Ordering::Acquire));
    }
}
