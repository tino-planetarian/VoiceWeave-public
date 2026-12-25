//! From the device's rate to the 16 kHz the recognizer reads.

use super::AudioError;
use audioadapter_buffers::owned::InterleavedOwned;
use rubato::{Fft, FixedSync, Resampler};

const OUTPUT_RATE: u32 = 16_000;

pub fn resample_mono(samples: Vec<f32>, input_rate: u32) -> Result<Vec<f32>, AudioError> {
    if input_rate == 0 || samples.is_empty() || samples.iter().any(|x| !x.is_finite()) {
        return Err(AudioError::ConversionFailed);
    }
    if input_rate == OUTPUT_RATE {
        return Ok(samples);
    }
    let input_len = samples.len();
    let input = InterleavedOwned::new_from(samples, 1, input_len)
        .map_err(|_| AudioError::ConversionFailed)?;
    let mut resampler = Fft::<f32>::new(
        input_rate as usize,
        OUTPUT_RATE as usize,
        1024,
        1,
        FixedSync::Input,
    )
    .map_err(|_| AudioError::ConversionFailed)?;
    let output = resampler
        .process_all(&input, input_len, None)
        .map_err(|_| AudioError::ConversionFailed)?;
    // Resampling rings past full scale around clipped input (a sound at 0 dB); the
    // worker refuses any sample beyond ±1.0, so one loud moment lost a whole recording.
    let mut samples = output.take_data();
    for sample in &mut samples {
        *sample = sample.clamp(-1.0, 1.0);
    }
    Ok(samples)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resamples_common_device_rates_without_losing_tail() {
        for rate in [44_100, 48_000] {
            let samples: Vec<f32> = (0..rate)
                .map(|i| ((i as f32 / rate as f32) * 2.0 * std::f32::consts::PI * 440.0).sin())
                .collect();
            let output = resample_mono(samples, rate).unwrap();
            assert!(
                (15_990..=16_010).contains(&output.len()),
                "rate {rate}: {}",
                output.len()
            );
            assert!(output.iter().all(|x| x.is_finite()));
            assert!(output[output.len() - 100..].iter().any(|x| x.abs() > 0.1));
        }
    }

    #[test]
    fn clipped_input_stays_within_full_scale_after_resampling() {
        // A square wave at full scale (a clipped loud sound) rings past ±1.0 when resampled.
        let samples: Vec<f32> = (0..48_000)
            .map(|i| if (i / 40) % 2 == 0 { 1.0 } else { -1.0 })
            .collect();
        let output = resample_mono(samples, 48_000).unwrap();
        assert!(output.iter().all(|x| x.abs() <= 1.0));
        assert!(output.iter().any(|x| x.abs() > 0.99));
    }

    #[test]
    fn rejects_nonfinite_samples() {
        assert_eq!(
            resample_mono(vec![f32::NAN], 48_000),
            Err(AudioError::ConversionFailed)
        );
    }
}
