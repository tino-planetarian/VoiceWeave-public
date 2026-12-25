//! The samples as the device delivers them (three formats), kept as they are while
//! recording and turned into one channel of numbers after it.

pub(super) trait ToF32 {
    fn to_f32(self) -> f32;
}

impl ToF32 for f32 {
    fn to_f32(self) -> f32 {
        self
    }
}
impl ToF32 for i16 {
    fn to_f32(self) -> f32 {
        self as f32 / 32768.0
    }
}
impl ToF32 for u16 {
    fn to_f32(self) -> f32 {
        (self as f32 - 32768.0) / 32768.0
    }
}

pub(super) enum RawSamples {
    F32(Vec<f32>),
    I16(Vec<i16>),
    U16(Vec<u16>),
}

impl RawSamples {
    pub(super) fn frame_len(&self, channels: usize) -> usize {
        match self {
            Self::F32(samples) => samples.len() / channels,
            Self::I16(samples) => samples.len() / channels,
            Self::U16(samples) => samples.len() / channels,
        }
    }

    pub(super) fn into_mono(self, channels: usize) -> Vec<f32> {
        fn convert<T: ToF32 + Copy>(samples: Vec<T>, channels: usize) -> Vec<f32> {
            samples
                .chunks_exact(channels)
                .map(|frame| {
                    let mono =
                        frame.iter().map(|sample| sample.to_f32()).sum::<f32>() / channels as f32;
                    if mono.is_finite() {
                        mono.clamp(-1.0, 1.0)
                    } else {
                        0.0
                    }
                })
                .collect()
        }
        match self {
            Self::F32(samples) => convert(samples, channels),
            Self::I16(samples) => convert(samples, channels),
            Self::U16(samples) => convert(samples, channels),
        }
    }
}

pub(super) trait CaptureSample: cpal::SizedSample + ToF32 + Copy + Send + 'static {
    fn append(buffer: &mut RawSamples, data: &[Self]) -> bool;
}

impl CaptureSample for f32 {
    fn append(buffer: &mut RawSamples, data: &[Self]) -> bool {
        if let RawSamples::F32(samples) = buffer {
            samples.extend_from_slice(data);
            true
        } else {
            false
        }
    }
}
impl CaptureSample for i16 {
    fn append(buffer: &mut RawSamples, data: &[Self]) -> bool {
        if let RawSamples::I16(samples) = buffer {
            samples.extend_from_slice(data);
            true
        } else {
            false
        }
    }
}
impl CaptureSample for u16 {
    fn append(buffer: &mut RawSamples, data: &[Self]) -> bool {
        if let RawSamples::U16(samples) = buffer {
            samples.extend_from_slice(data);
            true
        } else {
            false
        }
    }
}
