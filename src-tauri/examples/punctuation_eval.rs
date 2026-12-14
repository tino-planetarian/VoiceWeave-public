//! Runs the app's punctuation steps on synthetic text, for scripts/eval/punct-long.py.
//! Each input line is JSON: {"parts": ["…", …], "model": "gemma3:4b" or null}. Each part
//! is what one recognized stretch gave; with a model, a part with a long unmarked run gets
//! the local AI's punctuation first, as in the app. Then the rule punctuation, tidying and
//! paragraphs run on the joined text. Prints one JSON line per input. Nothing is stored.
//! "app:<model>": as the app does since 2026-12-13 (polish::punctuate_with_model once on
//! the joined text). "<model>": the earlier per-part AI. "judge:<model>": no per-part AI; after the rules, the model is asked once, on the whole
//! text, which candidate places end a sentence (polish::judge_sentence_ends).
use std::io::{BufRead, Write};
use std::time::{Duration, Instant};
use voiceweave_lib::{polish, postprocess};

const ENDPOINT: &str = "http://127.0.0.1:11434";
/// Same threshold the app uses before asking the model.
const RUN: usize = 24;

fn main() {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line.expect("utf-8 input");
        let input: serde_json::Value = serde_json::from_str(&line).expect("json input");
        let (judge, model) = match input["model"].as_str() {
            Some(name) if name.starts_with("app:") => (Some(&name[4..]), Some("app")),
            Some(name) if name.starts_with("judge:") => (Some(&name[6..]), None),
            other => (None, other),
        };
        let mut joined = String::new();
        let (mut asked, mut accepted, mut ms) = (0, 0, 0_u128);
        if let (Some(name), Some("app")) = (judge, model) {
            // As the app does now: once on the joined text after the recording.
            let parts: Vec<&str> = input["parts"]
                .as_array()
                .expect("parts")
                .iter()
                .map(|p| p.as_str().expect("part"))
                .collect();
            let started = Instant::now();
            let (text, calls, _) = polish::punctuate_with_model(
                ENDPOINT,
                name,
                &parts.concat(),
                RUN,
                input["budget_ms"]
                    .as_u64()
                    .map_or(polish::PUNCTUATION_BUDGET, Duration::from_millis),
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
        for part in input["parts"].as_array().expect("parts") {
            let part = part.as_str().expect("part text");
            match model.filter(|_| polish::needs_punctuation(part, RUN)) {
                Some(model) => {
                    asked += 1;
                    let started = Instant::now();
                    // Generous: this measures quality; the app's own limit is 5 s.
                    let answer = polish::punctuate(ENDPOINT, model, part, Duration::from_secs(60));
                    ms += started.elapsed().as_millis();
                    match answer {
                        Ok(answer) => {
                            accepted += 1;
                            joined.push_str(&answer);
                        }
                        Err(_) => joined.push_str(part),
                    }
                }
                None => joined.push_str(part),
            }
        }
        let mut text = postprocess::punctuate(&joined).text;
        if let Some(model) = judge {
            asked += 1;
            let started = Instant::now();
            let answer =
                polish::judge_sentence_ends(ENDPOINT, model, &text, Duration::from_secs(60));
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
