"""Replies nobody said at the end of a text (made-up sentences, no recognizer)."""
import numpy as np
import pytest

from voiceweave_worker import replies

SPEECH = "資料を確認してください。"


def test_only_repeated_replies_at_the_very_end_are_looked_at():
    assert replies.split(SPEECH + "\n\nはい。はい。はい。") == (SPEECH, "はい。はい。はい。")
    assert replies.split(SPEECH + "うん、うん") == (SPEECH, "うん、うん")
    assert replies.split("はい。はい。") == ("", "はい。はい。")
    for text in (SPEECH, SPEECH + "はい。", "はい。はい。" + SPEECH, "はいはい、わかりました。", ""):
        assert replies.split(text) is None


@pytest.mark.parametrize(("text", "expected"), [
    (SPEECH + "お願いします。", (SPEECH, "お願いします。")),
    (SPEECH + " よろしくお願いいたします", (SPEECH, "よろしくお願いいたします")),
    ("明日送りますお願いします", ("明日送ります", "お願いします")),
    ("これを見てください、お願いします。お願いします。", ("これを見てください、", "お願いします。お願いします。")),
    ("お願いします。", ("", "お願いします。"))])
def test_a_request_standing_alone_is_looked_at(text, expected):
    assert replies.split(text) == expected


@pytest.mark.parametrize("text", [
    "資料の確認をお願いします。", "ご確認お願いします。", "ご確認のほど、よろしくお願いしますと書きました。",
    "お願いします。" + SPEECH, "それではお願いします。", "チャンネル登録よろしくお願いします"])
def test_a_request_inside_its_sentence_is_left_alone(text):
    assert replies.split(text) is None


@pytest.mark.parametrize(("probability", "sound", "expected"), [
    (0.98, 0.4, True), (0.75, 0.1, True), (0.98, None, True),
    (0.28, 0.4, False), (0.0, None, False), (0.98, 0.0, False)])
def test_replies_need_their_sound(probability, sound, expected):
    assert replies.said(probability, sound) is expected


def test_silence_is_measured_beside_the_speech():
    voice = np.sin(np.arange(16_000) / 5).astype(np.float32) * 0.5
    silence = np.zeros(8_000, dtype=np.float32)
    assert replies.sound_after(np.concatenate([voice, silence]), 1.0) == 0
    assert replies.sound_after(np.concatenate([voice, silence, voice * 0.3]), 1.0) == pytest.approx(1.0, abs=0.05)


def test_the_replies_go_only_when_the_audio_does_not_hold_them(monkeypatch):
    text = SPEECH + "はい。はい。"
    for heard, expected in ((True, (text, "kept")), (False, (SPEECH, "removed")), (None, (text, None))):
        monkeypatch.setattr(replies, "_spoken", lambda *_a, heard=heard: heard)
        assert replies.check(None, None, text) == expected
    assert replies.check(None, None, SPEECH) == (SPEECH, None)

    def broken(*_a):
        raise RuntimeError

    monkeypatch.setattr(replies, "_spoken", broken)
    assert replies.check(None, None, text) == (text, "kept")
