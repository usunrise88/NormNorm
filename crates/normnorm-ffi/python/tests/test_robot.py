"""Tests of the robot level: the block of settings, the call before the synthesizer, the sentence splitter."""
import json
import os
import sys
import threading
from pathlib import Path

import pytest

root = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(root))
if "NORMNORM_LIB" not in os.environ:
    target = root.parents[2] / "target" / "release"
    for name in ("normnorm_ffi.dll", "libnormnorm_ffi.so", "libnormnorm_ffi.dylib"):
        if (target / name).exists():
            os.environ["NORMNORM_LIB"] = str(target / name)

from normnorm.robot import BLOCK_KEY, Preparer, RobotSettings, SentenceSplitter, parse_block  # noqa: E402

LLM_REPLY = "Понял, ваша заявка принят. Что у вас 5 задолженности?"


# --- the block -------------------------------------------------------------------------------------------------------

@pytest.mark.parametrize("raw", [None, "", {}, {"enabled": False}, [], 5, "not json", "[1]", "null"])
def test_what_is_not_a_block_is_off_and_never_raises(raw):
    assert parse_block(raw).enabled is False


def test_a_block_that_says_nothing_is_the_core_with_markup_kept():
    s = parse_block({"numbers": True})
    assert s.enabled and s.kwargs == {"core": True, "skip_markup": True} and s.languages == ("ru",) and not s.warnings
    assert parse_block({"unitless_money": False}).kwargs["unitless_money"] is False


def test_the_block_may_be_a_json_string():
    s = parse_block(json.dumps({"agreement": "fix", "speaker": "female"}))
    assert s.kwargs["agreement"] == "fix" and s.kwargs["speaker"] == "female"
    assert parse_block(b'{"agreement": "check"}').kwargs["agreement"] == "check"


def test_a_mistake_is_a_warning_and_the_rest_still_works():
    s = parse_block({"agreement": "sometimes", "orthoepy": "safe", "colour": 1, "numbers": "yes", "speaker": 3})
    assert s.enabled and s.kwargs == {"orthoepy": "safe", "skip_markup": True}
    text = " ".join(s.warnings)
    for name in ("agreement", "colour", "numbers", "speaker"):
        assert name in text, text


def test_off_may_be_written_as_false():
    assert parse_block({"agreement": False, "orthoepy": None}).kwargs["agreement"] == "off"


def test_rules_are_a_list_or_a_comma_string_and_unknown_names_are_named():
    assert parse_block({"agreement_rules": ["numerals", "verbs"]}).kwargs["agreement_rules"] == ["numerals", "verbs"]
    assert parse_block({"agreement_rules": "numerals, verbs"}).kwargs["agreement_rules"] == ["numerals", "verbs"]
    s = parse_block({"agreement_rules": ["numerals", "magic"]})
    assert s.kwargs["agreement_rules"] == ["numerals"] and "magic" in s.warnings[0]
    assert "agreement_rules" not in parse_block({"agreement_rules": ["magic"]}).kwargs or parse_block({"agreement_rules": ["magic"]}).warnings


def test_dictionary_entries_that_cannot_be_written_are_dropped_one_by_one():
    s = parse_block({"dictionary": {"1С": "один эс", "a=b": "x", "": "x", "multi\nline": "x", "ok": 5, "WB": "вайлдберриз"}})
    assert s.kwargs["dictionary"] == {"1С": "один эс", "WB": "вайлдберриз"}
    assert len(s.warnings) == 4
    assert "dictionary" not in parse_block({"dictionary": "not an object"}).kwargs
    assert "lexicon" not in parse_block({"lexicon": {"a\tb": "c"}}).kwargs


def test_a_dictionary_without_the_stage_that_applies_it_is_a_warning():
    s = parse_block({"numbers": False, "dictionary": {"WB": "вайлдберриз"}})
    assert s.enabled and "dictionary" in s.warnings[0] and "off" in s.warnings[0]
    assert not parse_block({"dictionary": {"WB": "вайлдберриз"}}).warnings


def test_languages_are_normalized_and_the_gate_works():
    s = parse_block({"languages": ["ru-RU", "RU", "uk_UA"]})
    assert s.languages == ("ru", "uk")
    assert s.applies_to("ru-RU") and s.applies_to("uk") and s.applies_to(None) and not s.applies_to("en-US")
    assert parse_block({"languages": []}).languages == ("ru",)


def test_the_same_settings_have_the_same_key_whatever_the_order():
    a = parse_block({"agreement": "fix", "speaker": "male", "dictionary": {"a": "b", "c": "d"}})
    b = parse_block({"dictionary": {"c": "d", "a": "b"}, "speaker": "male", "agreement": "fix"})
    assert a.key == b.key and a.key != parse_block({"agreement": "check"}).key


SCHEMA = root.parents[2] / "docs" / "normalization_settings.schema.json"


def test_the_schema_and_the_reader_know_the_same_keys():
    from normnorm import robot

    schema = json.loads(SCHEMA.read_text(encoding="utf-8"))
    assert set(schema["properties"]) == robot._KNOWN
    for name, spec in schema["properties"].items():
        if "enum" in spec:
            assert tuple(spec["enum"]) == robot._ENUMS[name], name
    assert tuple(schema["properties"]["agreement_rules"]["items"]["enum"]) == robot._RULES


def test_the_examples_of_the_schema_are_read_without_a_warning():
    for example in json.loads(SCHEMA.read_text(encoding="utf-8"))["examples"]:
        s = parse_block(example)
        assert not s.warnings, (example, s.warnings)
        assert s.enabled is example.get("enabled", True)


def test_the_defaults_of_the_schema_are_the_defaults_of_the_library():
    from normnorm import Normalizer

    schema = json.loads(SCHEMA.read_text(encoding="utf-8"))
    text = "Что у вас 5 задолженности? Позвоните 8 800 555 35 35, ООО «Ромашка» до 31.11.2026, 1753 р., версия 1.10.12, в размере 16286,82."
    defaults = {k: v["default"] for k, v in schema["properties"].items() if "default" in v}
    for key in ("version", "enabled", "languages"):
        defaults.pop(key, None)
    defaults["core"] = defaults.pop("numbers")
    assert Normalizer(**defaults).normalize(text) == Normalizer().normalize(text)


def test_the_name_of_the_block_is_stable():
    assert BLOCK_KEY == "normalization_settings"


# --- the call --------------------------------------------------------------------------------------------------------

def test_no_block_no_normalization():
    p = Preparer()
    for block in (None, {}, {"enabled": False, "agreement": "fix"}):
        r = p.prepare(block, LLM_REPLY, language="ru")
        assert r.text == LLM_REPLY and not r.applied and r.reason == "disabled"


def test_every_switch_of_a_robot_does_what_it_says():
    p = Preparer()
    only_numbers = p.prepare({"numbers": True}, LLM_REPLY, language="ru")
    assert only_numbers.applied and only_numbers.text == "Понял, ваша заявка принят. Что у вас пять задолженности?"
    fixed = p.prepare({"numbers": False, "agreement": "fix", "speaker": "female"}, LLM_REPLY)
    assert fixed.text == "Поняла, ваша заявка принята. Что у вас 5 задолженностей?"
    spoken = p.prepare({"agreement": "fix", "speaker": "female", "orthoepy": "safe"}, LLM_REPLY)
    assert spoken.text == "Поняла, ваша заявка принята. Што у вас пять задолженностей?"
    checked = p.prepare({"numbers": False, "agreement": "check"}, LLM_REPLY)
    assert checked.applied and checked.text == LLM_REPLY


def test_markup_and_placeholders_are_kept_by_default_and_the_robot_may_ask_otherwise():
    p = Preparer()
    text = 'Долг <break time="300ms"/> 5 руб. по {contract}.'
    assert p.prepare({"numbers": True}, text).text == 'Долг <break time="300ms"/> пять рублей по {contract}.'


def test_the_dictionary_of_a_robot_is_its_own():
    p = Preparer()
    a = p.prepare({"dictionary": {"WB": "вайлдберриз"}}, "заказ на WB")
    b = p.prepare({"dictionary": {"WB": "вэ бэ"}}, "заказ на WB")
    c = p.prepare({"numbers": True}, "заказ на WB")
    assert a.text == "заказ на вайлдберриз" and b.text == "заказ на вэ бэ" and c.text != a.text


def test_protected_strings_pass_through_the_call():
    p = Preparer()
    r = p.prepare({"agreement": "fix"}, "Зайдите в ЛК 24 часа. Заявка принят.", protect=["ЛК 24 часа"])
    assert "ЛК 24 часа" in r.text and "принята" in r.text


@pytest.mark.parametrize("text,reason", [("", "empty"), ("   \n", "empty"), ("Hello, world!", "no-cyrillic"), ("😀 ...", "no-cyrillic")])
def test_texts_with_nothing_to_read_are_not_sent_to_the_library(text, reason):
    r = Preparer().prepare({"numbers": True}, text)
    assert r.text == text and not r.applied and r.reason == reason


def test_the_respelled_words_are_reported_on_request():
    p = Preparer()
    text = "Что за день? Его нет."
    plain = p.prepare({"orthoepy": "safe"}, text)
    full = p.prepare({"orthoepy": "safe"}, text, want_respelled=True)
    assert plain.text == full.text == "Што за день? Ево нет." and plain.respelled == ()
    assert full.respelled == ("Што", "Ево")
    assert p.prepare({"numbers": True}, text, want_respelled=True).respelled == ()


def test_a_text_that_is_not_changed_comes_back_as_the_same_object():
    text = "Добрый день, чем могу помочь"
    r = Preparer().prepare({"numbers": True}, text)
    assert r.applied and r.text is text


def test_a_digit_is_enough_to_run():
    assert Preparer().prepare({"numbers": True}, "OK 5").applied


def test_the_language_gate():
    r = Preparer().prepare({"numbers": True}, "заказ 5", language="en-US")
    assert r.text == "заказ 5" and r.reason == "language"
    assert Preparer().prepare({"numbers": True, "languages": ["en", "ru"]}, "заказ 5", language="en-US").applied


def test_warnings_travel_with_the_result():
    r = Preparer().prepare({"numbers": True, "colour": 1}, "заказ 5")
    assert r.applied and "colour" in r.warnings[0]


def test_a_text_that_is_too_long_comes_back_unchanged_and_says_why():
    p = Preparer(max_bytes=100)
    text = "слово 5 " * 100
    r = p.prepare({"numbers": True}, text)
    assert r.text == text and not r.applied and r.reason == "too-long" and p.stats["errors"] == 1
    assert p.prepare({"numbers": True}, "слово 5").applied


def test_a_fault_never_reaches_the_caller():
    p = Preparer()
    p.normalizer = lambda settings: (_ for _ in ()).throw(RuntimeError("boom"))  # type: ignore[method-assign]
    r = p.prepare({"numbers": True}, "заказ 5")
    assert r.text == "заказ 5" and r.reason == "error" and "boom" in r.error and p.stats["errors"] == 1


def test_non_string_text_does_not_raise():
    r = Preparer().prepare({"numbers": True}, None)  # type: ignore[arg-type]
    assert r.text == "" and not r.applied


def test_the_cache_keeps_the_most_recent_normalizers():
    p = Preparer(cache_size=2)
    a, b, c = (parse_block({"dictionary": {"a": str(i)}}) for i in range(3))
    na = p.normalizer(a)
    assert p.normalizer(a) is na
    p.normalizer(b)
    p.normalizer(c)  # a is the oldest and goes
    assert p.normalizer(a) is not na and len(p._normalizers) == 2


def test_settings_that_are_already_parsed_are_taken_as_they_are():
    p = Preparer()
    s = parse_block({"agreement": "fix", "numbers": False})
    assert isinstance(s, RobotSettings) and p.prepare(s, "к директор").text == "к директору"


def test_counters():
    p = Preparer()
    p.prepare({"numbers": True}, "заказ 5")
    p.prepare(None, "заказ 5")
    assert p.stats == {"calls": 2, "applied": 1, "skipped": 1, "errors": 0}


def test_many_robots_from_many_threads():
    p = Preparer(cache_size=4)
    blocks = [{"agreement": "fix", "dictionary": {"zz": f"w{i}"}} for i in range(10)]
    errors = []

    def work(k):
        try:
            for j in range(400):
                i = (j + k) % 10
                r = p.prepare(blocks[i], "Вы должен оплатить zz")
                assert r.text == f"Вы должны оплатить w{i}", r
        except Exception as e:  # noqa: BLE001
            errors.append(e)

    threads = [threading.Thread(target=work, args=(k,)) for k in range(8)]
    [t.start() for t in threads]
    [t.join() for t in threads]
    assert not errors, errors[:1]


# --- the stream ------------------------------------------------------------------------------------------------------

def stream(text, chunk, **kw):
    splitter, out = SentenceSplitter(**kw), []
    for i in range(0, len(text), chunk):
        out += splitter.feed(text[i : i + chunk])
    return out + splitter.flush()


TEXT = "Добрый день. По адресу г. Барнаул, ул. Малахова, д. 87 отключат воду. Долг 1753 р. 35 к. Спасибо!"


@pytest.mark.parametrize("chunk", [1, 2, 3, 7, 1000])
def test_the_pieces_do_not_depend_on_how_the_stream_was_cut(chunk):
    assert stream(TEXT, chunk) == stream(TEXT, 1000)
    assert len(stream(TEXT, chunk)) == 3


def test_the_pieces_read_the_same_as_the_whole():
    from normnorm import Normalizer

    n = Normalizer()
    assert " ".join(n.normalize(p) for p in stream(TEXT, 5)) == n.normalize(TEXT)


def test_an_endless_sentence_is_cut_at_a_comma_or_a_space():
    text = "слово, " * 30 + "конец без точки"
    pieces = stream(text, 4, max_chars=100)
    assert len(pieces) > 1 and all(len(p) <= 100 for p in pieces)
    assert " ".join(pieces).replace(", ", " ").replace(",", "") .split() == text.replace(",", "").split()


def test_nothing_is_lost_or_duplicated():
    text = "Первое предложение. Второе, подлиннее, с запятыми! Третье? Четвёртое без конца"
    for chunk in (1, 3, 10):
        assert " ".join(stream(text, chunk)) == text
    s = SentenceSplitter()
    assert s.feed("Привет") == [] and s.pending == "Привет" and s.flush() == ["Привет"] and s.flush() == []
