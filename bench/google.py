"""The Russian part of the Google text normalization data (Sproat & Jaitly, CC BY-SA 4.0): cleaning and scoring.

python -I google.py --shard FILE [--max-lines N] --work DIR --nn-main ... (see accuracy.py)

The cleaning rules were written on the development shard `output-00090-of-00100`. The test split is the one of the
paper: the first 100,007 lines of `output-00099-of-00100`. Its failures are not to be read while rules are being fixed.
"""
from __future__ import annotations

import argparse
import random
import re
import sys
from collections import defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from accuracy import common_args, run_worker  # noqa: E402
from common import loose, read_json, write_json  # noqa: E402

NUMERIC = ["CARDINAL", "ORDINAL", "DATE", "TIME", "DECIMAL", "FRACTION", "MEASURE", "MONEY"]
CONVENTIONAL = ["LETTERS", "VERBATIM", "TELEPHONE", "DIGIT", "ELECTRONIC"]
# References that are wrong for a whole family of inputs, found on the development shard: (class, input, reading).
# "— М.: Наука, 1981. — 432 с." is a page count, and the reference reads it as seconds; "1st" is read as stones.
BROKEN = [("MEASURE", re.compile(r"\d ?с\.?$"), re.compile(r"секунд[а-я]*$")),
          ("MEASURE", re.compile(r"\d ?st\.?$"), re.compile(r"стоун[а-я]*$"))]
NO_SPACE_BEFORE = set(".,;:!?)]}»…")
NO_SPACE_AFTER = set("([{«")
ONE = {"один", "одна", "одно", "одну", "одной", "одного", "одному", "одним", "одном"}
SCALE = re.compile(r"(тысяч|миллион|миллиард|триллион)[а-я]*")
WHOLE = re.compile(r"цел(ая|ой|ую|ых|ым|ыми|ое|ого|ому|ом)")


def kept(words: list[str]) -> list[int]:
    """The comparison rule on top of `loose`, applied to the reference and to every system alike, drops two words that
    are matters of taste: "целых и пять десятых" = "целых пять десятых", "одна тысяча" = "тысяча". Returns positions."""
    out = []
    for i, w in enumerate(words):
        if w == "и" and i and WHOLE.fullmatch(words[i - 1]):
            continue
        if w in ONE and i + 1 < len(words) and SCALE.fullmatch(words[i + 1]):
            continue
        out.append(i)
    return out


def neutral(s: str) -> list[str]:
    words = loose(s).split()
    return [words[i] for i in kept(words)]


def read_sentences(path: Path, max_lines: int) -> list[list[tuple[str, str, str]]]:
    sentences, current = [], []
    with path.open(encoding="utf-8") as f:
        for n, line in enumerate(f):
            if max_lines and n >= max_lines:
                break
            parts = line.rstrip("\n").split("\t")
            if parts[0] == "<eos>":
                if current:
                    sentences.append(current)
                current = []
            elif len(parts) == 3:
                current.append((parts[0], parts[1], parts[2]))
    return sentences  # an unfinished last sentence is dropped


def detokenize(inputs: list[str]) -> str:
    out, glue, quote_open = "", True, False
    for tok in inputs:
        if tok == "-":  # the data splits "из-за" into three tokens; dashes between words are "—"
            out, glue = out + tok, True
            continue
        if tok == '"':
            out += tok if (quote_open or glue) else " " + tok
            glue, quote_open = not quote_open, not quote_open
            continue
        if glue or (len(tok) == 1 and tok in NO_SPACE_BEFORE):
            out += tok
        else:
            out += " " + tok
        glue = len(tok) == 1 and tok in NO_SPACE_AFTER
    return out


def prepare(sentences) -> list[dict]:
    prepared = []
    for n, sentence in enumerate(sentences):
        tokens = []
        for cls, inp, gold in sentence:
            kind, expected = "scored", gold
            if gold == "<self>":
                expected = inp
            if "_trans" in gold or "_latin" in gold:  # latin spelled in Cyrillic letter by letter: nobody else does that
                kind, expected = "latin", ""
            elif any(c == cls and i.search(inp) and r.search(gold) for c, i, r in BROKEN):
                kind = "broken"
            else:
                expected = " ".join(w.removesuffix("_letter") for w in expected.split() if w != "sil")
                if not neutral(expected):
                    # punctuation and silent dashes; a number or a word whose reading is "sil" is a broken reference
                    kind, expected = ("unusable" if cls != "PUNCT" and any(c.isalnum() for c in inp) else "silent"), ""
            tokens.append({"cls": cls, "input": inp, "expected": expected, "kind": kind,
                           "self": gold == "<self>"})
        prepared.append({"id": f"g{n}", "mode": "plain", "text": detokenize([t[1] for t in sentence]), "tokens": tokens})
    return prepared


class Lemmas:
    """Dictionary forms, to tell a wrong value ("семьдесят" for "семь") from a wrong case ("семи" for "семь")."""

    def __init__(self) -> None:
        import pymorphy3

        self.morph = pymorphy3.MorphAnalyzer()
        self.cache: dict[str, str] = {}

    def __call__(self, word: str) -> str:
        found = self.cache.get(word)
        if found is None:
            parses = self.morph.parse(word)
            numeric = [p for p in parses if p.tag.POS == "NUMR" or "Anum" in p.tag]
            found = self.cache[word] = (numeric or parses)[0].normal_form.replace("ё", "е")
        return found


def aligned(expected: list[str], got: list[str]) -> list[int | None]:
    """For every expected word, the position of the equal word of the output it is aligned with: the longest common
    subsequence; among equally long ones the one with the most adjacent pairs, then with the longest words. (`difflib`
    is not enough: it can tie a single letter far ahead and lose everything in between.)"""
    if expected == got:
        return list(range(len(expected)))
    where: list[int | None] = [None] * len(expected)
    unit, step, no = 10**12, 10**6, -1
    best = [[0] * (len(got) + 1) for _ in range(len(expected) + 1)]  # any alignment of expected[:i] and got[:j]
    pair = [[no] * (len(got) + 1) for _ in range(len(expected) + 1)]  # the same, ending with a matched i-1, j-1
    for i in range(1, len(expected) + 1):
        for j in range(1, len(got) + 1):
            if expected[i - 1] == got[j - 1]:
                adjacent = pair[i - 1][j - 1]
                pair[i][j] = unit + len(got[j - 1]) + max(best[i - 1][j - 1], adjacent + step if adjacent != no else no)
            best[i][j] = max(pair[i][j], best[i - 1][j], best[i][j - 1])
    i, j, must = len(expected), len(got), False
    while i and j:
        if must or best[i][j] == pair[i][j]:
            where[i - 1] = j - 1
            previous = pair[i - 1][j - 1]
            must = previous != no and pair[i][j] == unit + len(got[j - 1]) + previous + step
            i, j = i - 1, j - 1
        elif best[i][j] == best[i - 1][j]:
            i -= 1
        else:
            j -= 1
    return where


def token_hits(spans, where) -> list[bool]:
    hits = []
    for start, end in spans:
        pos = where[start:end]
        hits.append(all(p is not None for p in pos) and pos[-1] - pos[0] == len(pos) - 1)
    return hits


def score(sentences: list[dict], by_id: dict, lemmas: Lemmas) -> dict:
    per_class = defaultdict(lambda: [0, 0, 0])  # tokens, right form, right dictionary forms
    plain = [0, 0]  # Cyrillic words the reference leaves alone, and how many of them survived
    broken = [0, 0]  # tokens with a known wrong reference, and how many a system reads the same wrong way
    exact = defaultdict(lambda: [0, 0])  # sentence sets
    errors, ratios, rows = 0, [], []
    for s in sentences:
        row = {"numeric": [0, 0, 0], "group": None, "ok": False}  # for paired comparison of two systems
        rows.append(row)
        r = by_id[s["id"]]
        out = r["out"]
        if out is None:
            errors += 1
            out = ""
        raw, owner, scored = [], [], []
        for t in s["tokens"]:
            if t["kind"] != "scored":
                continue
            w = loose(t["expected"]).split()
            raw += w
            owner += [len(scored)] * len(w)
            scored.append(t)
        keep = kept(raw)  # over the whole sentence: the two words of a convention may sit in different tokens
        words = [raw[i] for i in keep]
        spans, meta = [], []
        for n, t in enumerate(scored):
            pos = [k for k, i in enumerate(keep) if owner[i] == n]
            if pos:
                spans.append((pos[0], pos[-1] + 1))
                meta.append(t)
        got = neutral(out)
        form = token_hits(spans, aligned(words, got)) if words else []
        value = token_hits(spans, aligned([lemmas(w) for w in words], [lemmas(w) for w in got])) if words else []
        for t, f, v in zip(meta, form, value):
            c = per_class[t["cls"]]
            c[0] += 1
            c[1] += f
            c[2] += f or v
            if t["cls"] in NUMERIC:
                row["numeric"] = [a + b for a, b in zip(row["numeric"], (1, f, f or v))]
            if t["cls"] == "PLAIN" and t["self"] and re.fullmatch(r"[А-Яа-яЁё-]+", t["input"]):
                plain[0] += 1
                plain[1] += f
        for t in s["tokens"]:
            if t["kind"] == "broken":  # not scored; counted to show who agrees with the wrong reading
                broken[0] += 1
                broken[1] += f" {loose(t['expected'])} " in f" {loose(out)} "
        if any(t["kind"] in ("latin", "unusable", "broken") for t in s["tokens"]):
            continue
        classes = {t["cls"] for t in s["tokens"]}
        groups = []
        if classes <= {"PLAIN", "PUNCT", *NUMERIC}:
            groups.append("with_numbers" if classes & set(NUMERIC) else "plain_only")
        groups.append("all")
        ok = words == got
        for g in groups:
            exact[g][0] += 1
            exact[g][1] += ok
        ratios.append(ok)
        row["group"], row["ok"] = groups[0], ok
    return {"classes": dict(per_class), "plain": plain, "broken": broken, "sentences": dict(exact), "errors": errors,
            "ok_vector": [int(x) for x in ratios], "rows": rows}


def bootstrap(ok: list[int], rounds: int = 1000, seed: int = 7) -> tuple[float, float]:
    """95 % confidence interval of a share, by resampling sentences."""
    rng = random.Random(seed)
    n = len(ok)
    shares = sorted(sum(rng.choices(ok, k=n)) / n for _ in range(rounds))
    return shares[int(rounds * 0.025)], shares[int(rounds * 0.975)]


def main() -> None:
    a = argparse.ArgumentParser()
    common_args(a)
    a.add_argument("--shard", required=True)
    a.add_argument("--max-lines", type=int, default=100_007)
    a.add_argument("--name", default="google_test")
    args = a.parse_args()
    work = Path(args.work)
    sentences = prepare(read_sentences(Path(args.shard), args.max_lines))
    inputs = work / f"{args.name}_inputs.json"
    write_json(inputs, [{k: s[k] for k in ("id", "mode", "text")} for s in sentences])
    kinds = defaultdict(int)
    for s in sentences:
        for t in s["tokens"]:
            kinds[t["kind"]] += 1
    path = work / f"{args.name}.json"
    table = read_json(path) if path.exists() else {}
    table["_data"] = {"shard": Path(args.shard).name, "max_lines": args.max_lines, "sentences": len(sentences),
                      "tokens": dict(kinds)}
    write_json(path, table)
    print(table["_data"], flush=True)
    lemmas = Lemmas()
    for system in args.systems.split(","):
        data = run_worker(system, inputs, work / "out" / f"{args.name}.{system}.json", args)
        result = score(sentences, {r["id"]: r for r in data["results"]}, lemmas)
        result["ci_all"] = bootstrap(result.pop("ok_vector"))
        result.pop("rows")
        result["run"] = data["meta"]
        table = read_json(path)
        table[system] = result
        write_json(path, table)
        num = [sum(result["classes"].get(c, [0, 0, 0])[i] for c in NUMERIC) for i in range(3)]
        print(f"{system}: numeric form {num[1]}/{num[0]}, value {num[2]}/{num[0]}, plain kept {result['plain'][1]}/{result['plain'][0]}, "
              f"sentences {result['sentences'].get('all')}, errors {result['errors']}, {sum(data['meta']['passes_sec']):.0f} s", flush=True)


if __name__ == "__main__":
    main()
