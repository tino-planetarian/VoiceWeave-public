"""What a request tells the recognizer besides the audio."""
from __future__ import annotations

from dataclasses import dataclass

from voiceweave_worker import topics

# The end of the earlier text, in characters.
CONTEXT_CHARS = 200


@dataclass(frozen=True)
class Hints:
    # The dictionary's words, joined.
    words: str
    # Recognized text before this audio (recognition while speaking).
    context: str
    # The field glossary, one list of terms per topic.
    topics: list[list[str]]

    @classmethod
    def of(cls, header: dict) -> Hints:
        return cls(
            words="、".join(header.get("dictionary_hints", [])),
            context=str(header.get("context", ""))[-CONTEXT_CHARS:],
            topics=topics.parse(header.get("topics")),
        )

    def topic_terms(self, text: str) -> list[str]:
        """The terms to try once more with, when `text` names a topic."""
        return topics.topic_terms(text, self.topics, self.words) if text else []

    def prompt(self, terms: list[str] = ()) -> str | None:
        """The words, the terms, then the earlier text."""
        return topics.with_topic(self.words, terms, self.context) or None

    def without_context(self) -> str | None:
        return self.words or None
