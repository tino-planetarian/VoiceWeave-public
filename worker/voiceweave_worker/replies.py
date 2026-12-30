"""Finds stock words ("はい。はい。はい。", "お願いします。") that nobody said at the end of a text.

Whisper can fill the end of a recording, or of a part of it (a breath, a small sound), with
words it knows from conversations (reported by the user on 2026-12-25 and 26). The same words
can also be meant, so the text alone does not decide: they are laid over the audio again,
without any prompt, and go only when the audio does not hold them. In doubt they stay.
"""
from __future__ import annotations

import re

from voiceweave_worker.short_window import SAMPLE_RATE, Heard, _speech_only, window_features

# Two or more short replies, or a request that stands alone: after a mark or the end of a
# sentence, or the whole text. "確認をお願いします" belongs to its sentence and is not looked at.
_TAIL = re.compile(
    r"(?:(?:はい|うん|ええ)[\s、。，．,.!?！？]*){2,}$"
    r"|(?:^|(?<=[\s、。，．,.!?！？たすねよ])|(?<=ださい))"
    r"(?:(?:よろしく)?お願い(?:いた|致)?します[\s、。，．,.!?！？]*)+$")
_MARKS = re.compile(r"[\s、。，．,.!?！？]")
# The mean probability of the replies' words, given the audio. Synthetic speech, 2026-12-25:
# 0.75 or more for replies really said (also at a third of the loudness), 0.28 or less for
# replies laid over noise, silence or pieces of other words. Requests, 2026-12-26: 0.96 or
# more when said (also at a tenth of the loudness), 0.43 or less when not.
MIN_PROBABILITY = 0.5
# Nothing at all within this distance of the speech before them: silence, whatever the model
# believes.
SILENCE_DB = 30.0
MIN_SOUND_SECONDS = 0.06
_FRAME = 320  # 20 ms
_MAX_SECONDS = 29.0


def split(text: str) -> tuple[str, str] | None:
    """The text before the stock words at its end, and those words; None without them."""
    found = _TAIL.search(text)
    return (text[:found.start()].rstrip(), text[found.start():]) if found else None


def check(model, audio, text: str, heard: Heard | None = None) -> tuple[str, str | None]:
    """(the text, "kept", "removed" or None: nothing to check). `heard`: this audio as the
    recognition encoded it, when it did; encoding it again takes most of the time."""
    parts = split(text)
    if parts is None:
        return text, None
    try:
        spoken = _spoken(model, audio, heard, *parts)
    except Exception:
        # The check may never cost the text.
        spoken = True
    if spoken is None:
        return text, None
    return (text, "kept") if spoken else (parts[0], "removed")


def _spoken(model, audio, heard: Heard | None, body: str, words: str) -> bool | None:
    if heard is None:
        speech = _speech_only(audio)
        if speech is None or len(speech) > _MAX_SECONDS * SAMPLE_RATE:
            return None
        features, frames = window_features(model, speech)
        heard = Heard(speech, model.encode(features), frames)
    probability, start = _lay_over(model, heard, body, words)
    return said(probability, sound_after(heard.speech, start) if body else None)


def said(probability: float, sound_seconds: float | None) -> bool:
    silent = sound_seconds is not None and sound_seconds < MIN_SOUND_SECONDS
    return probability >= MIN_PROBABILITY and not silent


def sound_after(speech, start: float) -> float:
    """Seconds after `start` that are not silent beside the speech before it."""
    import numpy as np

    frames = speech[:len(speech) // _FRAME * _FRAME].reshape(-1, _FRAME)
    level = 10 * np.log10(np.mean(np.square(frames, dtype=np.float64), axis=1) + 1e-12)
    at = int(start * SAMPLE_RATE / _FRAME)
    if at == 0:
        return len(level) * _FRAME / SAMPLE_RATE
    usual = np.percentile(level[:at], 90)
    return float((level[at:] > usual - SILENCE_DB).sum() * _FRAME / SAMPLE_RATE)


def _lay_over(model, heard: Heard, body: str, replies: str) -> tuple[float, float]:
    """The mean probability of the last words in this audio, and where they start."""
    import numpy as np
    from faster_whisper.tokenizer import Tokenizer

    tokenizer = Tokenizer(model.hf_tokenizer, model.model.is_multilingual,
                          task="transcribe", language="ja")
    tokens = tokenizer.encode(body) + tokenizer.encode(replies)
    words = model.find_alignment(tokenizer, [tokens], heard.encoded, heard.frames)[0]
    wanted, tail = len(_MARKS.sub("", replies)), []
    for word in reversed(words):
        if wanted <= 0:
            break
        letters = _MARKS.sub("", word["word"])
        if letters:
            tail.append(word)
            wanted -= len(letters)
    return float(np.mean([word["probability"] for word in tail])), float(tail[-1]["start"])
