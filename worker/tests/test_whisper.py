"""Which passes a recording gets, with Whisper itself replaced by scripted answers."""
from types import SimpleNamespace

import numpy as np
import pytest

from voiceweave_worker.engines import whisper
from voiceweave_worker.hints import Hints

AUDIO = np.zeros(16_000 * 5, dtype=np.float32)
EARLIER = "昨日の会議で決まったことを確認します。"


@pytest.fixture
def engine(monkeypatch):
    """`engine(answers...)`: each answer is a text, or a doubt as {"reject": code}. The prompts
    of the fast path are kept in `prompts`."""
    prompts = []

    def make(*answers):
        prompts.clear()
        script = iter(answers)

        def short(_model, _audio, *, beam_size, initial_prompt):
            prompts.append(initial_prompt)
            answer = next(script)
            if isinstance(answer, dict):
                return None, answer
            return answer, {"prepare_ms": 1, "generate_ms": 2}

        monkeypatch.setattr(whisper, "transcribe_short_window", short)
        monkeypatch.setattr(whisper, "transcribe_measured", lambda *_a, **_k: (
            "全体の認識", SimpleNamespace(language="ja"), {"elapsed_ms": 9, "frontend_ms": 4, "decode_ms": 5}))
        monkeypatch.setattr(whisper, "find_cut", lambda _audio: 16_000 * 4)
        return whisper.WhisperEngine(None, "cpu", "int8")

    make.prompts = prompts
    return make


def hints(words="", context="", topics=()):
    return Hints(words, context, [list(topic) for topic in topics])


def whole(engine, hints, fast=True):
    return engine.transcribe(AUDIO, hints, beam_size=1, fast=fast)


def test_a_clear_recording_takes_one_fast_pass(engine):
    result = whole(engine("こんにちは"), hints("甲、乙", "前の話"))
    assert result["raw_text"] == "こんにちは" and result["recognition_path"] == "short"
    assert (result["frontend_ms"], result["decode_ms"], result["topic_terms"]) == (1, 2, 0)
    assert engine.prompts == ["甲、乙、前の話"]


def test_a_doubt_leaves_it_to_the_full_path_and_names_the_doubt(engine):
    result = whole(engine({"reject": "repeat"}), hints())
    assert result["raw_text"] == "全体の認識" and result["recognition_path"] == "short_fallback"
    assert result["fallback_reason"] == "repeat" and "decode_ms" not in result
    result = whole(engine(), hints(), fast=False)
    assert result["recognition_path"] == "full" and result["decode_ms"] == 5 and engine.prompts == []


def test_a_named_topic_gets_a_second_pass_with_its_terms(engine):
    accounting = hints("甲", topics=[["計上", "仕訳"], ["惑星"]])
    result = whole(engine("計上と形状", "計上と仕訳"), accounting)
    assert result["raw_text"] == "計上と仕訳" and result["topic_terms"] == 1
    assert "decode_ms" not in result and engine.prompts == ["甲", "甲、仕訳"]
    # An empty second pass changes nothing.
    result = whole(engine("計上と形状", " "), accounting)
    assert result["raw_text"] == "計上と形状" and result["topic_terms"] == 0


def test_words_of_the_earlier_text_are_checked_without_it(engine):
    earlier = hints("甲", EARLIER)
    result = whole(engine("決まったことを確認します", "はい"), earlier)
    assert result["raw_text"] == "はい" and result["echo"] == "replaced"
    assert engine.prompts == [f"甲、{EARLIER}", "甲"]
    # Said twice for real: heard again without the context, and kept.
    result = whole(engine("決まったことを確認します", "決まったことを確認します"), earlier)
    assert result["raw_text"] == "決まったことを確認します" and result["echo"] == "kept"


def test_a_part_gets_the_same_passes_but_never_the_full_path(engine):
    part = engine("計上と形状", "計上と仕訳").stream_step(AUDIO, hints(topics=[["計上", "仕訳"]]))
    assert (part["cut"], part["text"], part["reject"], part["topic_terms"]) == (64_000, "計上と仕訳", None, 1)
    part = engine("決まったことを確認します", "").stream_step(AUDIO, hints("", EARLIER))
    assert (part["text"], part["echo"]) == ("", "replaced")
    part = engine("決まったことを確認します", {"reject": "repeat"}).stream_step(AUDIO, hints("", EARLIER))
    assert (part["text"], part["reject"], part["echo"]) == ("", "repeat", None)
    part = engine({"reject": "too_dense"}).stream_step(AUDIO, hints())
    assert (part["text"], part["reject"]) == ("", "too_dense")


def test_no_pause_yet_recognizes_nothing(engine, monkeypatch):
    waiting = engine()
    monkeypatch.setattr(whisper, "find_cut", lambda _audio: None)
    part = waiting.stream_step(AUDIO, hints())
    assert (part["cut"], part["text"], part["reject"]) == (None, "", None) and engine.prompts == []


def test_replies_at_the_end_are_checked_against_the_audio(engine, monkeypatch):
    monkeypatch.setattr(whisper.replies, "_spoken", lambda *_a: False)
    result = whole(engine("終わりです。はい。はい。"), hints())
    assert (result["raw_text"], result["replies"]) == ("終わりです。", "removed")
    assert "decode_ms" not in result
    part = engine("続きます。はい。はい。").stream_step(AUDIO, hints())
    assert (part["text"], part["replies"]) == ("続きます。", "removed")
    assert whole(engine("終わりです。"), hints())["replies"] is None


def test_the_check_starts_from_the_audio_already_encoded(engine, monkeypatch):
    seen = []
    monkeypatch.setattr(whisper.replies, "check", lambda _m, _a, text, heard: seen.append(heard) or (text, None))
    ready = engine()
    monkeypatch.setattr(whisper, "transcribe_short_window", lambda *_a, **_k: (
        "終わり", {"prepare_ms": 1, "generate_ms": 2, "heard": "encoded"}))
    whole(ready, hints())
    ready.stream_step(AUDIO, hints())
    whole(ready, hints(), fast=False)
    assert seen == ["encoded", "encoded", None]
