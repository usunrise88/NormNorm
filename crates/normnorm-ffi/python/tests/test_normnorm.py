"""Tests of the Python package: they need the shared library (cargo build --release -p normnorm-ffi, or NORMNORM_LIB)."""
import os
import sys
import threading
import time
from pathlib import Path

import pytest

root = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(root))
if "NORMNORM_LIB" not in os.environ:
    target = root.parents[2] / "target" / "release"
    for name in ("normnorm_ffi.dll", "libnormnorm_ffi.so", "libnormnorm_ffi.dylib"):
        if (target / name).exists():
            os.environ["NORMNORM_LIB"] = str(target / name)

import normnorm  # noqa: E402
from normnorm import Normalizer, NormNormError, SettingsError, TextTooLong, sentence_end  # noqa: E402


def test_defaults_are_the_core():
    assert Normalizer().normalize("в течение 2 часов") == "в течение двух часов"
    assert normnorm.version().startswith("0.")


def test_stages_are_switched_independently():
    text = "Понял, ваша заявка принят. Что у вас 5 задолженности?"
    only_agreement = Normalizer(core=False, agreement="fix", speaker="female")
    assert only_agreement.normalize(text) == "Поняла, ваша заявка принята. Что у вас 5 задолженностей?"
    assert Normalizer(core=False).normalize(text) == text
    everything = Normalizer(agreement="fix", speaker="female", orthoepy="safe")
    assert everything.normalize(text) == "Поняла, ваша заявка принята. Што у вас пять задолженностей?"
    assert Normalizer(core=False, agreement="fix", agreement_rules=["numerals"]).normalize("заявка принят, 5 день") == "заявка принят, 5 дней"


def test_settings_given_as_a_dict_or_keywords():
    assert Normalizer({"agreement": "fix", "core": False}).normalize("к директор") == "к директору"
    assert Normalizer({"core": False}, agreement="fix").normalize("к директор") == "к директору"


def test_a_mistake_in_settings_says_what_was_meant():
    with pytest.raises(SettingsError, match="agreement"):
        Normalizer(agrement="fix")
    with pytest.raises(SettingsError, match="off, check or fix"):
        Normalizer(agreement="maybe")
    with pytest.raises(SettingsError, match="true or false"):
        Normalizer(core="perhaps")
    with pytest.raises(ValueError):
        Normalizer(max_bytes="many")


def test_markup_and_placeholders_survive():
    n = Normalizer(skip_markup=True)
    assert n.normalize('Долг <break time="300ms"/> 5 руб. {amount}') == 'Долг <break time="300ms"/> пять рублей. {amount}'


def test_protected_strings_are_kept_wherever_they_occur():
    n = Normalizer(agreement="fix")
    text = "Зайдите в ЛК 24 часа. Ваша заявка принят. ЛК 24 часа ждёт вас."
    out = n.normalize(text, protect=["ЛК 24 часа"])
    assert out.count("ЛК 24 часа") == 2 and "принята" in out, out
    assert n.normalize(text, protect=["", "нет такого"]) != text


def test_the_dictionary_and_the_lexicon():
    n = Normalizer(dictionary={"1С:ЗУП": "один эс зуп", "WB": "вайлдберриз"}, orthoepy="safe", lexicon={"что": "что"})
    assert n.normalize("в 1С:ЗУП и WB. Что? Его.") == "в один эс зуп и вайлдберриз. Что? Ево."


def test_process_reports_every_stage():
    r = Normalizer(agreement="fix", orthoepy="safe").process("Что у вас 5 задолженности?")
    assert r.text == "Што у вас пять задолженностей?"
    assert r.source_text == "Что у вас пять задолженностей?"
    assert [e.stage for e in r.edits] == ["core", "agreement", "orthoepy"]
    assert r.changed and r.edits[1].before.endswith("задолженности") and r.edits[1].rule == "numeral"
    ambiguous = Normalizer(core=False, agreement="fix").process("Мы предлагаем выгодные условие.")
    assert ambiguous.text == "Мы предлагаем выгодные условие." and len(ambiguous.issues[0].candidates) > 1


def test_empty_and_odd_texts():
    n = Normalizer(agreement="fix", orthoepy="full", skip_markup=True)
    assert n.normalize("") == ""
    assert n.process("").text == ""
    assert n.normalize("😀   ёё \ud800".encode("utf-8", "replace").decode("utf-8")) is not None
    with pytest.raises(TypeError):
        n.normalize(None)  # type: ignore[arg-type]


def test_a_long_text_is_refused_not_crashed():
    n = Normalizer(max_bytes=100)
    with pytest.raises(TextTooLong):
        n.normalize("слово " * 100)
    assert n.normalize("слово")


def test_sentence_boundaries_are_character_indexes():
    text = "Добрый день. По адресу г. Бар"
    assert text[: sentence_end(text)] == "Добрый день."
    assert sentence_end("По адресу г. Барнаул, ул. Малахова") is None
    assert sentence_end("") is None


def test_a_stream_is_cut_into_sentences_that_read_the_same():
    n = Normalizer()
    text = "Добрый день. По адресу г. Барнаул, ул. Малахова, д. 87 отключат воду. Долг 1753 р. 35 к. Спасибо!"
    pieces, buffer = [], ""
    for ch in text:
        buffer += ch
        while (end := sentence_end(buffer)) is not None:
            pieces.append(buffer[:end].strip())
            buffer = buffer[end:]
    pieces.append(buffer.strip())
    # "к." (kopecks) before a capital letter is not taken for the end of a sentence: the cut is cautious
    assert len(pieces) == 3, pieces
    assert " ".join(n.normalize(p) for p in pieces) == n.normalize(text)


def test_threads_share_one_normalizer():
    n = Normalizer(core=False, agreement="fix")
    errors = []

    def work():
        try:
            for _ in range(300):
                assert n.normalize("Вы должен оплатить 5 день") == "Вы должны оплатить 5 дней"
        except Exception as e:  # noqa: BLE001
            errors.append(e)

    threads = [threading.Thread(target=work) for _ in range(8)]
    [t.start() for t in threads]
    [t.join() for t in threads]
    assert not errors, errors[:1]


def test_the_gil_is_released_during_a_call():
    n = Normalizer(agreement="fix", max_bytes=10_000_000)
    text = "Ваша заявка на подключение услуги принят, срок 5 дня. " * 4000
    ticks = []
    stop = threading.Event()

    def ticker():
        while not stop.is_set():
            ticks.append(time.perf_counter())
            time.sleep(0.001)

    t = threading.Thread(target=ticker)
    t.start()
    start = time.perf_counter()
    n.normalize(text)
    took = time.perf_counter() - start
    stop.set()
    t.join()
    # while the library worked (tens of milliseconds at least) the other thread went on ticking
    assert took > 0.02 and len([x for x in ticks if x >= start]) >= 3, (took, len(ticks))


def test_many_normalizers_do_not_leak_or_crash():
    for _ in range(300):
        Normalizer(agreement="fix", dictionary={"a": "b"}).normalize("Мы оплатил")
