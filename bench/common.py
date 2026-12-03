"""Shared pieces of the benchmark: the comparison rule, the reference sets, small helpers."""
from __future__ import annotations

import json
import subprocess
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
# The ru-normalizr reference sets arrive with pull request #2; until it is merged they are read from its branch.
SETS_REF = "origin/ru-normalizr-import"


def loose(s: str) -> str:
    """Words and digits only: case, "ё", punctuation, quotes and dashes do not count (as in `tests/eval.rs`)."""
    out: list[str] = []
    gap = False
    for c in s.lower():
        c = "е" if c == "ё" else c
        if c.isalnum():
            if gap and out:
                out.append(" ")
            gap = False
            out.append(c)
        else:
            gap = True
    return "".join(out)


def repo_text(rel: str) -> str:
    path = REPO / rel
    if path.exists():
        return path.read_text(encoding="utf-8")
    return subprocess.check_output(["git", "-C", str(REPO), "show", f"{SETS_REF}:{rel}"]).decode("utf-8")


def _lines(rel: str) -> list[str]:
    return [x.rstrip("\r") for x in repo_text(rel).split("\n")]


def _unescape(s: str) -> str:
    out, it = [], iter(s)
    for c in it:
        if c != "\\":
            out.append(c)
            continue
        n = next(it, "\\")
        out.append({"n": "\n", "r": "\r", "t": "\t"}.get(n, n))
    return "".join(out)


def _ru_normalizr(name: str) -> list[dict]:
    cases = []
    for line in _lines(f"eval/ru-normalizr/{name}.tsv"):
        if line and not line.startswith("#"):
            f = line.split("\t")
            cases.append({"id": f"{name}:{f[0]}", "mode": "tts" if f[2] == "tts" else "safe",
                          "text": _unescape(f[3]), "expected": _unescape(f[4])})
    return cases


def _damga() -> list[dict]:
    rows = [x.split("\t") for x in _lines("tests/data/damga_set3.tsv") if x]
    return [{"id": f"damga:{f[0]}", "mode": "tts", "text": f[1], "expected": f[2]} for f in rows]


def _notices() -> list[dict]:
    body = [x for x in _lines("tests/golden/notices.txt") if x.strip() and not x.startswith(("#", "@"))]
    if len(body) % 2:
        raise ValueError("notices.txt: lines must come in pairs")
    return [{"id": f"notices:{i // 2}", "mode": "plain", "text": body[i], "expected": body[i + 1]}
            for i in range(0, len(body), 2)]


def reference_sets() -> list[dict]:
    """Every set says whose "home" it is: who tuned their rules on it."""
    return [
        {"key": "damga", "title": "damga (210)", "home": "NormNorm исправлялся по нему", "cases": _damga()},
        {"key": "rn-modern", "title": "ru-normalizr: абзацы", "home": "тесты ru-normalizr; NormNorm переносил под них правила",
         "cases": _ru_normalizr("modern")},
        {"key": "rn-phones", "title": "ru-normalizr: телефоны", "home": "то же", "cases": _ru_normalizr("phones")},
        {"key": "rn-regressions", "title": "ru-normalizr: регрессии", "home": "то же", "cases": _ru_normalizr("regressions")},
        {"key": "notices", "title": "уведомления NormNorm", "home": "golden-тесты NormNorm", "cases": _notices()},
    ]


def write_json(path: Path, value) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, ensure_ascii=False, indent=1), encoding="utf-8")


def read_json(path: Path):
    return json.loads(path.read_text(encoding="utf-8"))
