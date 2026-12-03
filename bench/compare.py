"""Paired comparison on the Google data: how far one system is ahead of another, with a 95 % interval.

python -I compare.py --work DIR --shard FILE [--max-lines N] [--name google_test] [--system normnorm-main]

Scores the saved outputs of a google.py run again (and stops if the totals differ from the saved ones), then resamples
sentences, the same ones for both systems of a pair.
"""
from __future__ import annotations

import argparse
import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
from accuracy import ALL  # noqa: E402
from common import read_json, write_json  # noqa: E402
from google import Lemmas, prepare, read_sentences, score  # noqa: E402

METRICS = ["numeric_form", "numeric_value", "sentences", "sentences_with_numbers"]


def vectors(rows: list[dict]) -> dict[str, tuple[np.ndarray, np.ndarray]]:
    """For every metric the numerator and the denominator, sentence by sentence."""
    numeric = np.array([r["numeric"] for r in rows], dtype=float)
    ok = np.array([r["ok"] for r in rows], dtype=float)
    counted = np.array([r["group"] is not None for r in rows], dtype=float)
    numbers = np.array([r["group"] == "with_numbers" for r in rows], dtype=float)
    return {"numeric_form": (numeric[:, 1], numeric[:, 0]), "numeric_value": (numeric[:, 2], numeric[:, 0]),
            "sentences": (ok * counted, counted), "sentences_with_numbers": (ok * numbers, numbers)}


def main() -> None:
    a = argparse.ArgumentParser()
    a.add_argument("--work", required=True)
    a.add_argument("--shard", required=True)
    a.add_argument("--max-lines", type=int, default=100_007)
    a.add_argument("--name", default="google_test")
    a.add_argument("--system", default="normnorm-main")
    a.add_argument("--rounds", type=int, default=2000)
    args = a.parse_args()
    work = Path(args.work)
    saved = read_json(work / f"{args.name}.json")
    sentences = prepare(read_sentences(Path(args.shard), args.max_lines))
    lemmas = Lemmas()
    found = {}
    for system in [s for s in ALL if s in saved]:
        data = read_json(work / "out" / f"{args.name}.{system}.json")
        result = score(sentences, {r["id"]: r for r in data["results"]}, lemmas)
        for key in ("classes", "plain", "broken", "sentences", "errors"):
            if result[key] != saved[system][key]:
                raise SystemExit(f"{system}: {key} differs from the saved run: {result[key]} != {saved[system][key]}")
        found[system] = vectors(result["rows"])
    print(f"totals of {len(found)} systems reproduced from the saved outputs")

    rng = np.random.default_rng(7)
    picks = rng.integers(0, len(sentences), (args.rounds, len(sentences)))
    table = {}
    base = found[args.system]
    for system, other in found.items():
        if system == args.system:
            continue
        table[system] = {}
        for m in METRICS:
            shares = [v[m][0][picks].sum(1) / v[m][1][picks].sum(1) for v in (base, other)]
            diff = 100 * (shares[0] - shares[1])
            point = 100 * (base[m][0].sum() / base[m][1].sum() - other[m][0].sum() / other[m][1].sum())
            table[system][m] = [float(point), float(np.quantile(diff, 0.025)), float(np.quantile(diff, 0.975))]
        print(f"{args.system} minus {system}: " + ", ".join(
            f"{m} {v[0]:+.1f} [{v[1]:+.1f}; {v[2]:+.1f}]" for m, v in table[system].items()))
    write_json(work / f"{args.name}.compare.{args.system}.json", table)


if __name__ == "__main__":
    main()
