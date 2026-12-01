"""The robot level: the settings block of one robot, and the call a voice platform makes before the synthesizer.

`normnorm` itself takes settings as keyword arguments and raises on a mistake: right for a program, wrong for a platform that
reads the settings of hundreds of robots, edited by hand, and must not drop a call because one of them has a typo. This module
adds what the platform needs and the library must not decide:

* `parse_block` reads the block of a robot (a dict or a JSON string) leniently: what is not understood is dropped with a
  warning, never raised, and the result says whether normalization is on at all;
* `Preparer.prepare` is the call: language gate, a fast exit for texts that have nothing to read, a cache of normalizers (one
  per distinct settings), and fail-open: whatever goes wrong, the caller gets the original text and the reason;
* `SentenceSplitter` cuts a stream of tokens into sentences that are safe to normalize one by one.

    preparer = Preparer()                                  # one per process
    r = preparer.prepare(robot.ext.get("normalization_settings"), text, language="ru")
    synthesize(r.text)                                     # r.applied says whether anything was done, r.reason why not

The block (every key is optional; a block that is absent means no normalization):

    {
      "enabled": true,                  # false switches the robot off without losing its settings
      "languages": ["ru"],              # the languages the block applies to
      "numbers": true,                  # numbers, dates, money, addresses, abbreviations
      "agreement": "off|check|fix",     # case and gender endings (the mistakes of an LLM reply)
      "agreement_rules": ["phrases", "numerals", "verbs", "pronouns", "predicates", "relative"],
      "speaker": "none|female|male",    # the gender of the voice, for «я поняла»
      "orthoepy": "off|safe|full",      # respell words as they are spoken
      "skip_markup": true,              # leave <tags> and {placeholders} exactly as written
      "dictionary": {"1С:ЗУП": "один эс зуп"},     # replacements; made by the stage of "numbers", which must be on
      "lexicon": {"что": "што"},                    # respellings of orthoepy
      "restore_yo": true, "expand_acronyms": true, "phone_pauses": true, "translit_latin": false,
      "omit_one_thousand": false, "unitless_money": true, "strict_dates": false,
      "street_numerals_genitive": true, "read_versions": true, "grammar": "off|check|fix"
    }
"""

from __future__ import annotations

import json
import logging
import re
import threading
from collections import OrderedDict
from dataclasses import dataclass, field
from typing import Any, Mapping, Optional, Sequence, Union

from . import Normalizer, NormNormError, TextTooLong, sentence_end

__all__ = ["BLOCK_KEY", "RobotSettings", "Prepared", "Preparer", "SentenceSplitter", "parse_block"]

log = logging.getLogger("normnorm")

#: the key of the block among the extension settings of a robot
BLOCK_KEY = "normalization_settings"

_ENUMS = {
    "agreement": ("off", "check", "fix"),
    "orthoepy": ("off", "safe", "full"),
    "grammar": ("off", "check", "fix"),
    "speaker": ("none", "female", "male"),
}
_FLAGS = (
    "numbers", "skip_markup", "restore_yo", "expand_acronyms", "phone_pauses", "translit_latin", "omit_one_thousand",
    "unitless_money", "strict_dates", "street_numerals_genitive", "read_versions",
)
_RULES = ("phrases", "numerals", "verbs", "pronouns", "predicates", "relative")
_KNOWN = {"enabled", "languages", "agreement_rules", "dictionary", "lexicon", "version", *_ENUMS, *_FLAGS}

#: a robot cannot ask for more than this: a dictionary is read on every change of settings
MAX_ENTRIES = 5000
MAX_ENTRY_CHARS = 500

_CYRILLIC = re.compile("[Ѐ-ӿ]")


@dataclass(frozen=True)
class RobotSettings:
    """A parsed block: what to build the `Normalizer` with, and what was not understood."""

    enabled: bool
    #: keyword arguments of `Normalizer`
    kwargs: Mapping[str, Any] = field(default_factory=dict)
    languages: tuple[str, ...] = ("ru",)
    warnings: tuple[str, ...] = ()
    #: the same settings give the same key: the key of the cache of normalizers
    key: str = ""

    def applies_to(self, language: Optional[str]) -> bool:
        if not language:
            return True
        return language.replace("_", "-").lower().split("-")[0] in self.languages


_OFF = RobotSettings(False, key="off")


def _flag(name: str, value: Any, warnings: list[str]) -> Optional[bool]:
    if isinstance(value, bool):
        return value
    warnings.append(f"{name}: expected true or false, got {value!r}: ignored")
    return None


def _entries(name: str, value: Any, warnings: list[str]) -> dict[str, str]:
    if not isinstance(value, Mapping):
        warnings.append(f"{name}: expected an object of strings, got {type(value).__name__}: ignored")
        return {}
    out: dict[str, str] = {}
    for source, reading in value.items():
        bad = (
            not isinstance(source, str) or not isinstance(reading, str) or not source.strip()
            or "\n" in source or "\n" in reading or "\0" in source or "\0" in reading
            or ("=" in source if name == "dictionary" else "\t" in source or "\t" in reading)
            or len(source) > MAX_ENTRY_CHARS or len(reading) > MAX_ENTRY_CHARS
        )
        if bad:
            warnings.append(f"{name}: entry {str(source)[:40]!r} is not usable: dropped")
        elif len(out) >= MAX_ENTRIES:
            warnings.append(f"{name}: more than {MAX_ENTRIES} entries: the rest is dropped")
            break
        else:
            out[source] = reading
    return out


def parse_block(raw: Union[None, str, bytes, Mapping[str, Any]]) -> RobotSettings:
    """Reads the block of a robot. Never raises: a block that is absent, empty, `enabled: false` or not an object is "off";
    a key that is not understood is dropped and named in `warnings`."""
    if raw is None or raw == "" or raw == {}:
        return _OFF
    warnings: list[str] = []
    if isinstance(raw, (str, bytes)):
        try:
            raw = json.loads(raw)
        except ValueError as e:
            return RobotSettings(False, warnings=(f"the block is not valid JSON: {e}",), key="off")
    if not isinstance(raw, Mapping):
        return RobotSettings(False, warnings=(f"the block must be an object, got {type(raw).__name__}",), key="off")

    enabled = raw.get("enabled", True)
    if not isinstance(enabled, bool):
        warnings.append(f"enabled: expected true or false, got {enabled!r}: read as true")
        enabled = True
    for name in sorted(map(str, raw.keys() - _KNOWN)):
        warnings.append(f"{name}: unknown setting: ignored")
    if not enabled:
        return RobotSettings(False, warnings=tuple(warnings), key="off")

    kwargs: dict[str, Any] = {}
    for name in _FLAGS:
        if name in raw and (value := _flag(name, raw[name], warnings)) is not None:
            kwargs["core" if name == "numbers" else name] = value
    for name, allowed in _ENUMS.items():
        if name in raw:
            value = raw[name]
            if value is False or value is None:
                value = allowed[0]  # "agreement": false is a natural way to write off
            if isinstance(value, str) and value.lower() in allowed:
                kwargs[name] = value.lower()
            else:
                warnings.append(f"{name}: expected one of {', '.join(allowed)}, got {value!r}: ignored")
    if "agreement_rules" in raw:
        rules = raw["agreement_rules"]
        if isinstance(rules, str):
            rules = [r.strip() for r in rules.split(",") if r.strip()]
        if isinstance(rules, (list, tuple)) and all(isinstance(r, str) for r in rules):
            unknown = [r for r in rules if r not in _RULES]
            if unknown:
                warnings.append(f"agreement_rules: unknown {', '.join(unknown)} (known: {', '.join(_RULES)}): dropped")
            kept = [r for r in rules if r in _RULES]
            if kept or not rules:
                kwargs["agreement_rules"] = kept or list(_RULES)
        else:
            warnings.append(f"agreement_rules: expected a list of names, got {rules!r}: ignored")
    for name in ("dictionary", "lexicon"):
        if name in raw:
            entries = _entries(name, raw[name], warnings)
            if entries:
                kwargs[name] = entries

    languages = ("ru",)
    if "languages" in raw:
        value = raw["languages"]
        if isinstance(value, str):
            value = [value]
        if isinstance(value, (list, tuple)) and value and all(isinstance(v, str) and v.strip() for v in value):
            languages = tuple(sorted({v.replace("_", "-").lower().split("-")[0] for v in value}))
        else:
            warnings.append(f"languages: expected a list of language codes, got {value!r}: read as [\"ru\"]")

    if kwargs.get("dictionary") and kwargs.get("core") is False:
        warnings.append("dictionary: the replacements are made by the same stage as numbers, which is off: the dictionary has no effect")
    kwargs.setdefault("skip_markup", True)  # the texts of a robot carry placeholders and SSML
    key = json.dumps([sorted(kwargs.items()), languages], ensure_ascii=False, sort_keys=True, default=list)
    return RobotSettings(True, kwargs, languages, tuple(warnings), key)


@dataclass(frozen=True)
class Prepared:
    """The result of `Preparer.prepare`: `text` is always safe to synthesize."""

    text: str
    #: the library ran and its output is in `text`
    applied: bool = False
    #: when it did not run: disabled | language | empty | no-cyrillic | too-long | error
    reason: str = ""
    warnings: tuple[str, ...] = ()
    #: for `reason == "error"`: what the library said
    error: str = ""
    #: the words orthoepy respelled ("Что" -> "Што"), when asked for: a stress marker (ruaccent) must be told to leave them
    respelled: tuple[str, ...] = ()


class Preparer:
    """The call before the synthesizer. Thread-safe; keep one per process.

    A `Normalizer` is built once per distinct settings and kept in a small LRU cache (building one is microseconds without a
    dictionary, more with a large one), so a platform with thousands of robots pays for the few that are in use.
    """

    def __init__(self, cache_size: int = 256, max_bytes: int = 262144) -> None:
        self.max_bytes = max_bytes
        self._cache_size = max(1, cache_size)
        self._normalizers: OrderedDict[str, Normalizer] = OrderedDict()
        self._lock = threading.Lock()
        #: counters for monitoring: calls, applied, skipped, errors
        self.stats = {"calls": 0, "applied": 0, "skipped": 0, "errors": 0}

    def normalizer(self, settings: RobotSettings) -> Normalizer:
        with self._lock:
            found = self._normalizers.get(settings.key)
            if found is not None:
                self._normalizers.move_to_end(settings.key)
                return found
        built = Normalizer(max_bytes=self.max_bytes, **settings.kwargs)  # outside the lock: a large dictionary takes time
        with self._lock:
            self._normalizers[settings.key] = built
            self._normalizers.move_to_end(settings.key)
            while len(self._normalizers) > self._cache_size:
                self._normalizers.popitem(last=False)
        return built

    def prepare(
        self,
        block: Union[None, str, bytes, Mapping[str, Any], RobotSettings],
        text: str,
        *,
        language: Optional[str] = None,
        protect: Sequence[str] = (),
        want_respelled: bool = False,
    ) -> Prepared:
        """Normalizes `text` by the settings of a robot. Never raises for a fault of the library or of the settings: the
        original text comes back with the reason. `protect`: strings that must come out exactly as they are.
        `want_respelled`: also report the words orthoepy respelled (a little slower: the call collects every edit)."""
        self.stats["calls"] += 1
        settings = block if isinstance(block, RobotSettings) else parse_block(block)
        warnings = settings.warnings
        if not settings.enabled:
            return self._skipped(text, "disabled", warnings)
        if not isinstance(text, str) or not text.strip():
            return self._skipped(text if isinstance(text, str) else "", "empty", warnings)
        if not settings.applies_to(language):
            return self._skipped(text, "language", warnings)
        if not _CYRILLIC.search(text) and not any(c.isdigit() for c in text):
            # nothing to read in a text without a letter of the alphabet and without a digit
            return self._skipped(text, "no-cyrillic", warnings)
        try:
            normalizer = self.normalizer(settings)
            if want_respelled:
                result = normalizer.process(text, protect)
                out = result.text
                respelled = tuple(dict.fromkeys(e.after for e in result.edits if e.stage == "orthoepy"))
            else:
                out, respelled = normalizer.normalize(text, protect), ()
        except TextTooLong:
            return self._failed(text, "too-long", "the text is longer than max_bytes", warnings)
        except (NormNormError, ValueError, MemoryError) as e:
            return self._failed(text, "error", f"{type(e).__name__}: {e}", warnings)
        except Exception as e:  # noqa: BLE001 — a normalizer must never take a call down
            log.exception("normnorm failed")
            return self._failed(text, "error", f"{type(e).__name__}: {e}", warnings)
        self.stats["applied"] += 1
        if out == text:
            out = text  # the very same object: a caller may test for "nothing changed" by identity
        return Prepared(out, True, "", warnings, respelled=respelled)

    def _skipped(self, text: str, reason: str, warnings: tuple[str, ...]) -> Prepared:
        self.stats["skipped"] += 1
        return Prepared(text, False, reason, warnings)

    def _failed(self, text: str, reason: str, error: str, warnings: tuple[str, ...]) -> Prepared:
        self.stats["errors"] += 1
        log.warning("normnorm: %s: %s", reason, error)
        return Prepared(text, False, reason, warnings, error)


class SentenceSplitter:
    """Cuts a stream of text (the tokens of an LLM) into sentences that read the same whole or in pieces.

    The cut is cautious: a full stop after an abbreviation ("ул.", "руб."), an initial or a list number is not the end of a
    sentence, and neither is a full stop before a lowercase word or a digit. A text that goes on without any end for more
    than `max_chars` is cut at the last comma or space, so the synthesizer never waits for the end of an endless sentence.
    The pieces are stripped.

        splitter = SentenceSplitter()
        for token in llm_stream:
            for sentence in splitter.feed(token):
                speak(preparer.prepare(block, sentence).text)
        for sentence in splitter.flush():
            speak(preparer.prepare(block, sentence).text)
    """

    def __init__(self, max_chars: int = 600) -> None:
        self.max_chars = max(40, max_chars)
        self._buffer = ""

    @property
    def pending(self) -> str:
        """What has been fed and not yet returned."""
        return self._buffer

    def feed(self, chunk: str) -> list[str]:
        self._buffer += chunk
        out: list[str] = []
        while (end := sentence_end(self._buffer)) is not None:
            piece, self._buffer = self._buffer[:end].strip(), self._buffer[end:]
            if piece:
                out.append(piece)
        if len(self._buffer) > self.max_chars:
            cut = max(self._buffer.rfind(", ", 0, self.max_chars), self._buffer.rfind("; ", 0, self.max_chars))
            if cut < self.max_chars // 2:
                cut = self._buffer.rfind(" ", 0, self.max_chars)
            if cut > 0:
                piece, self._buffer = self._buffer[: cut + 1].strip(), self._buffer[cut + 1 :]
                if piece:
                    out.append(piece)
        return out

    def flush(self) -> list[str]:
        """The end of the stream: what is left, if anything."""
        rest, self._buffer = self._buffer.strip(), ""
        return [rest] if rest else []
