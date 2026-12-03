"""Downloads the RUNorm weights from Hugging Face (about 2.4 GB) into a directory: python -I fetch_models.py DIR.

The measuring scripts run offline and expect the weights to be there.
"""
import os
import sys

os.environ["HF_HUB_DISABLE_TELEMETRY"] = "1"
os.environ["DISABLE_SAFETENSORS_CONVERSION"] = "true"  # or transformers also fetches a converted copy of every model

from runorm import RUNorm  # noqa: E402

for size in ("small", "medium", "big"):
    RUNorm().load(model_size=size, device="cpu", workdir=sys.argv[1])
    print(size, "ready", flush=True)
