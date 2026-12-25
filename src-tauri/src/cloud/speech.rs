//! Recognition on Groq's servers (the "クラウドで認識" mode): the one place that sends the
//! recording itself, only when the user chose that mode.

use super::{check_status, json, load_key, request, CloudError, CloudTrace, Provider};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Whisper large-v3 (the PC's "高精度") on Groq's servers: on that hardware it is about
/// as fast as turbo (189x vs 216x real time) and makes fewer errors, with the same free
/// limits (2026-10: 2,000 requests and 8 hours of audio a day), so the cloud uses it.
/// Turbo is tried only if Groq refuses large-v3 (for example after retiring it).
pub const TRANSCRIBE_MODELS: [&str; 2] = ["whisper-large-v3", "whisper-large-v3-turbo"];
/// Whisper reads at most 224 tokens of prompt; Japanese is about one token per
/// character, so the hints are cut well before that.
const PROMPT_CHARS: usize = 150;

/// Recognize a recording (16 kHz mono) on Groq: the text and the model that wrote it.
/// Sends the audio and the hints; nothing is kept on this PC. Blocking; run off the
/// async runtime.
///
/// `english`: the English shortcut; the audio is taken as English and the Japanese hints
/// are not sent.
///
/// `traces` gets one entry per request as it goes, so a caller that stops waiting can
/// still see where the request was.
///
/// `abandoned` is asked right before each request: after Esc, a model that turned the
/// first request down is not sent the voice again (review 2026-12-14, C4-01).
pub fn transcribe(
    samples: &[f32],
    hints: &[String],
    english: bool,
    traces: &Mutex<Vec<Arc<Mutex<CloudTrace>>>>,
    abandoned: &dyn Fn() -> bool,
) -> Result<(String, &'static str), CloudError> {
    let key = load_key(Provider::Groq).ok_or(CloudError::NoKey)?;
    each_model(&TRANSCRIBE_MODELS, abandoned, |model| {
        let trace = Arc::new(Mutex::new(CloudTrace::of(model)));
        if let Ok(mut traces) = traces.lock() {
            traces.push(trace.clone());
        }
        transcribe_with(&key, model, samples, hints, english, &trace)
    })
}

/// Try the models in turn while one turns the request down, unless abandoned first.
fn each_model<T>(
    models: &[&'static str],
    abandoned: &dyn Fn() -> bool,
    mut send: impl FnMut(&'static str) -> Result<T, CloudError>,
) -> Result<(T, &'static str), CloudError> {
    let mut result = Err(CloudError::Rejected);
    for &model in models {
        if abandoned() {
            break;
        }
        result = send(model).map(|answer| (answer, model));
        if !matches!(result, Err(CloudError::Rejected)) {
            break;
        }
    }
    result
}

fn transcribe_with(
    key: &str,
    model: &str,
    samples: &[f32],
    hints: &[String],
    english: bool,
    trace: &Mutex<CloudTrace>,
) -> Result<String, CloudError> {
    let timeout = step_timeout(samples.len());
    let boundary = format!("VoiceWeave{}", uuid::Uuid::new_v4().simple());
    let prompt = if english {
        String::new()
    } else {
        prompt(hints)
    };
    let mut fields = vec![
        ("model", model),
        ("language", if english { "en" } else { "ja" }),
        ("response_format", "json"),
        ("temperature", "0"),
    ];
    if !prompt.is_empty() {
        fields.push(("prompt", prompt.as_str()));
    }
    let body = multipart(&boundary, &fields, &wav(samples));
    let content_type = format!("multipart/form-data; boundary={boundary}");
    let path = "/openai/v1/audio/transcriptions";
    let content = Some((content_type.as_str(), body.as_slice()));
    let (status, response) = request(
        Provider::Groq,
        key,
        "POST",
        path,
        content,
        timeout,
        Some(trace),
    )?;
    check_status(status)?;
    let value = json(&response)?;
    // An empty text is a valid answer (silence); the caller treats it like the PC's.
    Ok(value["text"]
        .as_str()
        .ok_or(CloudError::BadResponse)?
        .trim()
        .to_owned())
}

/// WinHTTP's limit for each step of one request (name lookup, connecting, sending,
/// receiving). Uploading takes longest on a slow office line: 32 KB per second of speech.
fn step_timeout(samples: usize) -> Duration {
    Duration::from_secs(15 + samples as u64 / 16_000 / 3)
}

/// How long the user waits for the cloud in all, before the PC recognizes the recording.
/// WinHTTP's limits apply to each step separately (and proxy detection has none), so one
/// stalled request took 65 s for 7 s of speech (2026-12-09); the caller stops waiting here.
pub fn transcribe_deadline(samples: usize) -> Duration {
    step_timeout(samples) + Duration::from_secs(3)
}

/// How long the cloud gets, from sending, when this PC has already recognized the
/// recording: Groq's large-v3 makes fewer errors, so a usual answer (0.5–1 s for a short
/// recording, 2026-12-09) is still taken; a slow one is not waited for. Allows the upload
/// on a slow line (32 KB per second of speech at about 1 Mbit/s).
pub fn cloud_grace(samples: usize) -> Duration {
    Duration::from_millis(1_500 + samples as u64 / 16_000 * 250)
}

/// 16 kHz mono samples as a 16-bit PCM WAV file (32 KB per second).
fn wav(samples: &[f32]) -> Vec<u8> {
    let data = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1_u16.to_le_bytes()); // mono
    out.extend_from_slice(&16_000_u32.to_le_bytes());
    out.extend_from_slice(&32_000_u32.to_le_bytes());
    out.extend_from_slice(&2_u16.to_le_bytes());
    out.extend_from_slice(&16_u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for sample in samples {
        out.extend_from_slice(&((sample.clamp(-1.0, 1.0) * 32_767.0) as i16).to_le_bytes());
    }
    out
}

/// The dictionary and screen hints as the prompt, joined like the PC's worker does,
/// cut at a whole hint within `PROMPT_CHARS`.
fn prompt(hints: &[String]) -> String {
    let mut prompt = String::new();
    for hint in hints {
        let separator = usize::from(!prompt.is_empty());
        if prompt.chars().count() + separator + hint.chars().count() > PROMPT_CHARS {
            break;
        }
        if separator == 1 {
            prompt.push('、');
        }
        prompt.push_str(hint);
    }
    prompt
}

fn multipart(boundary: &str, fields: &[(&str, &str)], audio: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(audio.len() + 1024);
    for (name, value) in fields {
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
            )
            .as_bytes(),
        );
    }
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"audio.wav\"\r\nContent-Type: audio/wav\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(audio);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn the_whole_cloud_wait_is_bounded() {
        assert_eq!(transcribe_deadline(7 * 16_000), Duration::from_secs(20));
        assert_eq!(transcribe_deadline(60 * 16_000), Duration::from_secs(38));
        assert_eq!(cloud_grace(7 * 16_000), Duration::from_millis(3_250));
        assert!(cloud_grace(60 * 16_000) < transcribe_deadline(60 * 16_000));
    }

    /// Sends a synthetic tone (no voice) to Groq with the saved key, 15 times, and prints
    /// each request's steps: for telling this code's stalls from the network's.
    /// `cargo test groq_round_trips -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn groq_round_trips_from_this_code() {
        let tone: Vec<f32> = (0..3 * 16_000)
            .map(|i| 0.1 * (i as f32 * 2.0 * std::f32::consts::PI * 220.0 / 16_000.0).sin())
            .collect();
        let rounds = std::env::var("VW_ROUNDS")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(15);
        for round in 0..rounds {
            let traces = Mutex::new(Vec::new());
            let started = Instant::now();
            let result = transcribe(&tone, &[], false, &traces, &|| false);
            let steps: Vec<CloudTrace> = traces
                .lock()
                .unwrap()
                .iter()
                .map(|trace| trace.lock().unwrap().clone())
                .collect();
            eprintln!(
                "{round}: {:?} in {} ms: {:?}",
                result.map(|(_, model)| model),
                started.elapsed().as_millis(),
                steps
            );
        }
    }

    #[test]
    fn audio_is_sent_as_16_bit_wav_with_the_hints_as_prompt() {
        let file = wav(&[0.0, 1.0, -1.0, 0.5]);
        assert_eq!(&file[..4], b"RIFF");
        assert_eq!(file.len(), 44 + 8);
        assert_eq!(&file[46..48], &[0xff, 0x7f]);
        let hints: Vec<String> = ["VoiceWeave", "衝", "カシオペヤ座"]
            .map(String::from)
            .into();
        assert_eq!(prompt(&hints), "VoiceWeave、衝、カシオペヤ座");
        let many: Vec<String> = (0..100).map(|i| format!("用語{i}")).collect();
        let cut = prompt(&many);
        assert!(cut.chars().count() <= PROMPT_CHARS && cut.ends_with(char::is_numeric));
        let body = multipart("B", &[("model", TRANSCRIBE_MODELS[0])], b"WAV");
        // A model that turns the request down is followed by the next one, unless the
        // recording was cancelled meanwhile (review 2026-12-14, C4-01).
        let sent = std::cell::RefCell::new(Vec::new());
        let cancelled = std::cell::Cell::new(false);
        let result = each_model(&["a", "b", "c"], &|| cancelled.get(), |model| {
            sent.borrow_mut().push(model);
            cancelled.set(true);
            Err::<(), _>(CloudError::Rejected)
        });
        assert_eq!(*sent.borrow(), ["a"]);
        assert_eq!(result, Err(CloudError::Rejected));
        sent.borrow_mut().clear();
        let result = each_model(&["a", "b"], &|| false, |model| {
            sent.borrow_mut().push(model);
            if model == "a" {
                Err(CloudError::Rejected)
            } else {
                Ok(7)
            }
        });
        assert_eq!(result, Ok((7, "b")));
        assert_eq!(*sent.borrow(), ["a", "b"]);
        assert_eq!(
            each_model(&["a"], &|| true, |_| Ok(1)),
            Err(CloudError::Rejected)
        );
        let text = String::from_utf8(body).unwrap();
        assert!(text.starts_with("--B\r\nContent-Disposition: form-data; name=\"model\""));
        assert!(text.ends_with("WAV\r\n--B--\r\n"));
        assert_eq!(Provider::parse("groq"), Some(Provider::Groq));
    }
}
