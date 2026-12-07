"""Runs ONE system over a list of inputs in its own process, so that load time and peak memory are its own.

python -I worker.py --system NAME --inputs in.json --out out.json [--device cpu|cuda] [--passes N]

inputs: [{"id", "mode": "tts"|"safe"|"plain", "text"}]; mode says how the reference of the case reads latin words and
acronyms. Systems without such a switch ignore it.
"""
from __future__ import annotations

import argparse
import ctypes
import json
import os
import subprocess
import sys
import time
from ctypes import wintypes
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import saarus  # noqa: E402

NN_FLAGS = {"tts": ["--translit-latin"], "safe": ["--no-acronyms"], "plain": []}


def peak_rss_mb(handle=None) -> float | None:
    """Peak working set of this process (or of the finished child behind `handle`); Windows and Unix."""
    if os.name != "nt":
        import resource

        who = resource.RUSAGE_SELF if handle is None else resource.RUSAGE_CHILDREN
        return resource.getrusage(who).ru_maxrss / 1024

    class Counters(ctypes.Structure):
        _fields_ = [("cb", wintypes.DWORD), ("faults", wintypes.DWORD)] + [
            (n, ctypes.c_size_t) for n in ("peak", "ws", "qpp", "qp", "qpnp", "qnp", "page", "peakpage")]

    get = ctypes.windll.psapi.GetProcessMemoryInfo
    get.argtypes = [wintypes.HANDLE, ctypes.POINTER(Counters), wintypes.DWORD]
    current = ctypes.windll.kernel32.GetCurrentProcess
    current.restype = wintypes.HANDLE
    c = Counters(cb=ctypes.sizeof(Counters))
    if not get(current() if handle is None else int(handle), ctypes.byref(c), c.cb):
        return None
    return c.peak / 1e6


def identity(args):
    return lambda mode, text: text


def nn_cli(exe: str):
    def run(mode, text):
        p = subprocess.run([exe, *NN_FLAGS[mode]], input=text.encode("utf-8"), capture_output=True, timeout=120)
        if p.returncode:
            raise RuntimeError(p.stderr.decode("utf-8", "replace"))
        return p.stdout.decode("utf-8").rstrip("\r\n")

    return run


def nn_main(args):
    return nn_cli(args.nn_main)


def ffi_library(tree: Path) -> Path:
    name = {"win32": "normnorm_ffi.dll", "darwin": "libnormnorm_ffi.dylib"}.get(sys.platform, "libnormnorm_ffi.so")
    return tree / "target" / "release" / name


def nn_import(args):
    tree = Path(args.nn_import)
    os.environ["NORMNORM_LIB"] = str(ffi_library(tree))
    sys.path.insert(0, str(tree / "crates/normnorm-ffi/python"))
    import normnorm

    # the library refuses texts over 256 KiB unless told otherwise, and the long-text measurement is longer
    limit = {"max_bytes": 16 * 1024 * 1024}
    by_mode = {"tts": normnorm.Normalizer(translit_latin=True, **limit),
               "safe": normnorm.Normalizer(expand_acronyms=False, **limit), "plain": normnorm.Normalizer(**limit)}
    return lambda mode, text: by_mode[mode].normalize(text)


def ru_normalizr_system(args):
    import ru_normalizr as r

    tts = r.Normalizer(r.NormalizeOptions.tts())
    safe = r.Normalizer(r.NormalizeOptions.safe())
    return lambda mode, text: (safe if mode == "safe" else tts).normalize(text)


def rutextnorm_system(args):
    import rutextnorm

    return lambda mode, text: rutextnorm.normalize_russian(text)


def runorm_system(size: str):
    def load(args):
        # Weights must already be in --models (run once without these to download them).
        os.environ["HF_HUB_OFFLINE"] = "1"
        os.environ["HF_HUB_DISABLE_TELEMETRY"] = "1"
        if args.device == "cpu":
            os.environ["CUDA_VISIBLE_DEVICES"] = ""  # or the tagger's pipeline puts itself on the GPU
        import torch
        from runorm import RUNorm

        if args.device == "cuda" and not torch.cuda.is_available():
            raise SystemExit("CUDA is not available")
        model = RUNorm()
        model.load(model_size=size, device=args.device, workdir=args.models)
        return lambda mode, text: model.norm(text)

    return load


SYSTEMS = {
    "identity": identity,
    "normnorm-main": nn_main,
    "normnorm-ffi": nn_import,
    "ru-normalizr": ru_normalizr_system,
    "rutextnorm": rutextnorm_system,
    "runorm-small": runorm_system("small"),
    "runorm-medium": runorm_system("medium"),
    "runorm-big": runorm_system("big"),
    "saarus72": saarus.system(saarus.DEMO_MAX_NEW_TOKENS),
    "saarus72-long": saarus.system(512),  # not in the tables: shows what the demo's limit of 50 tokens costs
}


def main() -> None:
    a = argparse.ArgumentParser()
    a.add_argument("--system", required=True, choices=SYSTEMS)
    a.add_argument("--inputs", required=True)
    a.add_argument("--out", required=True)
    a.add_argument("--device", default="cpu", choices=["cpu", "cuda"])
    a.add_argument("--passes", type=int, default=1, help="timed passes over the inputs; outputs come from the last one")
    a.add_argument("--warmup", type=int, default=3, help="inputs run before timing starts")
    a.add_argument("--nn-main", default="")
    a.add_argument("--nn-import", default="")
    a.add_argument("--models", default="")
    a.add_argument("--dtype", default="float32", choices=["float32", "bfloat16", "float16"], help="weights of saarus72")
    args = a.parse_args()

    inputs = json.loads(Path(args.inputs).read_text(encoding="utf-8"))
    t = time.perf_counter()
    system = SYSTEMS[args.system](args)
    system("tts", "Тест 5 руб.")
    load = time.perf_counter() - t
    for case in inputs[: args.warmup]:
        try:
            system(case["mode"], case["text"])
        except Exception:
            pass

    passes, results = [], []
    started = time.perf_counter()
    for _ in range(args.passes):
        results = []
        total = 0.0
        for n, case in enumerate(inputs):
            t = time.perf_counter()
            try:
                out, error = system(case["mode"], case["text"]), None
            except Exception as e:  # a crash is a result too
                out, error = None, f"{type(e).__name__}: {e}"[:300]
            sec = time.perf_counter() - t
            total += sec
            results.append({"id": case["id"], "out": out, "sec": sec, "error": error})
            if n and n % 500 == 0:
                print(f"{args.system}: {n}/{len(inputs)} after {time.perf_counter() - started:.0f} s", flush=True)
        passes.append(total)

    gpu = threads = None
    if "torch" in sys.modules:
        torch = sys.modules["torch"]
        threads = torch.get_num_threads()
        if args.device == "cuda":
            gpu = torch.cuda.max_memory_reserved() / 1e6
    meta = {"system": args.system, "device": args.device, "load_sec": load, "passes_sec": passes,
            "peak_rss_mb": None if args.system == "normnorm-main" else peak_rss_mb(), "peak_gpu_mb": gpu,
            "torch_threads": threads, "dtype": args.dtype if args.system.startswith("saarus") else None}
    Path(args.out).write_text(json.dumps({"meta": meta, "results": results}, ensure_ascii=False), encoding="utf-8")
    errors = sum(r["error"] is not None for r in results)
    print(f"{args.system} [{args.device}]: {len(results)} inputs, {passes[-1]:.1f} s, errors {errors}", flush=True)


if __name__ == "__main__":
    main()
