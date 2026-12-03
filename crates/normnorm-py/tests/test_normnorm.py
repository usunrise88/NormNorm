"""The Python face of NormNorm: the contract Forge and SecondChain rely on.

Run after ``maturin develop`` (or with the built wheel installed): ``pytest crates/normnorm-py/tests``.
Every ``start``/``end`` is a CHARACTER index into the text its stage received, never a byte offset.
"""

import re

import normnorm
import pytest


def apply(text, edits):
    """The text the stage produced from ``text``: the edits, by their character indices, ascending and not overlapping."""
    out, pos = [], 0
    for e in edits:
        assert pos <= e["start"] <= e["end"] <= len(text), e
        assert text[e["start"]:e["end"]] == e["before"], e
        out += [text[pos:e["start"]], e["after"]]
        pos = e["end"]
    out.append(text[pos:])
    return "".join(out)


def by_stage(result, stage):
    return [e for e in result["edits"] if e["stage"] == stage]


def test_version_is_a_semver_string():
    assert re.fullmatch(r"\d+\.\d+\.\d+", normnorm.version())


def test_defaults_run_the_core_only():
    r = normnorm.process("в течение 2 часов")
    assert r["text"] == "в течение двух часов"
    assert r["source_text"] == "в течение двух часов"
    assert [e["stage"] for e in r["edits"]] == ["core"]
    e = r["edits"][0]
    assert (e["start"], e["end"], e["before"], e["after"]) == (10, 11, "2", "двух")
    assert e["rule_id"] and 0.0 <= e["confidence"] <= 1.0
    assert r["skipped"] == []


def test_unchanged_text_has_no_edits():
    r = normnorm.process("Здравствуйте")
    assert r == {"text": "Здравствуйте", "source_text": "Здравствуйте", "edits": [], "skipped": []}


def test_indices_are_characters_not_bytes():
    text = "Ёлка и яблоко лежат в течение 2 часов"  # every Cyrillic letter is two bytes
    r = normnorm.process(text)
    assert r["text"] == "Ёлка и яблоко лежат в течение двух часов"
    (e,) = r["edits"]
    assert text[e["start"]:e["end"]] == e["before"] == "2"
    assert e["start"] == text.index("2")  # a byte index would be 25 characters further


def test_edits_of_every_stage_rebuild_the_text_stage_by_stage():
    text = "Что у вас 5 задолженности? Его учится 3 дня."
    r = normnorm.process(text, core=True, grammar="fix", orthoepy="full")
    core, grammar, ortho = (by_stage(r, s) for s in ("core", "grammar", "orthoepy"))
    assert core and grammar and ortho
    s1 = apply(text, core)
    s2 = apply(s1, grammar)
    assert s2 == r["source_text"]
    assert apply(s2, ortho) == r["text"]
    for stage in (core, grammar, ortho):  # ascending, not overlapping
        assert all(a["end"] <= b["start"] for a, b in zip(stage, stage[1:]))
    assert r["text"].startswith("Што у вас пять задолженностей?")


def test_orthoepy_alone_leaves_digits_alone():
    r = normnorm.process("Его 5 лет", core=False, orthoepy="safe")
    assert r["text"] == "Ево 5 лет" and r["source_text"] == "Его 5 лет"
    assert {e["stage"] for e in r["edits"]} == {"orthoepy"}


def test_grammar_alone_works_on_written_words():
    r = normnorm.process("У вас пять задолженности", core=False, grammar="fix")
    assert r["text"] == "У вас пять задолженностей"
    assert {e["stage"] for e in r["edits"]} == {"grammar"}


def test_core_off_changes_nothing():
    text = "Зеленый СГК 5 лет, 31.11.2026"
    assert normnorm.process(text, core=False) == {"text": text, "source_text": text, "edits": [], "skipped": []}


def test_threshold_is_passed_through():
    text = "У вас пять задолженности"
    strict = normnorm.process(text, core=False, grammar="fix", grammar_threshold=1.0)
    assert strict["text"] in (text, "У вас пять задолженностей")  # a finding below the threshold is not applied
    assert normnorm.process(text, core=False, grammar="fix", grammar_threshold=0.5)["text"] == "У вас пять задолженностей"


def test_restore_yo_can_be_turned_off():
    assert normnorm.process("Зеленый")["text"] == "Зелёный"
    assert normnorm.process("Зеленый", restore_yo=False)["text"] == "Зеленый"


def test_skipped_places_come_with_the_same_shape():
    r = normnorm.process("Они учатся и едят. Скрипач", core=False, orthoepy="safe")
    for e in r["skipped"]:
        assert set(e) == {"stage", "start", "end", "before", "after", "rule_id", "confidence"}


def test_bad_arguments_are_a_value_error_not_a_crash():
    with pytest.raises(ValueError):
        normnorm.process("текст", grammar="sometimes")
    with pytest.raises(ValueError):
        normnorm.process("текст", orthoepy="maybe")
    with pytest.raises(ValueError):
        normnorm.process("текст", grammar_threshold=7.0)
    with pytest.raises(TypeError):
        normnorm.process(123)


def test_odd_input_does_not_break_the_contract():
    for text in ["", " ", "\n", "🙂 5 рублей 🙂", "你好 5 р.", "а́б", "x" * 5000, "5 " * 2000]:
        r = normnorm.process(text, core=True, grammar="fix", orthoepy="full")
        s1 = apply(text, by_stage(r, "core"))
        s2 = apply(s1, by_stage(r, "grammar"))
        assert s2 == r["source_text"]
        assert apply(s2, by_stage(r, "orthoepy")) == r["text"]


def test_abbreviations():
    a = normnorm.abbreviations()
    assert isinstance(a, list) and all(isinstance(x, str) for x in a)
    assert {"р.", "коп.", "г.", "тел.", "мин."} <= set(a)
    assert a == sorted(set(a))


def _corpus():
    """Every line of the repository's own test data: real notices, scenarios and the golden inputs."""
    import pathlib

    root = pathlib.Path(__file__).resolve().parents[3] / "tests"
    for path in sorted(root.rglob("*.txt")) + sorted(root.rglob("*.tsv")):
        for line in path.read_text(encoding="utf-8").splitlines():
            for field in line.split("\t"):
                if len(field) > 12:
                    yield field


def test_the_stages_rebuild_the_text_on_real_data():
    seen = 0
    for text in _corpus():
        r = normnorm.process(text, core=True, grammar="fix", orthoepy="full")
        core, grammar, ortho = (by_stage(r, s) for s in ("core", "grammar", "orthoepy"))
        s1 = apply(text, core)
        assert apply(s1, grammar) == r["source_text"], text
        assert apply(r["source_text"], ortho) == r["text"], text
        seen += 1
    assert seen > 100


PHRASE = (
    "Конечно, ничего скучного не будет, что бы он ни говорил: пятнадцатого марта две тысячи двадцать шестого года "
    "в восемнадцать тридцать ждём его на углу улица Пушкина и улица Мира, дом двадцать один, — придём с двадцати одного гостем и тремя тортами"
)


@pytest.mark.parametrize("threshold", [0.5, 0.8, 1.0])
def test_the_forge_phrase_is_fixed_at_every_threshold(threshold):
    """The test phrase of the Forge owner: a street after «на углу», the second street of a list, a numeral before its noun."""
    r = normnorm.process(PHRASE, core=False, grammar="fix", grammar_threshold=threshold)
    assert r["text"] == (
        PHRASE.replace("улица Пушкина и улица Мира", "улицы Пушкина и улицы Мира").replace("двадцати одного гостем", "двадцатью одним гостем")
    )
    g = by_stage(r, "grammar")
    assert [(e["rule_id"], e["before"], e["after"]) for e in g] == [
        ("gen_attr", "улица", "улицы"),
        ("coord", "улица", "улицы"),
        ("num_case", "двадцати одного", "двадцатью одним"),
    ]
    assert apply(PHRASE, g) == r["text"]  # character indices of the multi-word numeral edit included
    assert all(e["confidence"] >= threshold for e in g)


def test_grammar_check_reports_the_phrase_without_changing_it():
    r = normnorm.process(PHRASE, core=False, grammar="check")
    assert r["text"] == PHRASE and r["edits"] == []
