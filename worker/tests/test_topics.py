"""Second-pass hints from the topic of what was said."""
from voiceweave_worker.topics import LIMIT, parse, topic_terms, with_topic

TOPICS = [
    ["売上", "経費", "利益", "予算"],
    ["仕訳", "勘定科目", "貸方", "借方", "計上", "減価償却", "決算"],
    ["議事録", "打ち合わせ", "資料", "会議室"],
]


def test_a_topic_named_in_the_text_gives_its_other_terms():
    assert topic_terms("形状と貸し方を使うと、仕訳で取引を記録できます。", TOPICS) == [
        "勘定科目", "貸方", "借方", "計上", "減価償却", "決算"]


def test_no_topic_no_terms_and_known_hints_are_left_out():
    assert topic_terms("明日の会議は四時からです", TOPICS) == []
    assert topic_terms("仕訳の話", TOPICS, known="貸方、借方") == ["勘定科目", "計上", "減価償却", "決算"]


def test_topics_with_more_matches_come_first_within_the_limit():
    terms = topic_terms("利益と経費、それから仕訳", TOPICS)
    assert terms[:2] == ["売上", "予算"]
    long_topic = [["仕訳"] + [f"用語{i:03d}" for i in range(100)]]
    picked = topic_terms("仕訳", long_topic)
    assert sum(len(term) + 1 for term in picked) <= LIMIT


def test_requests_are_checked_and_the_prompt_keeps_the_context_last():
    assert parse(None) == [] and parse("仕訳") == []
    assert parse([["仕訳", 3, " "], [], "x"]) == [["仕訳"]]
    assert with_topic("VoiceWeave", ["計上"], "前の文") == "VoiceWeave、計上、前の文"
    assert with_topic("", ["計上", "決算"], "") == "計上、決算"
