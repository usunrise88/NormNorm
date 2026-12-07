"""Speed, memory and size on disk. Run it on an otherwise idle machine, after the accuracy runs.

python -I speed.py --work DIR --inputs sentences.json --nn-main EXE --nn-latency EXE --models DIR

`--inputs` is a file of the worker's input format (google.py leaves `google_test_inputs.json` in its work directory);
every k-th sentence of it makes the sample. `--nn-latency` is the binary of `bench/latency`. With `--systems` only
those are measured, and their figures are added to the ones already in speed.json.
"""
from __future__ import annotations

import argparse
import os
import statistics
import subprocess
import sys
import time
from importlib import metadata
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import saarus  # noqa: E402
from accuracy import common_args, run_worker  # noqa: E402
from common import read_json, write_json  # noqa: E402
from worker import ffi_library, peak_rss_mb  # noqa: E402

RULES = ["ru-normalizr", "rutextnorm"]
RUNORM = ["runorm-small", "runorm-medium", "runorm-big"]
NEURAL = [*RUNORM, "saarus72"]
PHRASE = "Тест 5 руб."
LONG = 300_000


def percentile(values: list[float], q: float) -> float:
    ordered = sorted(values)
    return ordered[min(len(ordered) - 1, int(q * len(ordered)))]


def summary(seconds: list[float], chars: int) -> dict:
    total = sum(seconds)
    return {"calls": len(seconds), "p50_ms": percentile(seconds, 0.5) * 1e3, "p95_ms": percentile(seconds, 0.95) * 1e3,
            "mean_ms": total / len(seconds) * 1e3, "total_sec": total, "chars_per_sec": chars / total}


def rust_latency(exe: str, texts: list[str], work: Path, name: str, passes: int) -> dict:
    lines = work / f"{name}.txt"
    lines.write_text("".join(t.replace("\n", " ") + "\n" for t in texts), encoding="utf-8")
    result = work / f"{name}.out"
    with result.open("w", encoding="utf-8") as f:
        p = subprocess.Popen([exe, str(lines), str(passes)], stdout=f)
        if p.wait():
            raise RuntimeError(f"{exe} failed with code {p.returncode}")
    rows = [x.split() for x in result.read_text(encoding="utf-8").splitlines()]
    times = [int(x) / 1e9 for x in rows[-1][1:]]
    peak = peak_rss_mb(p._handle) if os.name == "nt" else peak_rss_mb(p)
    return {"load_sec": int(rows[0][1]) / 1e9, "peak_rss_mb": peak, "times": times,
            "passes_sec": [sum(int(x) for x in r[1:]) / 1e9 for r in rows[1:]]}


def cold_start(command: list[str], stdin: bytes | None, repeats: int, env: dict | None = None) -> float:
    """Median wall time of a fresh process that normalizes one short phrase; one unmeasured run goes first."""
    times = []
    for n in range(repeats + 1):
        t = time.perf_counter()
        subprocess.run(command, input=stdin, check=True, capture_output=True, env={**os.environ, **(env or {})})
        if n:
            times.append(time.perf_counter() - t)
    return statistics.median(times)


def cold_commands(args) -> dict:
    scripts = Path(args.work) / "cold"
    scripts.mkdir(parents=True, exist_ok=True)

    def python(name: str, code: str) -> list[str]:
        """A script file, not `-c`: on Windows the same code passed on the command line was seen to start 10x slower."""
        path = scripts / f"{name.replace(':', '_')}.py"
        path.write_text(code + "\n", encoding="utf-8")
        return [sys.executable, "-I", str(path)]

    tree = Path(args.nn_import)
    binding = (f"import os,sys; os.environ['NORMNORM_LIB']={str(ffi_library(tree))!r}; "
               f"sys.path.insert(0,{str(tree / 'crates/normnorm-ffi/python')!r}); import normnorm; "
               f"normnorm.Normalizer().normalize({PHRASE!r})")
    ru = f"import ru_normalizr as r; r.Normalizer(r.NormalizeOptions.tts()).normalize({PHRASE!r})"
    found = {
        "python": (python("python", "pass"), None, 10, None),
        "normnorm-main": ([args.nn_main], PHRASE.encode("utf-8"), 10, None),
        "ru-normalizr": (python("ru-normalizr", ru), None, 10, None),
        "rutextnorm": (python("rutextnorm", f"import rutextnorm; rutextnorm.normalize_russian({PHRASE!r})"), None, 10, None),
    }
    if ffi_library(tree).exists():
        found["normnorm-ffi"] = (python("normnorm-ffi", binding), None, 10, None)
    offline = {"HF_HUB_OFFLINE": "1", "HF_HUB_DISABLE_TELEMETRY": "1"}
    models = str(Path(args.models).resolve())
    for system in NEURAL:
        for device in ("cuda", "cpu"):
            if system == "saarus72":
                dtype = args.gpu_dtype if device == "cuda" else "float32"
                code = (f"import argparse,sys; sys.path.insert(0,{str(Path(__file__).resolve().parent)!r}); import saarus; "
                        f"a=argparse.Namespace(models={models!r}, device={device!r}, dtype={dtype!r}); "
                        f"saarus.system(saarus.DEMO_MAX_NEW_TOKENS)(a)('plain', {PHRASE!r})")
            else:
                code = (f"from runorm import RUNorm; m=RUNorm(); m.load(model_size={system.split('-')[1]!r}, "
                        f"device={device!r}, workdir={models!r}); m.norm({PHRASE!r})")
            env = offline | ({"CUDA_VISIBLE_DEVICES": ""} if device == "cpu" else {})
            found[f"{system}:{device}"] = (python(f"{system}:{device}", code), None, 3, env)
    return found


def dist_closure(name: str) -> dict[str, int]:
    """Installed size of a package and of everything it requires (without extras)."""
    from packaging.requirements import Requirement
    from packaging.utils import canonicalize_name

    sizes, queue = {}, [name]
    while queue:
        key = canonicalize_name(queue.pop())
        if key in sizes:
            continue
        try:
            dist = metadata.distribution(key)
        except metadata.PackageNotFoundError:
            continue
        paths = {Path(dist.locate_file(f)) for f in dist.files or []}
        sizes[key] = sum(p.stat().st_size for p in paths if p.is_file() and "__pycache__" not in p.parts)
        for line in dist.requires or []:
            r = Requirement(line)
            if r.marker is None or r.marker.evaluate({"extra": ""}):
                queue.append(r.name)
    return sizes


def model_bytes(models: Path, repo: str) -> int:
    """Files of the published revision (the one with pytorch_model.bin) of a model in the Hugging Face cache."""
    for snapshot in (models / f"models--RUNorm--{repo}" / "snapshots").iterdir():
        if (snapshot / "pytorch_model.bin").exists():
            return sum(p.stat().st_size for p in snapshot.iterdir() if p.is_file())
    raise FileNotFoundError(repo)


def installed(*packages: str) -> dict:
    closure = {}
    for package in packages:
        closure |= dist_closure(package)
    return {"packages_bytes": sum(closure.values()), "largest": sorted(closure.items(), key=lambda x: -x[1])[:5],
            "packages": len(closure)}


def sizes(args, wanted) -> dict:
    found = {}
    if wanted("normnorm-main"):
        found["normnorm-main"] = {"program_bytes": Path(args.nn_main).stat().st_size}
    if wanted("normnorm-ffi") and ffi_library(Path(args.nn_import)).exists():
        found["normnorm-ffi"] = {"program_bytes": ffi_library(Path(args.nn_import)).stat().st_size}
    for system in RULES:
        if wanted(system):
            found[system] = installed(system)
    models = Path(args.models)
    if any(map(wanted, RUNORM)):
        found["runorm"] = installed("runorm")
        shared = model_bytes(models, "RUNorm-tagger") + model_bytes(models, "RUNorm-kirillizator")
        for system in filter(wanted, RUNORM):
            found[system] = {"weights_bytes": shared + model_bytes(models, f"RUNorm-normalizer-{system.split('-')[1]}")}
    if wanted("saarus72"):
        weights = (saarus.folder(args.models) / "model").iterdir()
        found["saarus72"] = installed("torch", "transformers") | {
            "weights_bytes": sum(p.stat().st_size for p in weights if p.is_file())}
    return found


def main() -> None:
    a = argparse.ArgumentParser()
    common_args(a)
    a.add_argument("--inputs", required=True)
    a.add_argument("--nn-latency", required=True)
    a.add_argument("--sample", type=int, default=500)
    a.add_argument("--only", default="", help="comma-separated parts: latency,long,cold,sizes")
    a.set_defaults(systems="")
    args = a.parse_args()
    chosen = set(filter(None, args.systems.split(",")))

    def wanted(system: str) -> bool:
        return not chosen or system in chosen
    parts = set(filter(None, args.only.split(","))) or {"latency", "long", "cold", "sizes"}
    work = Path(args.work)
    path = work / "speed.json"
    table = read_json(path) if path.exists() else {}

    everything = read_json(Path(args.inputs))
    step = max(1, len(everything) // args.sample)
    sample = [{"id": c["id"], "mode": "plain", "text": c["text"]} for c in everything[::step][: args.sample]]
    inputs = work / "speed_inputs.json"
    write_json(inputs, sample)
    chars = sum(len(c["text"]) for c in sample)
    table["_sample"] = {"sentences": len(sample), "chars": chars, "every": step}

    rules = RULES + (["normnorm-ffi"] if ffi_library(Path(args.nn_import)).exists() else [])

    def save() -> None:
        write_json(path, table)

    if "latency" in parts:
        if wanted("normnorm-main"):
            run = rust_latency(args.nn_latency, [c["text"] for c in sample], work, "speed_rust", 5)
            table["latency:normnorm-main:cpu"] = summary(run.pop("times"), chars) | run
            save()
        jobs = [(s, "cpu", 5) for s in rules] + [(s, d, 1) for s in NEURAL for d in ("cuda", "cpu")]
        for system, device, passes in [j for j in jobs if wanted(j[0])]:
            data = run_worker(system, inputs, work / "out" / f"speed.{system}.{device}.json", args, device, passes)
            row = summary([r["sec"] for r in data["results"]], chars) | data["meta"]
            row["errors"] = sum(r["error"] is not None for r in data["results"])
            table[f"latency:{system}:{device}"] = row
            save()
            print(f"{system} [{device}]: p50 {row['p50_ms']:.3f} ms, p95 {row['p95_ms']:.3f} ms, {row['chars_per_sec']:.0f} chars/s", flush=True)

    if "long" in parts:
        text = ""
        while len(text) < LONG:
            text += " ".join(c["text"] for c in sample) + " "
        text = text[:LONG]
        if wanted("normnorm-main"):
            run = rust_latency(args.nn_latency, [text], work, "speed_long_rust", 5)
            table["long:normnorm-main"] = {"chars": LONG, "sec": statistics.median(run["passes_sec"]),
                                           "peak_rss_mb": run["peak_rss_mb"]}
            save()
        long_inputs = work / "speed_long.json"
        write_json(long_inputs, [{"id": "long", "mode": "plain", "text": text}])
        for system in filter(wanted, rules):
            data = run_worker(system, long_inputs, work / "out" / f"speed_long.{system}.json", args, "cpu", 3)
            table[f"long:{system}"] = {"chars": LONG, "sec": statistics.median(data["meta"]["passes_sec"]),
                                       "peak_rss_mb": data["meta"]["peak_rss_mb"], "error": data["results"][0]["error"]}
            save()
            print(f"long {system}: {table[f'long:{system}']}", flush=True)

    if "cold" in parts:
        for name, (command, stdin, repeats, env) in cold_commands(args).items():
            if name != "python" and not wanted(name.split(":")[0]):
                continue
            table[f"cold:{name}"] = {"sec": cold_start(command, stdin, repeats, env), "repeats": repeats}
            save()
            print(f"cold {name}: {table[f'cold:{name}']['sec']:.3f} s", flush=True)

    if "sizes" in parts:
        table["sizes"] = table.get("sizes", {}) | sizes(args, wanted)
        save()
        print(table["sizes"], flush=True)


if __name__ == "__main__":
    main()
