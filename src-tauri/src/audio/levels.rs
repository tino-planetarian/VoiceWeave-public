//! How loud a recording was: whether there was a voice at all, and where its loudest
//! moment came from. Numbers only, never the sound.

use serde::{Deserialize, Serialize};

/// The loudest moment (dB below full scale, 0 = loudest possible) and the time that
/// sounded like a voice (louder than -45 dB). Tells a silent microphone from speech the
/// recognizer could not read.
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct Loudness {
    pub peak_db: i32,
    pub voiced_ms: u64,
    pub audio_ms: u64,
}

/// Loudness of 16 kHz samples, in 20 ms steps.
pub fn loudness(samples: &[f32]) -> Loudness {
    const STEP: usize = 320;
    let voiced_rms = 10_f32.powf(-45.0 / 20.0);
    let peak = samples
        .iter()
        .fold(0_f32, |peak, sample| peak.max(sample.abs()));
    let voiced_steps = samples
        .chunks(STEP)
        .filter(|step| {
            let power = step.iter().map(|sample| sample * sample).sum::<f32>() / step.len() as f32;
            power.sqrt() > voiced_rms
        })
        .count();
    Loudness {
        peak_db: if peak > 0.0 {
            (20.0 * peak.log10()).floor().max(-100.0) as i32
        } else {
            -100
        },
        voiced_ms: voiced_steps as u64 * 20,
        audio_ms: samples.len() as u64 / 16,
    }
}

/// Where the loudest moment of a recording was and how often the microphone's own
/// samples (before resampling) came near full scale, to tell a click from the device
/// (one or a few samples, perhaps at a gap) from breath or a voice (many, in bursts).
/// Numbers only, never the sound (added 2026-12-18 after a recording at 0 dB failed).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct PeakDetail {
    /// Milliseconds from the start of the recording to the loudest sample.
    pub peak_at_ms: u64,
    /// The loudest sample before resampling, in dB below full scale.
    pub peak_db: i32,
    /// Samples at -1 dB or louder.
    pub near_full: u32,
    /// Separate moments those samples fall in (apart by 50 ms or more).
    pub near_full_bursts: u32,
    /// Gaps (Xruns) the microphone reported during the recording.
    pub xruns: u32,
    /// The loudest sample was within 0.2 s of a gap.
    pub near_gap: bool,
}

/// Peak details of mono samples at the device's rate. `startup_frames`: the start-up
/// window whose gaps are tolerated; `fault_frame`: where the first fatal gap was.
pub fn peak_detail(
    samples: &[f32],
    rate: u32,
    startup_gaps: usize,
    startup_frames: usize,
    fault_frame: Option<usize>,
    xruns: usize,
) -> PeakDetail {
    const NEAR_FULL: f32 = 0.891; // -1 dB
    let rate = rate.max(1) as usize;
    let apart = rate / 20;
    let near_window = rate / 5;
    let (mut peak, mut peak_at) = (0_f32, 0_usize);
    let (mut near_full, mut bursts, mut last_near) = (0_u32, 0_u32, None::<usize>);
    for (index, sample) in samples.iter().enumerate() {
        let level = sample.abs();
        if level > peak {
            peak = level;
            peak_at = index;
        }
        if level >= NEAR_FULL {
            near_full = near_full.saturating_add(1);
            if last_near.is_none_or(|last| index - last >= apart) {
                bursts = bursts.saturating_add(1);
            }
            last_near = Some(index);
        }
    }
    let near_gap = (startup_gaps > 0 && peak_at <= startup_frames + near_window)
        || fault_frame.is_some_and(|fault| peak_at.abs_diff(fault) <= near_window);
    PeakDetail {
        peak_at_ms: (peak_at as u64).saturating_mul(1000) / rate as u64,
        peak_db: if peak > 0.0 {
            (20.0 * peak.log10()).floor().max(-100.0) as i32
        } else {
            -100
        },
        near_full,
        near_full_bursts: bursts,
        xruns: u32::try_from(xruns).unwrap_or(u32::MAX),
        near_gap,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loudness_tells_silence_from_a_voice() {
        let silent = loudness(&[0.0_f32; 16_000]);
        assert_eq!(
            (silent.peak_db, silent.voiced_ms, silent.audio_ms),
            (-100, 0, 1_000)
        );
        // Half a second of a tone at a tenth of full scale (-20 dB), then quiet.
        let mut samples: Vec<f32> = (0..8_000).map(|i| 0.1 * (i as f32 * 0.2).sin()).collect();
        samples.extend(std::iter::repeat_n(0.001_f32, 8_000));
        let voice = loudness(&samples);
        assert!((-21..=-20).contains(&voice.peak_db), "{}", voice.peak_db);
        assert_eq!(voice.voiced_ms, 500);
    }

    #[test]
    fn a_click_tells_apart_from_a_loud_voice_and_a_gap() {
        let rate = 48_000;
        // Quiet speech with one full-scale sample 2 s in: a click from the device.
        let mut click = vec![0.1_f32; rate as usize * 4];
        click[96_000] = 1.0;
        let detail = peak_detail(&click, rate, 0, 4_800, None, 0);
        assert_eq!(detail.peak_at_ms, 2_000);
        assert_eq!(detail.peak_db, 0);
        assert_eq!((detail.near_full, detail.near_full_bursts), (1, 1));
        assert!(!detail.near_gap);
        // The same click right after a tolerated gap at the start.
        let mut early = vec![0.1_f32; rate as usize];
        early[6_000] = 1.0;
        let detail = peak_detail(&early, rate, 1, 4_800, None, 1);
        assert!(detail.near_gap && detail.xruns == 1);
        // A fatal gap 2 s in, next to the click.
        assert!(peak_detail(&click, rate, 0, 4_800, Some(97_000), 1).near_gap);
        // A loud voice: many samples near full scale in three separate moments.
        let mut voice = vec![0.2_f32; rate as usize * 4];
        for start in [10_000, 60_000, 150_000] {
            for sample in &mut voice[start..start + 500] {
                *sample = 0.95;
            }
        }
        let detail = peak_detail(&voice, rate, 0, 4_800, None, 0);
        assert_eq!((detail.near_full, detail.near_full_bursts), (1_500, 3));
        assert_eq!(detail.peak_db, -1);
        // Silence.
        assert_eq!(
            peak_detail(&[0.0; 100], rate, 0, 4_800, None, 0).peak_db,
            -100
        );
    }
}
