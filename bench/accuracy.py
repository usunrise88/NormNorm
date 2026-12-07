"""Accuracy on the small reference sets (every one of them is somebody's home set).

python -I accuracy.py --work DIR --nn-main EXE --models DIR [--systems a,b] [--device cuda]
"""
from __future__ import annotations

import argparse
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import loose, read_json, reference_sets, write_json  # noqa: E402

HERE = Path(__file__).resolve().parent
ALL = ["identity", "normnorm-main", "normnorm-ffi", "ru-normalizr", "rutextnorm", "runorm-small", "runorm-medium", "runorm-big",
       "saarus72"]
# "normnorm-ffi" is NormNorm called from Python through its C interface: measured only when named in --systems


def run_worker(system, inputs: Path, out: Path, args, device=None, passes=1) -> dict:
    device = device or (args.device if system.startswith(("runorm", "saarus")) else "cpu")
    cmd = [sys.executable, "-I", str(HERE / "worker.py"), "--system", system, "--inputs", str(inputs), "--out", str(out),
           "--device", device, "--passes", str(passes), "--nn-main", args.nn_main, "--nn-import", args.nn_import,
           "--models", args.models, "--dtype", args.gpu_dtype if device == "cuda" else "float32"]
    log = out.with_suffix(".log")
    log.parent.mkdir(parents=True, exist_ok=True)
    with log.open("w", encoding="utf-8") as f:
        code = subprocess.run(cmd, stdout=f, stderr=subprocess.STDOUT, env=None).returncode
    if code:
        tail = log.read_text(encoding="utf-8", errors="replace")[-1500:]
        raise RuntimeError(f"{system} failed with code {code}:\n{tail}")
    return read_json(out)


def common_args(a: argparse.ArgumentParser) -> None:
    a.add_argument("--work", required=True)
    a.add_argument("--nn-main", required=True)
    a.add_argument("--nn-import", default=str(HERE.parent), help="NormNorm tree of the \"normnorm-ffi\" system")
    a.add_argument("--models", required=True)
    a.add_argument("--systems", default=",".join(s for s in ALL if s != "normnorm-ffi"))
    a.add_argument("--device", default="cuda", choices=["cpu", "cuda"], help="device for the neural systems")
    a.add_argument("--gpu-dtype", default="float32", choices=["float32", "bfloat16", "float16"],
                   help="saarus72 on the GPU: its float32 weights take 3.3 GB of video memory")


def score(cases, by_id) -> dict:
    exact = good = errors = 0
    flags = {}
    for c in cases:
        r = by_id[c["id"]]
        if r["out"] is None:
            errors += 1
            flags[c["id"]] = False
            continue
        e = r["out"] == c["expected"]
        ok = e or loose(r["out"]) == loose(c["expected"])
        exact += e
        good += ok
        flags[c["id"]] = ok
    return {"total": len(cases), "loose": good, "exact": exact, "errors": errors, "flags": flags}


def main() -> None:
    a = argparse.ArgumentParser()
    common_args(a)
    args = a.parse_args()
    work = Path(args.work)
    sets = reference_sets()
    inputs = work / "sets_inputs.json"
    write_json(inputs, [{"id": c["id"], "mode": c["mode"], "text": c["text"]} for s in sets for c in s["cases"]])

    path = work / "accuracy.json"
    table = read_json(path) if path.exists() else {}
    for system in args.systems.split(","):
        data = run_worker(system, inputs, work / "out" / f"sets.{system}.json", args)
        by_id = {r["id"]: r for r in data["results"]}
        table[system] = {s["key"]: score(s["cases"], by_id) for s in sets}
        write_json(path, table)
        print(system, {k: f"{v['loose']}/{v['total']}" + (f" err {v['errors']}" if v["errors"] else "") for k, v in table[system].items()}, flush=True)


if __name__ == "__main__":
    main()
