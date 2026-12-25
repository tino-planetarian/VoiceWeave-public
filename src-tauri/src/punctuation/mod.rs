//! Punctuation by the local AI, after the rules: it fills long stretches without any mark
//! and judges which commas end a sentence. Its words are never used, only its marks
//! (`marks`; design §9: insert marks, never rewrite words).

mod calls;
mod marks;
mod sentence_ends;

pub use calls::{PunctuationCalls, PunctuationStep, PunctuationSteps};
pub use sentence_ends::judge_sentence_ends;

use crate::ollama::{self, Kind, OllamaError, Request};
use marks::{place_lines, unmarked_runs, MAX_ALIGN_CHARS};
use sentence_ends::{candidates_in, judge_time};
use std::ops::Range;
use std::time::{Duration, Instant};

/// What the local AI is asked (2026-12-12). Its answer is not typed as it is: only the marks
/// are taken from it and put into the recognized text (`place_marks`), so a word it rewrote
/// no longer throws the whole answer away. Worked examples in the request made each answer
/// about half a second slower without placing marks better (synthetic test, gemma3:4b).
const PROMPT: &str = "あなたは日本語の書き起こしに句読点を入れる係です。入力は、話した言葉を句読点なしで書き起こした文章です。
文が終わる位置に句点「。」を、読みやすくなる区切りに読点「、」を入れて、文章をそのまま返してください。
規則:
- 入れるのは「。」と「、」だけ。
- 文字は一字も変えない・足さない・消さない。漢字やかなも書き換えない。
- 「です」「ます」「ました」「ください」などで文が終わり、次の文が始まる位置には「。」を入れる。
- 「〜ですが」「〜ので」「〜して」「〜けど」のように文が続く位置には「。」を入れない。
- 説明は書かず、句読点を入れた文章だけを出力する。
- 入力が複数の行のときは、行ごとに句読点を入れ、行の数と順番はそのまま返す。";

/// How long a recording waits for the local AI's punctuation at most, all steps together
/// (review 2026-12-14, C4-06: up to 5 s for the stretches alone, plus 3 s for the judging,
/// felt long). What arrived by then is used; the rest keeps the rule punctuation.
pub const BUDGET: Duration = Duration::from_millis(2500);

/// The local-AI punctuation of a finished transcript (2026-12-13, step 2): the rules
/// first; the model rewrites only stretches still without any mark (where it reads the
/// words best), and the rules run again; then the model judges which commas after a plain
/// ending end a sentence. Runs once after the recording, so recognition while speaking
/// never waits for it. Any failure keeps the text as it was.
///
/// Since 2026-12-14 all the stretches go in one request, read as it is written: each
/// request first reads the instructions (about 0.7 s on a GTX 1660 Ti), so one request a
/// stretch cost a second each. By `budget` (from the start) the stretches the answer
/// reached are used and the rest keep the rules. `abandoned` (Esc) stops the model at once.
/// The counts are per stretch.
pub fn punctuate(
    endpoint: &str,
    model: &str,
    text: &str,
    min_run: usize,
    budget: Duration,
    abandoned: &dyn Fn() -> bool,
) -> (String, PunctuationCalls, PunctuationSteps) {
    let mut steps = PunctuationSteps::default();
    let marks = |text: &str, mark: char| text.chars().filter(|&c| c == mark).count() as i32;
    let started = Instant::now();
    let deadline = started + budget;
    let mut text = crate::text::postprocess::punctuate(text).text;
    let chars: Vec<char> = text.chars().collect();
    // Within what an answer can be lined up with (MAX_ALIGN_CHARS), in order. A stretch
    // too long to fit is left to the rules, not the shorter ones after it (review
    // 2026-12-17, A5-02).
    let mut total = 0;
    let runs: Vec<Range<usize>> = unmarked_runs(&chars, min_run)
        .into_iter()
        .filter(|run| {
            let with_break = total + run.len() + 1;
            let fits = with_break <= MAX_ALIGN_CHARS;
            if fits {
                total = with_break;
            }
            fits
        })
        .collect();
    // Ollama is not there, or refused the model: the judging is not asked either.
    let mut unusable = false;
    if !runs.is_empty() {
        let mut step = PunctuationStep::default();
        let originals: Vec<String> = runs
            .iter()
            .map(|run| chars[run.clone()].iter().collect())
            .collect();
        let answers = fill_runs(
            endpoint,
            model,
            &originals,
            deadline,
            abandoned,
            &mut step.load_ms,
        );
        let mut rewritten = String::with_capacity(text.len() + 32);
        let mut done = 0;
        for ((run, original), answer) in runs.iter().zip(&originals).zip(&answers) {
            rewritten.extend(&chars[done..run.start]);
            step.calls.note(Some(answer));
            unusable |= matches!(
                answer,
                Err(OllamaError::Unreachable | OllamaError::Rejected)
            );
            rewritten.push_str(answer.as_deref().unwrap_or(original));
            done = run.end;
        }
        rewritten.extend(&chars[done..]);
        let filled = crate::text::postprocess::punctuate(&rewritten).text;
        step.commas = marks(&filled, '、') - marks(&text, '、');
        step.stops = marks(&filled, '。') - marks(&text, '。');
        text = filled;
        step.ms = started.elapsed().as_millis() as u64;
        steps.fill = Some(step);
    }
    let chars: Vec<char> = text.chars().collect();
    let left = deadline.saturating_duration_since(Instant::now());
    let candidates = candidates_in(&chars).len();
    if !unusable && !abandoned() && candidates > 0 {
        let judging = Instant::now();
        let mut step = PunctuationStep::default();
        if left >= judge_time(chars.len(), candidates) {
            let answer = judge_sentence_ends(
                endpoint,
                model,
                &text,
                deadline,
                abandoned,
                &mut step.load_ms,
            );
            step.calls.note(Some(&answer));
            if let Ok(answer) = answer {
                step.commas = marks(&answer, '、') - marks(&text, '、');
                step.stops = marks(&answer, '。') - marks(&text, '。');
                text = answer;
            }
        } else {
            // Too little time left for an answer used only whole: not sent, counted apart.
            step.calls.skipped += 1;
        }
        step.ms = judging.elapsed().as_millis() as u64;
        steps.judge = Some(step);
    }
    let mut calls = PunctuationCalls::default();
    for step in [steps.fill, steps.judge].into_iter().flatten() {
        calls.add(step.calls);
    }
    (text, calls, steps)
}

/// Ask the model to punctuate all `runs` (texts without marks) in one request, one line
/// each, read until `deadline`. For each run: its text with the model's marks, or why not
/// (Timeout: the answer had not reached it).
fn fill_runs(
    endpoint: &str,
    model: &str,
    runs: &[String],
    deadline: Instant,
    abandoned: &dyn Fn() -> bool,
    load_ms: &mut Option<u64>,
) -> Vec<Result<String, OllamaError>> {
    let fail = |error: OllamaError| runs.iter().map(|_| Err(error)).collect();
    let joined = runs.join("\n");
    let request = Request {
        model,
        system: PROMPT,
        user: &joined,
        // The answer is the same text plus marks.
        kind: Kind::Exact {
            max_tokens: joined.chars().count() * 2 + 32,
            format: None,
        },
    };
    match ollama::ask_until(endpoint, &request, deadline, abandoned) {
        Ok(answer) => {
            *load_ms = answer.load_ms;
            if abandoned() {
                return fail(OllamaError::Timeout);
            }
            place_lines(runs, &answer.content, answer.done)
        }
        Err(error) => fail(error),
    }
}
