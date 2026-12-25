//! Runs the app's punctuation steps on synthetic text, for scripts/eval/punct-long.py.
//! Each input line is JSON: {"parts": ["…", …], "model": "app:gemma3:4b" or null}. Each
//! part is what one recognized stretch gave. Prints one JSON line per input. Nothing is
//! stored.
//! - null: the rules only.
//! - "app:<model>": as the app does since 2026-12-13 (`punctuation::punctuate`, once on the
//!   joined text).
//! - "judge:<model>": after the rules, the model is only asked which candidate places end a
//!   sentence (`punctuation::judge_sentence_ends`).
//!
//! The per-part AI used until 2026-12-13 ("<model>") was removed with its code on
//! 2026-12-25; its results are in docs/VALIDATION.md.
use std::io::{BufRead, Write};
use std::time::{Duration, Instant};
use voiceweave_lib::punctuation;
use voiceweave_lib::text::postprocess;

const ENDPOINT: &str = "http://127.0.0.1:11434";
/// Same threshold the app uses before asking the model.
const RUN: usize = 24;

fn main() {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line.expect("utf-8 input");
        let input: serde_json::Value = serde_json::from_str(&line).expect("json input");
        let joined: String = input["parts"]
            .as_array()
            .expect("parts")
            .iter()
            .map(|part| part.as_str().expect("part text"))
            .collect();
        let model = input["model"].as_str();
        let judge = model.and_then(|name| name.strip_prefix("judge:"));
        let app = model.and_then(|name| name.strip_prefix("app:"));
        assert!(
            model.is_none() || judge.is_some() || app.is_some(),
            "the model is app:<name>, judge:<name> or null"
        );
        if let Some(name) = app {
            // As the app does now: once on the joined text after the recording.
            let started = Instant::now();
            let (text, calls, _) = punctuation::punctuate(
                ENDPOINT,
                name,
                &joined,
                RUN,
                input["budget_ms"]
                    .as_u64()
                    .map_or(punctuation::BUDGET, Duration::from_millis),
                &|| false,
            );
            let ms = started.elapsed().as_millis();
            let text = postprocess::punctuate(&text).text;
            let text = postprocess::close_final(&postprocess::tidy_marks(&text));
            let (text, breaks) = postprocess::paragraphs(&text);
            let result = serde_json::json!({
                "text": text, "breaks": breaks, "asked": calls.asked, "accepted": calls.used, "late": calls.late, "ai_ms": ms,
            });
            writeln!(out, "{result}").expect("write");
            continue;
        }
        let (mut asked, mut accepted, mut ms) = (0, 0, 0_u128);
        let mut text = postprocess::punctuate(&joined).text;
        if let Some(model) = judge {
            asked += 1;
            let started = Instant::now();
            // Generous: this measures quality, not the app's time limit.
            let answer = punctuation::judge_sentence_ends(
                ENDPOINT,
                model,
                &text,
                started + Duration::from_secs(60),
                &|| false,
                &mut None,
            );
            ms += started.elapsed().as_millis();
            if let Ok(answer) = answer {
                accepted += 1;
                text = answer;
            }
        }
        let text = postprocess::close_final(&postprocess::tidy_marks(&text));
        let (text, breaks) = postprocess::paragraphs(&text);
        let result = serde_json::json!({
            "text": text, "breaks": breaks, "asked": asked, "accepted": accepted, "ai_ms": ms,
        });
        writeln!(out, "{result}").expect("write");
    }
}
