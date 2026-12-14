"""Scores the app's punctuation on long synthetic dictation (scripts/eval/punct_long_ja.json).

Usage: python scripts/eval/punct-long.py --exe <punctuation_eval.exe> [--model app:gemma3:4b]
       [--set dev|test|casual|casual-test|all] [--budget-ms 2500] [--out result.json]

--model picks the method (review 2026-12-14, C4-11):
  app:<model>    what the app does (polish::punctuate_with_model once after the recording,
                 within the app's time limit unless --budget-ms is given)
  judge:<model>  rules, then only the sentence-end judging (2026-12-13 trial)
  <model>        the per-stretch AI of 0.3.23 and before (60 s limit; not the app any more)
Times: ai_ms/rec and ai_ms/max are per recording (what the user waits for); ai_ms/call
divides by the stretches asked. ai counts used/asked stretches, late the ones the time
limit cut.

Conditions, made from each reference passage:
  none    every 、/。 removed (fast speech, one recognized stretch)
  comma   each 。 inside turned into 、 (a recognizer that only wrote commas)
  stream  split at marks into stretches of about 35+ characters, marks removed except a 、
          where a stretch ends (recognition while speaking writes a pause there); differs
          from "none" only by those commas
  space   each 。 written as a space, 、 kept (a recognizer that writes pauses as spaces)
  spaces  every mark written as a space
  long-*  the same conditions on three passages joined (paragraph breaks)
Each condition runs with the rules only, and with the local model when --model is given.
Reported per pipeline: F1 of 。 positions, of 、 positions, of any mark, the longest
sentence (characters between 。), paragraph breaks, whether characters ever changed, and
first。: the share of passages whose first sentence got its 。 (openings are short).
The texts are synthetic; nothing personal is read or written.
"""
from __future__ import annotations

import argparse
import json
import subprocess
from pathlib import Path

MARKS = "、。"
STREAM_MIN = 35


def bare(text: str) -> tuple[str, dict[int, str]]:
    chars, marks = [], {}
    for c in text:
        if c in MARKS:
            if chars:
                marks[len(chars)] = c
        elif not c.isspace():
            chars.append(c)
    # The final mark is always added; count only marks inside the text.
    return "".join(chars), {p: m for p, m in marks.items() if p < len(chars)}


def conditions(reference: str) -> dict[str, list[str]]:
    body = reference[:-1] if reference.endswith("。") else reference
    out = {
        "none": [body.replace("、", "").replace("。", "")],
        "comma": [body.replace("。", "、")],
        "space": [body.replace("。", " ")],
        "spaces": [body.replace("。", " ").replace("、", " ")],
    }
    parts, current = [], ""
    for c in body:
        if c in MARKS:
            if len(current) >= STREAM_MIN:
                parts.append(current)
                current = ""
        else:
            current += c
    if current:
        parts.append(current)
    out["stream"] = [part + "、" for part in parts[:-1]] + parts[-1:]
    return out


def f1(hit: int, hyp: int, ref: int) -> float:
    p = hit / hyp if hyp else 0.0
    r = hit / ref if ref else 0.0
    return round(2 * p * r / (p + r), 3) if p + r else 0.0


def longest_sentence(text: str) -> int:
    longest = current = 0
    for c in text:
        if c in "。？！\n":
            current = 0
        elif not c.isspace():
            current += 1
            longest = max(longest, current)
    return longest


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", type=Path, required=True)
    parser.add_argument("--model")
    parser.add_argument("--set", default="dev", choices=["dev", "test", "casual", "casual-test", "all"])
    parser.add_argument("--out", type=Path)
    parser.add_argument("--budget-ms", type=int, help="app: mode only; default: the app's")
    args = parser.parse_args()
    data = json.loads(Path(__file__).with_name("punct_long_ja.json").read_text(encoding="utf-8"))
    passages = [p for p in data["passages"] if args.set == "all" or p["set"] == args.set]
    jobs = []
    # Long dictation: three passages spoken in one go, to see paragraphs.
    for first in range(0, len(passages) - 2, 3):
        group = passages[first:first + 3]
        reference = "".join(p["text"] for p in group)
        for condition, parts in conditions(reference).items():
            for model in [None] + ([args.model] if args.model else []):
                jobs.append({"id": "+".join(p["id"] for p in group), "condition": f"long-{condition}",
                             "model": model, "parts": parts, "reference": reference})
    for passage in passages:
        for condition, parts in conditions(passage["text"]).items():
            for model in [None] + ([args.model] if args.model else []):
                jobs.append({"id": passage["id"], "condition": condition, "model": model,
                             "parts": parts, "reference": passage["text"]})
    extra = {"budget_ms": args.budget_ms} if args.budget_ms else {}
    stdin = "".join(json.dumps({"parts": j["parts"], "model": j["model"], **extra}, ensure_ascii=False) + "\n" for j in jobs)
    result = subprocess.run([str(args.exe)], input=stdin.encode("utf-8"), capture_output=True, check=True)
    lines = result.stdout.decode("utf-8").splitlines()
    assert len(lines) == len(jobs), (len(lines), len(jobs))
    rows, summary = [], {}
    for job, line in zip(jobs, lines):
        answer = json.loads(line)
        ref_chars, ref_marks = bare(job["reference"])
        hyp_chars, hyp_marks = bare(answer["text"])
        row = {**job, **answer, "changed": hyp_chars != ref_chars}
        rows.append(row)
        key = f"{job['condition']}/{job['model'] or 'rules'}"
        s = summary.setdefault(key, {"n": 0, "changed": 0, "breaks": 0, "longest": 0, "ai_ms": 0, "asked": 0,
                                     "accepted": 0, "first_ref": 0, "first_hit": 0, **{f"{k}_{m}": 0 for k in ("ref", "hyp", "hit") for m in ("。", "、", "any")}})
        s["n"] += 1
        s["changed"] += row["changed"]
        s["breaks"] += answer["breaks"]
        s["longest"] = max(s["longest"], longest_sentence(answer["text"]))
        s["ai_ms"] += answer["ai_ms"]
        s["ai_max"] = max(s.get("ai_max", 0), answer["ai_ms"])
        s["asked"] += answer["asked"]
        s["accepted"] += answer["accepted"]
        s["late"] = s.get("late", 0) + answer.get("late", 0)
        for m in ("。", "、"):
            ref = {p for p, x in ref_marks.items() if x == m}
            hyp = {p for p, x in hyp_marks.items() if x == m}
            s[f"ref_{m}"] += len(ref)
            s[f"hyp_{m}"] += len(hyp)
            s[f"hit_{m}"] += len(ref & hyp)
        stops = sorted(p for p, x in ref_marks.items() if x == "。")
        if stops:
            s["first_ref"] += 1
            s["first_hit"] += hyp_marks.get(stops[0]) == "。"
        s["ref_any"] += len(ref_marks)
        s["hyp_any"] += len(hyp_marks)
        s["hit_any"] += len(set(ref_marks) & set(hyp_marks))
    table = {}
    for key, s in summary.items():
        table[key] = {
            "F1。": f1(s["hit_。"], s["hyp_。"], s["ref_。"]),
            "P。": round(s["hit_。"] / s["hyp_。"], 3) if s["hyp_。"] else 0.0,
            "R。": round(s["hit_。"] / s["ref_。"], 3) if s["ref_。"] else 0.0,
            "F1、": f1(s["hit_、"], s["hyp_、"], s["ref_、"]),
            "F1any": f1(s["hit_any"], s["hyp_any"], s["ref_any"]),
            "first。": round(s["first_hit"] / s["first_ref"], 2) if s["first_ref"] else "-",
            "longest": s["longest"],
            "breaks/n": round(s["breaks"] / s["n"], 2),
            "changed": s["changed"],
            "ai": f"{s['accepted']}/{s['asked']}" if s["asked"] else "-",
            "late": s.get("late", 0),
            "ai_ms/call": round(s["ai_ms"] / s["asked"]) if s["asked"] else 0,
            # Per recording: what the user waits for (review 2026-12-14, C4-11).
            "ai_ms/rec": round(s["ai_ms"] / s["n"]) if s["asked"] else 0,
            "ai_ms/max": s["ai_max"],
        }
    for key in sorted(table):
        print(key.ljust(24), json.dumps(table[key], ensure_ascii=False))
    if args.out:
        args.out.write_text(json.dumps({"table": table, "rows": rows}, ensure_ascii=False, indent=1), encoding="utf-8")


if __name__ == "__main__":
    main()
