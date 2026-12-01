#!/usr/bin/env python3
"""Runs the normalizer over a public-domain book corpus: speed, crashes and a hash gate on the output.

The corpus is the one ru-normalizr benchmarks on (books from the Russian Wikisource, public domain; see corpus/MANIFEST.json).
It is not stored in this repository: it is downloaded on demand into eval/corpus/data/ (ignored by git) and verified by SHA-256.

    python eval/corpus.py                    # download if needed, run, compare the output hashes
    python eval/corpus.py --update           # accept the current output: rewrite corpus/hashes.json
    python eval/corpus.py --source DIR       # use already downloaded books (e.g. a clone of ru-normalizr/benchmarks/corpus)
    python eval/corpus.py --only 05 06       # only books whose file name starts with these prefixes

A changed hash is not a failure by itself: it means the normalization of that book changed. The previous output is kept in
eval/corpus/data/out/, so the difference can be inspected line by line before accepting it with --update.
Only the standard library is used.
"""

import argparse
import hashlib
import json
import shutil
import subprocess
import sys
import time
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
CORPUS = HERE / "corpus"
DATA = CORPUS / "data"
COMMIT = "7c76a6acc1e585dbdb6dbfd7b89836883a51966a"
BASE_URL = f"https://raw.githubusercontent.com/NickZaitsev/ru-normalizr/{COMMIT}/benchmarks/corpus"


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def fetch(name: str, digest: str, source: Path | None) -> Path:
    target = (source or DATA) / name
    if not target.exists():
        if source:
            sys.exit(f"{target} does not exist")
        DATA.mkdir(parents=True, exist_ok=True)
        print(f"downloading {name} ...", flush=True)
        with urllib.request.urlopen(f"{BASE_URL}/{name}") as response, open(target, "wb") as f:
            shutil.copyfileobj(response, f)
    if sha256(target) != digest:
        sys.exit(f"{target}: SHA-256 does not match the manifest (line endings changed or an incomplete download)")
    return target


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--source", type=Path, help="directory with the books")
    parser.add_argument("--only", nargs="*", default=[], help="file name prefixes to run")
    parser.add_argument("--update", action="store_true", help="accept the current output hashes")
    parser.add_argument("--binary", type=Path, default=ROOT / "target" / "release" / ("normnorm.exe" if sys.platform == "win32" else "normnorm"))
    args = parser.parse_args()
    if not args.binary.exists():
        sys.exit(f"{args.binary} not found: run `cargo build --release` first")

    works = json.loads((CORPUS / "MANIFEST.json").read_text(encoding="utf-8"))["works"]
    hashes_path = CORPUS / "hashes.json"
    known = json.loads(hashes_path.read_text(encoding="utf-8")) if hashes_path.exists() else {}
    out_dir = DATA / "out"
    out_dir.mkdir(parents=True, exist_ok=True)

    changed, total_chars, total_time = [], 0, 0.0
    print(f"{'book':52} {'chars':>11} {'time, s':>8} {'Mchar/s':>8}  output")
    for work in works:
        name = work["plain_text_file"]
        if args.only and not any(name.startswith(p) for p in args.only):
            continue
        book = fetch(name, work["verification"]["sha256"], args.source)
        out = out_dir / name
        new = out.with_suffix(".new")
        start = time.perf_counter()
        subprocess.run([str(args.binary), "-f", str(book), "-o", str(new)], check=True)
        elapsed = time.perf_counter() - start
        digest = sha256(new)
        previous = known.get(name)
        if previous is None:
            status = "new"
        elif previous == digest:
            status = "same"
        else:
            status = "CHANGED"
            changed.append(name)
        # keep the accepted output for diffing: replace it only when it is the same, new or accepted
        if status != "CHANGED" or args.update:
            new.replace(out)
        known_value = digest if args.update or previous is None else previous
        known[name] = known_value
        chars = work["verification"]["characters"]
        total_chars += chars
        total_time += elapsed
        print(f"{name:52} {chars:>11,} {elapsed:>8.2f} {chars / elapsed / 1e6:>8.1f}  {status}")

    if total_time:
        print(f"{'total':52} {total_chars:>11,} {total_time:>8.2f} {total_chars / total_time / 1e6:>8.1f}")
    if args.update or not hashes_path.exists():
        hashes_path.write_text(json.dumps(known, indent=2, sort_keys=True) + "\n", encoding="utf-8", newline="\n")
        print(f"hashes written to {hashes_path.relative_to(ROOT)}")
    if changed and not args.update:
        print(f"\noutput changed for {len(changed)} book(s); compare data/out/<book> with data/out/<book>.new, then --update to accept")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
