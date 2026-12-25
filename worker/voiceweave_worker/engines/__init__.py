"""The recognizers: Whisper (`whisper`) and NVIDIA Parakeet (`parakeet`).

`server` uses both the same way (`Engine`). The recognition libraries are imported only when
a model is loaded, so the worker answers at once and an unused library is never needed.
"""
from __future__ import annotations

from pathlib import Path
from typing import Protocol

from voiceweave_worker.hints import Hints
from voiceweave_worker.protocol import Refused


class Engine(Protocol):
    # Fields of the answer to "prepare": where and how it runs.
    about: dict[str, object]
    # It takes English recordings itself; the others need the English model next to them.
    hears_english: bool

    def transcribe(self, audio, hints: Hints, *, beam_size: int, fast: bool) -> dict:
        """The whole Japanese recording: the fields of the "result" answer."""

    def transcribe_english(self, audio) -> dict:
        """The whole recording in English."""

    def stream_step(self, audio, hints: Hints) -> dict:
        """The part up to the last finished pause: the fields of "stream_result"."""


def folder_of(header: dict) -> Path:
    return Path(header["model_dir"])


def model_folder(name: str, header: dict) -> Path:
    """The requested folder, when it holds every file `name` needs."""
    folder = folder_of(header)
    if name == "whisper":
        complete = (folder / "model.bin").is_file()
    else:
        from voiceweave_worker.engines import parakeet

        if name not in parakeet.ENGINES:
            raise ValueError("engine")
        complete = parakeet.files_present(name, folder)
    if not folder.is_absolute() or not complete:
        raise Refused("MODEL_MISSING")
    return folder


def load(header: dict) -> Engine:
    """Loads the requested model and runs it once, so that a failure shows now."""
    name = header.get("engine", "whisper")
    folder = model_folder(name, header)
    if name != "whisper":
        engine = load_parakeet(name, folder, header)
    else:
        from voiceweave_worker.engines import whisper

        engine = whisper.load(folder, device=header.get("device", "cpu"), cuda_dir=header.get("cuda_dir"),
                              compute_type=header.get("compute_type", "int8"),
                              threads=header.get("cpu_threads", 4))
    _load_voice_detector()
    return engine


def load_parakeet(name: str, folder: Path, header: dict) -> Engine:
    from voiceweave_worker.engines import parakeet

    engine = parakeet.load(name, folder, threads=header.get("cpu_threads", 4))
    engine.warm_up()
    return engine


def _load_voice_detector() -> None:
    """The voice detector otherwise loads on the first real recording (~3 s on this PC);
    a failure only costs that later delay. Both engines use it: to find pauses while
    speaking, and to leave out silence."""
    try:
        import numpy as np
        from faster_whisper.vad import get_speech_timestamps

        get_speech_timestamps(np.zeros(16_000, dtype=np.float32))
    except Exception:
        pass
