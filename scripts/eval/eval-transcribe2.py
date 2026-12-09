"""Cohere Transcribe 2.0 / Nano on the evaluation sentences, scored like eval-asr.py.

Runs in its own environment (Python 3.11+, PyTorch and transformers from its main branch),
not the app's worker, for example:
  py -3.12 -m venv G:\\...\\transcribe-eval\\.venv
  .venv\\Scripts\\python -m pip install torch --index-url https://download.pytorch.org/whl/cu128
  .venv\\Scripts\\python -m pip install "transformers[torch,audio] @ git+https://github.com/huggingface/transformers"
  .venv\\Scripts\\python scripts/eval/eval-transcribe2.py --audio-dir DIR \
      --model CohereLabs/cohere-transcribe-2.0 [--model CohereLabs/cohere-transcribe-2.0-nano] \
      [--mode clean,verbatim] [--dtype float16] [--out FILE.json]

Audio: scripts/eval/make-asr-audio.ps1 (synthetic). Same metrics as eval-asr.py: CER after
removing punctuation (numbers in digits, equal spellings settled) and 、/。 positions.
Time: per file, from audio to text on this PC (warm-up excluded). Prints only aggregates;
the JSON output holds per-file texts: keep it outside the repository.
"""
from __future__ import annotations

import argparse
import importlib.util
import json
import statistics
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("eval_asr", HERE / "eval-asr.py")
eval_asr = importlib.util.module_from_spec(spec)
spec.loader.exec_module(eval_asr)


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--audio-dir", type=Path, required=True)
    parser.add_argument("--model", action="append", required=True)
    parser.add_argument("--mode", default="clean")
    parser.add_argument("--dtype", default="float16")
    parser.add_argument("--device", default="cuda")
    parser.add_argument("--conditions", default="normal,fast,nopause")
    parser.add_argument("--tsv", default="asr_eval_ja.tsv")
    parser.add_argument("--out", type=Path)
    args = parser.parse_args()

    import torch
    from transformers import AutoModelForSpeechSeq2Seq, AutoProcessor

    references = {}
    for line in (HERE / args.tsv).read_text(encoding="utf-8").splitlines():
        if line.strip():
            sentence_id, text = line.split("\t")[:2]
            references[sentence_id] = text
    conditions = args.conditions.split(",")
    files = [(condition, sentence_id, args.audio_dir / f"{condition}_{sentence_id}.wav")
             for condition in conditions for sentence_id in references]
    files = [entry for entry in files if entry[2].exists()]
    audio = {path: eval_asr.load(path) for _, _, path in files}
    dtype = getattr(torch, args.dtype)
    results = []
    for name in args.model:
        loaded = time.perf_counter()
        processor = AutoProcessor.from_pretrained(name)
        model = AutoModelForSpeechSeq2Seq.from_pretrained(name, torch_dtype=dtype).to(args.device).eval()
        load_s = time.perf_counter() - loaded

        def recognize(samples, mode: str) -> tuple[str, float]:
            started = time.perf_counter()
            inputs = processor.apply_transcription_request(
                samples, language="ja", transcript_mode=mode, sampling_rate=16000)
            inputs = inputs.to(args.device, dtype=dtype)
            with torch.inference_mode():
                output = model.generate(**inputs, max_new_tokens=448)
            text = processor.batch_decode(output, skip_special_tokens=True)[0]
            if args.device == "cuda":
                torch.cuda.synchronize()
            return text.strip(), time.perf_counter() - started

        recognize(audio[files[0][2]], args.mode.split(",")[0])  # warm-up, not timed
        peak_mb = None
        for mode in args.mode.split(","):
            if args.device == "cuda":
                torch.cuda.reset_peak_memory_stats()
            rows = []
            for condition, sentence_id, path in files:
                text, seconds = recognize(audio[path], mode)
                reference = references[sentence_id]
                ref_chars, _ = eval_asr.strip_with_marks(reference)
                rows.append({
                    "condition": condition, "id": sentence_id, "raw": text, "seconds": round(seconds, 3),
                    "ref_len": len(eval_asr.normalize_style(ref_chars)),
                    "raw_errors": eval_asr.edit_distance(
                        eval_asr.normalize_style(eval_asr.strip_with_marks(text)[0]),
                        eval_asr.normalize_style(ref_chars)),
                    "raw_punct": eval_asr.punctuation_counts(reference, text),
                })
            if args.device == "cuda":
                peak_mb = round(torch.cuda.max_memory_allocated() / 2**20)
            per_condition = {}
            for condition in conditions:
                subset = [row for row in rows if row["condition"] == condition]
                if subset:
                    times = sorted(row["seconds"] for row in subset)
                    per_condition[condition] = {"model": eval_asr.summarize(subset, "raw"),
                                                "median_s": round(statistics.median(times), 3),
                                                "max_s": times[-1]}
            summary = {"model": name, "mode": mode, "dtype": args.dtype, "device": args.device,
                       "load_s": round(load_s, 1), "peak_gpu_mb": peak_mb,
                       "all": eval_asr.summarize(rows, "raw"), "conditions": per_condition}
            print(json.dumps(summary, ensure_ascii=False), flush=True)
            results.append({**summary, "rows": rows})
        del model
        if args.device == "cuda":
            torch.cuda.empty_cache()
    if args.out:
        args.out.write_text(json.dumps(results, ensure_ascii=False, indent=1), encoding="utf-8")


if __name__ == "__main__":
    main()
