"""Finds text that the recognizer copied from its prompt instead of hearing it.

While the user speaks, each part is recognized with the end of the earlier text as
context. When little speech is left (a breath, a short sound), Whisper can write a phrase
of that context again, so words said once appear twice with other words in between
(reported by the user on 2026-12-25). Such a part is recognized again without the
context: a phrase that was really said twice is heard again and stays; a copied one is
gone. Nothing is cut out of the text here.
"""
from __future__ import annotations

# Shorter shared stretches are ordinary in Japanese ("と思います", "んですけども").
MIN_CHARS = 8
# With no text at all without the context, the part counts as copied only when at least
# this share of it is the copied phrase; otherwise the first text is kept.
WHOLE_SHARE = 0.8


def _clean(text: str) -> str:
    return "".join(c for c in text if not c.isspace() and c not in "、。，．,.!?！？")


def shared_length(text: str, context: str) -> int:
    """Length of the longest stretch in both, without spaces and punctuation."""
    a, b = _clean(text), _clean(context)
    best = 0
    row = [0] * (len(b) + 1)
    for x in a:
        previous = 0
        for j, y in enumerate(b, 1):
            above = row[j]
            row[j] = previous + 1 if x == y else 0
            best = max(best, row[j])
            previous = above
    return best


def may_echo(text: str, context: str) -> bool:
    return shared_length(text, context) >= MIN_CHARS


def replaces(first: str, again: str, context: str) -> bool:
    """Whether `again` (recognized without the context) should be used instead of `first`."""
    if not _clean(again):
        return shared_length(first, context) >= WHOLE_SHARE * len(_clean(first))
    return not may_echo(again, context)
