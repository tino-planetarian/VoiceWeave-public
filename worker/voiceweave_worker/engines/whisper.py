"""Whisper, run with faster-whisper on the GPU or the CPU.

A recording goes through the fast path first (`short_window`), then, on any doubt, through
the full one. A second pass follows in two cases: with the terms of a topic the text names
(`topics`), and without the earlier text when words of it came back (`echo`). Stock words at
the end are checked against the audio (`replies`).
"""
from __future__ import annotations

import os
import time
from dataclasses import dataclass, field
from pathlib import Path

from voiceweave_worker import replies
from voiceweave_worker.echo import may_echo, replaces
from voiceweave_worker.hints import Hints
from voiceweave_worker.short_window import Heard, transcribe_short_window
from voiceweave_worker.streaming import find_cut
from voiceweave_worker.timing import milliseconds_since, transcribe_measured

CUDA_LIBRARIES = ("cublas64_12.dll", "cublasLt64_12.dll")
# The style example for English recordings (the English shortcut). Without a punctuated
# example Whisper wrote English in lower case with no marks at all (turbo, 2026-10-29); with
# one it writes both.
ENGLISH_PROMPT = "Hello, welcome. This is a clear, well-punctuated English transcript."


@dataclass
class Pass:
    """One recognition of the whole recording."""
    text: str
    language: str
    # "short", "short_fallback" (the fast path was in doubt) or "full".
    path: str
    timings: dict[str, int]
    # Why the fast path was in doubt, as one fixed word.
    doubt: dict[str, str] = field(default_factory=dict)
    # The encoded audio, from the fast path only.
    heard: Heard | None = None


class WhisperEngine:
    hears_english = True

    def __init__(self, model, device: str, compute_type: str):
        self._model = model
        self.about = {"device": device, "compute_type": compute_type}

    def warm_up(self) -> None:
        # The voice detector would skip all-zero audio. Disable it only for this readiness
        # check so encoder/decoder failures occur before announcing Ready.
        # Any synthetic recognition output is discarded, never delivered.
        import numpy as np

        segments, _ = self._model.transcribe(
            np.zeros(16_000, dtype=np.float32),
            language="ja",
            task="transcribe",
            beam_size=1,
            temperature=0,
            condition_on_previous_text=False,
            vad_filter=False,
            word_timestamps=False,
            max_new_tokens=1,
        )
        for _ in segments:
            pass

    def transcribe(self, audio, hints: Hints, *, beam_size: int, fast: bool) -> dict:
        def recognize(prompt: str | None) -> Pass:
            return self._recognize(audio, prompt, beam_size, fast)

        started = time.perf_counter()
        best = recognize(hints.prompt())
        timings, echo = best.timings, {}
        # A second pass with the topic's terms when the text names a topic. The parts of two
        # passes no longer add up, so only the total is reported from here on.
        terms = hints.topic_terms(best.text)
        if terms:
            again = recognize(hints.prompt(terms))
            if again.text.strip():
                best, timings = again, {"elapsed_ms": milliseconds_since(started)}
            else:
                terms = []
        # Words copied from the context instead of heard: once more without it.
        if hints.context and best.text and may_echo(best.text, hints.context):
            again = recognize(hints.without_context())
            if replaces(best.text, again.text, hints.context):
                best, echo = again, {"echo": "replaced"}
            else:
                echo = {"echo": "kept"}
            timings = {"elapsed_ms": milliseconds_since(started)}
        text, tail = replies.check(self._model, audio, best.text, best.heard)
        if tail:
            timings = {"elapsed_ms": milliseconds_since(started)}
        return {"raw_text": text, "language": best.language, "recognition_path": best.path,
                "topic_terms": len(terms), "replies": tail, **best.doubt, **echo, **timings}

    def _recognize(self, audio, prompt: str | None, beam_size: int, fast: bool) -> Pass:
        started = time.perf_counter()
        if not fast:
            text, info, timings = transcribe_measured(
                self._model, audio, beam_size=beam_size, initial_prompt=prompt)
            return Pass(text, info.language, "full", timings)
        try:
            text, details = transcribe_short_window(
                self._model, audio, beam_size=beam_size, initial_prompt=prompt)
        except Exception:
            # Any doubt about the fast path means the full path decides.
            text, details = None, {"reject": "exception"}
        if text is not None:
            return Pass(text, "ja", "short", {
                "elapsed_ms": milliseconds_since(started),
                "frontend_ms": details["prepare_ms"],
                "decode_ms": details["generate_ms"],
            }, heard=details.get("heard"))
        text, info, _ = transcribe_measured(
            self._model, audio, beam_size=beam_size, initial_prompt=prompt)
        # The total includes the abandoned fast attempt; the full path's parts would no
        # longer add up to it, so report the total only.
        return Pass(text, info.language, "short_fallback", {"elapsed_ms": milliseconds_since(started)},
                    {"fallback_reason": details.get("reject", "exception")})

    def transcribe_english(self, audio) -> dict:
        # Whisper is multilingual, so it listens in English itself.
        started = time.perf_counter()
        segments, _ = self._model.transcribe(
            audio, language="en", task="transcribe", beam_size=1, temperature=0,
            condition_on_previous_text=False, vad_filter=True, initial_prompt=ENGLISH_PROMPT)
        text = "".join(segment.text for segment in segments).strip()
        return {"raw_text": text, "language": "en", "recognition_path": "full", "topic_terms": 0,
                "elapsed_ms": milliseconds_since(started)}

    def stream_step(self, audio, hints: Hints) -> dict:
        started = time.perf_counter()
        cut = find_cut(audio)
        text, reject, terms, echo, tail = "", None, [], None, None
        if cut is not None:
            part = audio[:cut]
            text, reject, heard = recognize_part(self._model, part, hints.prompt())
            # A second pass with the topic's terms when the part names a topic.
            terms = hints.topic_terms(text)
            if terms:
                again, doubt, _ = recognize_part(self._model, part, hints.prompt(terms))
                if doubt is None and again:
                    text = again
                else:
                    terms = []
            # Words copied from the context instead of heard: once more without it.
            if hints.context and text and may_echo(text, hints.context):
                again, doubt, _ = recognize_part(self._model, part, hints.without_context())
                if doubt is not None:
                    # In doubt without the context too: the app has this part recognized the
                    # careful way ("transcribe", which checks as well).
                    text, reject = again, doubt
                elif replaces(text, again, hints.context):
                    text, echo = again, "replaced"
                else:
                    echo = "kept"
            if reject is None:
                text, tail = replies.check(self._model, part, text, heard)
        return {"cut": cut, "text": text, "reject": reject, "topic_terms": len(terms), "echo": echo,
                "replies": tail,
                "elapsed_ms": milliseconds_since(started)}


def recognize_part(model, part, prompt: str | None) -> tuple[str, str | None, Heard | None]:
    """(text, reject, the encoded audio) of a part spoken so far, by the fast path only. reject:
    a fixed code when the part could not be trusted (the app then falls back to the whole
    recording)."""
    try:
        text, details = transcribe_short_window(model, part, beam_size=1, initial_prompt=prompt)
    except Exception:
        return "", "exception", None
    if text is not None:
        return text.strip(), None, details.get("heard")
    reject = details.get("reject", "exception")
    # A part with no speech (only breath or noise) is simply empty.
    return "", None if reject == "no_speech" else reject, None


def load(folder: Path, *, device: str, cuda_dir: object, compute_type: str, threads: int) -> WhisperEngine:
    if device not in ("cpu", "cuda"):
        raise ValueError("device")
    if device == "cuda":
        _enable_cuda_libraries(cuda_dir)
    from faster_whisper import WhisperModel

    model = WhisperModel(
        str(folder),
        device=device,
        compute_type=compute_type,
        cpu_threads=threads,
        local_files_only=True,
    )
    engine = WhisperEngine(model, device, compute_type)
    engine.warm_up()
    return engine


def _enable_cuda_libraries(directory: object) -> None:
    """Make only the caller-named CUDA runtime directory loadable, if it is complete."""
    path = Path(directory) if isinstance(directory, str) else None
    if path is None or not path.is_absolute():
        raise ValueError("cuda_dir")
    if not all((path / name).is_file() for name in CUDA_LIBRARIES):
        raise OSError("cuda libraries missing")
    os.add_dll_directory(str(path))
    os.environ["PATH"] = str(path) + os.pathsep + os.environ.get("PATH", "")
