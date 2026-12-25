"""The requests and their answers, with the recognizers replaced by a stand-in."""
import io

import numpy as np
import pytest

from voiceweave_worker import engines, server
from voiceweave_worker.protocol import read_frame, write_frame


class Stand:
    """Says which engine answered, or fails as told."""

    def __init__(self, name, failure=None):
        self.name = name
        self.about = {"device": "cpu", "compute_type": "int8"}
        self.failure = failure
        self.hears_english = name == "whisper"

    def transcribe(self, audio, hints, *, beam_size, fast):
        if self.failure:
            raise self.failure
        return {"raw_text": f"{self.name}/{hints.words}/{hints.context}/{beam_size}/{fast}"}

    def transcribe_english(self, audio):
        return {"raw_text": f"{self.name}/en"}

    def stream_step(self, audio, hints):
        return {"cut": len(audio), "text": self.name}


@pytest.fixture
def ask(monkeypatch):
    monkeypatch.setattr(server, "_keep_resident", lambda: 5 * 1024 * 1024)

    def ask(*requests, main=Stand("whisper"), english=Stand("parakeet-en")):
        monkeypatch.setattr(engines, "load", lambda _header: main)
        monkeypatch.setattr(engines, "model_folder", lambda _name, header: engines.folder_of(header))

        def load_english(*_args):
            if isinstance(english, Exception):
                raise english
            return english

        monkeypatch.setattr(engines, "load_parakeet", load_english)
        source, answers = io.BytesIO(), io.BytesIO()
        for number, (header, payload) in enumerate(requests):
            write_frame(source, {"request_id": f"r{number}", **header}, payload)
        source.seek(0)
        assert server.Server(source, answers).serve() == 0
        answers.seek(0)
        found = []
        while (frame := read_frame(answers)) is not None:
            found.append(frame[0])
        assert [answer["request_id"] for answer in found] == [f"r{n}" for n in range(len(requests))]
        return found

    return ask


def speech(kind="transcribe", samples=1600, **fields):
    audio = np.zeros(samples, dtype="<f4").tobytes()
    return {"kind": kind, "sample_rate": 16_000, "channels": 1, "sample_count": samples, **fields}, audio


PREPARE = ({"kind": "prepare", "model_dir": "C:/model"}, b"")
PREPARE_ENGLISH = ({"kind": "prepare_english", "model_dir": "C:/english"}, b"")


def test_a_recording_goes_to_the_main_engine_with_its_hints(ask):
    ready, result, part = ask(
        PREPARE,
        speech(dictionary_hints=["甲", "乙"], context="前の話", beam_size=5, session_id="s"),
        speech("stream_step"))
    assert ready["kind"] == "ready" and ready["resident_mb"] == 5 and ready["device"] == "cpu"
    assert result["kind"] == "result" and result["session_id"] == "s"
    assert result["raw_text"] == "whisper/甲、乙/前の話/5/True"
    assert part["kind"] == "stream_result" and part["text"] == "whisper"


def test_english_uses_the_english_engine_when_there_is_one(ask):
    english = speech(language="en")
    assert ask(PREPARE, english)[1]["raw_text"] == "whisper/en"
    assert ask(PREPARE, PREPARE_ENGLISH, english)[2]["raw_text"] == "parakeet-en/en"
    # Parakeet as the main engine never takes English itself, whichever model it is.
    for main in ("parakeet-ja", "parakeet-en"):
        refused = ask(PREPARE, english, speech(), main=Stand(main))
        assert refused[1]["code"] == "MODEL_NOT_READY"
        # Not being able to is no failure: the main engine still answers.
        assert refused[2]["raw_text"].startswith(f"{main}/")


def test_a_broken_english_engine_leaves_the_main_one(ask):
    answers = ask(PREPARE, PREPARE_ENGLISH, speech(), english=RuntimeError("synthetic"))
    assert answers[1]["code"] == "WORKER_OPERATION_FAILED"
    assert answers[2]["kind"] == "result"


def test_an_unexpected_failure_drops_the_engine_and_never_says_why(ask):
    answers = ask(PREPARE, speech(), speech(), main=Stand("whisper", RuntimeError("private words")))
    assert answers[1] == {**answers[1], "kind": "error", "code": "WORKER_OPERATION_FAILED"}
    assert "private words" not in str(answers)
    assert answers[2]["code"] == "MODEL_NOT_READY"


def test_audio_that_is_not_as_announced_is_refused(ask):
    header, audio = speech()
    loud = np.full(1600, 2.0, dtype="<f4").tobytes()
    answers = ask(
        PREPARE,
        ({**header, "sample_rate": 8000}, audio),
        ({**header, "sample_count": 1599}, audio),
        (header, loud),
        ({**header, "kind": "stream_step", "sample_rate": 8000}, audio),
        ({"kind": "unknown"}, b""))
    assert [answer.get("code") for answer in answers[1:]] == [
        "INVALID_AUDIO_FORMAT", "INVALID_AUDIO_LENGTH", "INVALID_AUDIO_VALUES", "INVALID_AUDIO_LENGTH",
        "UNKNOWN_COMMAND"]
