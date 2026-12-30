"""Text copied from the prompt (made-up sentences, no recognizer)."""
from voiceweave_worker import echo

CONTEXT = "明日の会議は十時から始めます。資料は先に送っておきます。"


def test_a_phrase_of_the_context_is_noticed_whatever_its_punctuation():
    assert echo.may_echo("明日の会議は、十時から始めます", CONTEXT)
    assert echo.may_echo("それと、資料は先に送っておきます。", CONTEXT)


def test_new_words_and_short_common_endings_are_not_noticed():
    assert not echo.may_echo("昼食は各自で用意してください。", CONTEXT)
    assert not echo.may_echo("あとで見ておきます。", CONTEXT)
    assert not echo.may_echo("", CONTEXT)
    assert not echo.may_echo("明日の会議は十時から始めます", "")


def test_a_phrase_heard_again_without_the_context_stays():
    said = "明日の会議は十時から始めます。"
    assert not echo.replaces(said, said, CONTEXT)


def test_a_copied_phrase_gives_way_to_what_was_heard():
    assert echo.replaces("明日の会議は十時から始めます。", "はい。", CONTEXT)
    assert echo.replaces("明日の会議は十時から始めます。", "", CONTEXT)


def test_new_words_beside_the_phrase_are_not_lost_when_nothing_is_heard():
    first = "明日の会議は十時から始めます。昼食は各自で用意してください。"
    assert not echo.replaces(first, "", CONTEXT)


def test_one_long_word_in_two_sentences_is_not_a_phrase():
    before = "リファクタリングをする前の状況を教えてください。"
    assert not echo.may_echo("リファクタリングの後はどうなりましたか。", before)
    assert not echo.may_echo("VoiceWeave2の画面", "VoiceWeave2を開く")
    # A phrase with such a word in it still is.
    assert echo.may_echo("リファクタリングをする前の状況", before)
