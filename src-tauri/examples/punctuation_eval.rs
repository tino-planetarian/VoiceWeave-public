//! Runs the app's punctuation steps on synthetic text, for scripts/eval/punct-long.py.
//! Each input line is JSON: {"parts": ["…", …], "model": "gemma3:4b" or null}. Each part
//! is what one recognized stretch gave; with a model, a part with a long unmarked run gets
//! the local AI's punctuation first, as in the app. Then the rule punctuation, tidying and
//! paragraphs run on the joined text. Prints one JSON line per input. Nothing is stored.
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
        let model = input["model"].as_str();
        let mut joined = String::new();
        let (mut asked, mut accepted, mut ms) = (0, 0, 0_u128);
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
        let text = postprocess::punctuate(&joined).text;
        let text = postprocess::close_final(&postprocess::tidy_marks(&text));
        let (text, breaks) = postprocess::paragraphs(&text);
        let result = serde_json::json!({
            "text": text, "breaks": breaks, "asked": asked, "accepted": accepted, "ai_ms": ms,
        });
        writeln!(out, "{result}").expect("write");
    }
}
