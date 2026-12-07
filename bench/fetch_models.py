"""Downloads the weights of the neural systems from Hugging Face into a directory:

python -I fetch_models.py DIR [runorm] [saarus72]

RUNorm takes about 2.4 GB, saarus72 about 3.3 GB; both are fetched when none is named. The measuring scripts run
offline and expect the weights to be there.
"""
import os
import sys
from pathlib import Path

os.environ["HF_HUB_DISABLE_TELEMETRY"] = "1"
os.environ["DISABLE_SAFETENSORS_CONVERSION"] = "true"  # or transformers also fetches a converted copy of every model

models, wanted = sys.argv[1], sys.argv[2:] or ["runorm", "saarus72"]

if "runorm" in wanted:
    from runorm import RUNorm

    for size in ("small", "medium", "big"):
        RUNorm().load(model_size=size, device="cpu", workdir=models)
        print("runorm", size, "ready", flush=True)

if "saarus72" in wanted:
    from huggingface_hub import hf_hub_download, snapshot_download

    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import saarus

    folder = saarus.folder(models)
    repo, revision = saarus.MODEL
    snapshot_download(repo, revision=revision, local_dir=folder / "model",
                      allow_patterns=["*.json", "*.txt", "model.safetensors"])
    repo, revision = saarus.SPACE
    hf_hub_download(repo, "app.py", repo_type="space", revision=revision, local_dir=folder)
    saarus.author_functions(folder / "app.py")  # stops if the file is not the expected one
    print("saarus72 ready", flush=True)
