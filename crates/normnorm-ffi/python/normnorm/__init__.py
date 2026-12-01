"""NormNorm: Russian text normalization for speech synthesis.

A thin layer over the shared library of the `normnorm-ffi` crate. Every call into the library releases the GIL, so it is safe
and cheap to call from a threaded or asynchronous service; a `Normalizer` is immutable and may be shared between threads.

    from normnorm import Normalizer

    n = Normalizer(agreement="fix", speaker="female", skip_markup=True)
    n.normalize("Понял, ваша заявка принят. Долг 5 руб. по {contract}.")

Settings are the keyword arguments of `Normalizer` (or one dict): booleans, strings, a list for `agreement_rules`, a dict for
`dictionary` (source -> reading) and `lexicon` (word -> respelling). A mistake raises `SettingsError` with what was meant; a
fault inside the library raises `NormNormError`: the caller decides whether to use the original text.
"""

from __future__ import annotations

import ctypes
import json
import os
import sys
from dataclasses import dataclass, field
from typing import Any, Iterable, Mapping, Optional, Sequence

__all__ = ["Normalizer", "Result", "Edit", "Issue", "NormNormError", "SettingsError", "TextTooLong", "sentence_end", "version"]

# the dictionary of the build, kept in step with crates/normnorm-ffi (VERSION)
_CODES = {1: "the text is not valid UTF-8", 2: "internal error in the library", 3: "the text is too long", 4: "no normalizer"}


class NormNormError(Exception):
    """The library could not process the text."""


class SettingsError(NormNormError, ValueError):
    """The settings were not accepted."""


class TextTooLong(NormNormError):
    """The text is longer than `max_bytes`."""


class _Buf(ctypes.Structure):
    _fields_ = [("ptr", ctypes.POINTER(ctypes.c_uint8)), ("len", ctypes.c_size_t), ("cap", ctypes.c_size_t)]


def _library_names() -> list[str]:
    if sys.platform == "win32":
        return ["normnorm_ffi.dll"]
    if sys.platform == "darwin":
        return ["libnormnorm_ffi.dylib"]
    return ["libnormnorm_ffi.so"]


def _load() -> ctypes.CDLL:
    here = os.path.dirname(os.path.abspath(__file__))
    candidates = [os.environ.get("NORMNORM_LIB", "")]
    candidates += [os.path.join(here, name) for name in _library_names()]
    for path in filter(None, candidates):
        if os.path.exists(path):
            lib = ctypes.CDLL(path)  # CDLL, not PyDLL: the GIL is released during the call
            break
    else:
        raise ImportError(f"the NormNorm library is not found: put it next to {here} or set NORMNORM_LIB (tried {candidates})")
    lib.nn_version.restype = ctypes.c_char_p
    lib.nn_new.restype = ctypes.c_void_p
    lib.nn_new.argtypes = [ctypes.c_char_p, ctypes.c_size_t, ctypes.POINTER(_Buf)]
    lib.nn_free.argtypes = [ctypes.c_void_p]
    lib.nn_buf_free.argtypes = [_Buf]
    for name in ("nn_normalize", "nn_process"):
        fn = getattr(lib, name)
        fn.restype = ctypes.c_int
        fn.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_size_t, ctypes.c_char_p, ctypes.c_size_t, ctypes.POINTER(_Buf)]
    lib.nn_sentence_end.restype = ctypes.c_int64
    lib.nn_sentence_end.argtypes = [ctypes.c_char_p, ctypes.c_size_t]
    return lib


_lib = _load()


def version() -> str:
    """The version of the library and of its dictionary."""
    return _lib.nn_version().decode("ascii")


def _take(buf: _Buf) -> bytes:
    try:
        return ctypes.string_at(buf.ptr, buf.len) if buf.ptr else b""
    finally:
        _lib.nn_buf_free(buf)


def _escape(value: str) -> str:
    return value.replace("\\", "\\\\").replace("\n", "\\n").replace("\t", "\\t").replace("\r", "")


def _encode(key: str, value: Any) -> str:
    if isinstance(value, bool):
        return "true" if value else "false"
    if value is None:
        return "none"
    if isinstance(value, Mapping):
        if key == "lexicon":
            return _escape("\n".join(f"{word}\t{respelling}" for word, respelling in value.items()))
        return _escape("\n".join(f"{source}={reading}" for source, reading in value.items()))
    if isinstance(value, (list, tuple, set, frozenset)):
        return ",".join(str(v) for v in value)
    if isinstance(value, str) and key in ("dictionary", "lexicon"):
        return _escape(value)
    return str(value)


def _settings_text(settings: Mapping[str, Any]) -> str:
    lines = []
    for key, value in settings.items():
        if "=" in key or "\n" in key:
            raise SettingsError(f"bad setting name {key!r}")
        lines.append(f"{key}={_encode(key, value)}")
    return "\n".join(lines)


@dataclass(frozen=True)
class Edit:
    stage: str  # core | agreement | grammar | orthoepy
    rule: str
    before: str
    after: str
    confidence: float


@dataclass(frozen=True)
class Issue:
    rule: str
    message: str
    suggestion: Optional[str]
    candidates: tuple[str, ...]
    confidence: float


@dataclass(frozen=True)
class Result:
    #: the text for the synthesizer
    text: str
    #: the text after the agreement and grammar stages, before orthoepy: the reference for checking recognition against
    source_text: str
    edits: tuple[Edit, ...] = ()
    #: findings that were not applied (several candidates, or the stage only checks)
    issues: tuple[Issue, ...] = ()
    #: places a rule looked at and left alone
    skipped: tuple[Edit, ...] = ()
    warnings: tuple[str, ...] = ()

    @property
    def changed(self) -> bool:
        return bool(self.edits)


class Normalizer:
    """A normalizer with fixed settings. Cheap to keep, thread-safe, reusable for any number of texts."""

    def __init__(self, settings: Optional[Mapping[str, Any]] = None, **kwargs: Any) -> None:
        merged = {**(settings or {}), **kwargs}
        text = _settings_text(merged).encode("utf-8")
        err = _Buf()
        self._handle = _lib.nn_new(text, len(text), ctypes.byref(err))
        if not self._handle:
            raise SettingsError(_take(err).decode("utf-8", "replace") or "settings were not accepted")
        self.settings = dict(merged)

    def __del__(self) -> None:
        handle, self._handle = getattr(self, "_handle", None), None
        if handle and _lib is not None:
            _lib.nn_free(handle)

    def _call(self, fn: Any, text: str, protect: Iterable[str]) -> bytes:
        if not isinstance(text, str):
            raise TypeError(f"text must be str, not {type(text).__name__}")
        data = text.encode("utf-8", "replace")
        pieces = b"\0".join(p.encode("utf-8", "replace") for p in protect if p and "\0" not in p)
        out = _Buf()
        code = fn(self._handle, data, len(data), pieces, len(pieces), ctypes.byref(out))
        if code != 0:
            _take(out)
            error = TextTooLong if code == 3 else NormNormError
            raise error(_CODES.get(code, f"error {code}"))
        return _take(out)

    def normalize(self, text: str, protect: Sequence[str] = ()) -> str:
        """The text for the synthesizer. `protect`: strings that must come out exactly as they are, wherever they occur."""
        if not isinstance(text, str):
            raise TypeError(f"text must be str, not {type(text).__name__}")
        if not text:
            return text
        return self._call(_lib.nn_normalize, text, protect).decode("utf-8")

    def process(self, text: str, protect: Sequence[str] = ()) -> Result:
        """Like `normalize`, with what every stage did: edits, findings, skipped places."""
        if not isinstance(text, str):
            raise TypeError(f"text must be str, not {type(text).__name__}")
        if not text:
            return Result(text, text)
        raw = json.loads(self._call(_lib.nn_process, text, protect))
        edit = lambda e: Edit(e["stage"], e["rule"], e["before"], e["after"], e["confidence"])  # noqa: E731
        return Result(
            text=raw["text"],
            source_text=raw["source_text"],
            edits=tuple(map(edit, raw["edits"])),
            issues=tuple(Issue(i["rule"], i["message"], i["suggestion"], tuple(i["candidates"]), i["confidence"]) for i in raw["issues"]),
            skipped=tuple(map(edit, raw["skipped"])),
            warnings=tuple(w["message"] for w in raw["warnings"]),
        )


def sentence_end(text: str) -> Optional[int]:
    """The index in `text` just after its first complete sentence, or None while it holds none: the stream has to go on.

    A full stop after an abbreviation ("ул.", "руб.", "т. д."), an initial or a list number does not end a sentence, and
    a lowercase word or a digit after it means the sentence goes on.
    """
    data = text.encode("utf-8", "replace")
    end = _lib.nn_sentence_end(data, len(data))
    return None if end < 0 else int(end)
