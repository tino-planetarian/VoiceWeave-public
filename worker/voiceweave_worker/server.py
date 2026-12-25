"""The requests of the app, answered one at a time in their order.

A request the app may expect to fail is answered with a fixed code (`Refused`). After an
unexpected failure the main model is dropped: the app decides whether to start again, for
example on the CPU. No text, audio or path of the user is ever written anywhere but into
the answer.
"""
from __future__ import annotations

from typing import BinaryIO

from voiceweave_worker import __version__, engines
from voiceweave_worker.hints import Hints
from voiceweave_worker.protocol import ProtocolError, Refused, read_frame, write_frame

SAMPLE_RATE = 16_000
UNEXPECTED = (ImportError, OSError, RuntimeError, ValueError, TypeError, KeyError)


class Server:
    def __init__(self, requests: BinaryIO, answers: BinaryIO):
        self._requests = requests
        self._answers = answers
        self._engine: engines.Engine | None = None
        # The English recognizer (Parakeet English), loaded next to the main one when the
        # English shortcut is on; used only by requests that say language "en".
        self._english: engines.Engine | None = None
        self._handlers = {
            "prepare": self._prepare,
            "prepare_english": self._prepare_english,
            "stream_step": self._stream_step,
            "transcribe": self._transcribe,
        }

    def _send(self, kind: str, request_id: str | None, **fields: object) -> None:
        write_frame(self._answers, {"kind": kind, "request_id": request_id, **fields})

    def hello(self) -> None:
        self._send("hello", None, worker_version=__version__)

    def serve(self) -> int:
        """Until the app closes the pipe or says shutdown (0), or the stream can no longer
        be trusted (2)."""
        while True:
            try:
                frame = read_frame(self._requests)
            except ProtocolError:
                # Never print payload or raw text.
                return 2
            if frame is None:
                return 0
            header, payload = frame
            request_id = header["request_id"]
            if request_id is None:
                return 2
            if header["kind"] == "shutdown":
                self._send("bye", request_id)
                return 0
            try:
                handler = self._handlers.get(header["kind"])
                if handler is None:
                    raise Refused("UNKNOWN_COMMAND")
                handler(request_id, header, payload)
            except Refused as refused:
                self._send("error", request_id, code=refused.code)
            except UNEXPECTED:
                self._engine = None
                self._send("error", request_id, code="WORKER_OPERATION_FAILED")

    def _prepare(self, request_id: str, header: dict, payload: bytes) -> None:
        _no_payload(payload)
        self._engine = engines.load(header)
        self._ready(request_id, header, self._engine)

    def _prepare_english(self, request_id: str, header: dict, payload: bytes) -> None:
        _no_payload(payload)
        folder = engines.model_folder("nemo_transducer", header)
        try:
            self._english = engines.load_parakeet("nemo_transducer", folder, header)
        except UNEXPECTED:
            # The English recognizer is optional: only it is given up. The main model stays
            # loaded (`serve` would drop it).
            self._english = None
            raise Refused("WORKER_OPERATION_FAILED") from None
        self._ready(request_id, header, self._english)

    def _ready(self, request_id: str, header: dict, engine: engines.Engine) -> None:
        # Stay in memory when other programs crowd the PC (best effort: a failure here must
        # never stop the recognizer from being ready).
        resident = _keep_resident()
        self._send("ready", request_id, model_dir=str(engines.folder_of(header)),
                   resident_mb=None if resident is None else resident // (1024 * 1024),
                   **engine.about)

    def _stream_step(self, request_id: str, header: dict, payload: bytes) -> None:
        """Recognition while the user is still speaking (see `streaming`)."""
        engine = self._ready_engine()
        if header.get("sample_rate") != SAMPLE_RATE:
            raise Refused("INVALID_AUDIO_LENGTH")
        audio = _audio(header, payload)
        fields = engine.stream_step(audio, Hints.of(header))
        self._send("stream_result", request_id, session_id=header.get("session_id"), **fields)

    def _transcribe(self, request_id: str, header: dict, payload: bytes) -> None:
        engine = self._ready_engine()
        if header.get("sample_rate") != SAMPLE_RATE or header.get("channels") != 1:
            raise Refused("INVALID_AUDIO_FORMAT")
        audio = _audio(header, payload)
        if header.get("language") == "en":
            # The English shortcut: the whole recording, no hints.
            english = self._english or (engine if engine.hears_english else None)
            if english is None:
                raise Refused("MODEL_NOT_READY")
            fields = english.transcribe_english(audio)
        else:
            fields = engine.transcribe(audio, Hints.of(header), beam_size=header.get("beam_size", 1),
                                       fast=header.get("fast_window", True) is not False)
        self._send("result", request_id, session_id=header.get("session_id"), **fields)
        # Real recognition touches more memory than the readiness check; keep that in memory
        # too (after the reply, so it never delays the text).
        _keep_resident()

    def _ready_engine(self) -> engines.Engine:
        if self._engine is None:
            raise Refused("MODEL_NOT_READY")
        return self._engine


def _no_payload(payload: bytes) -> None:
    if payload:
        raise ValueError("unexpected payload")


def _audio(header: dict, payload: bytes):
    """The recording: 32-bit samples between -1 and 1."""
    count = header.get("sample_count")
    if type(count) is not int or count <= 0 or count * 4 != len(payload):
        raise Refused("INVALID_AUDIO_LENGTH")
    import numpy as np

    audio = np.frombuffer(payload, dtype="<f4")
    if not bool(np.isfinite(audio).all()) or bool((np.abs(audio) > 1).any()):
        raise Refused("INVALID_AUDIO_VALUES")
    return audio


def _keep_resident() -> int | None:
    """Ask Windows to keep the worker in memory; None if that is not possible."""
    try:
        from voiceweave_worker.resident import keep_resident

        return keep_resident()
    except Exception:
        return None
