"""saarus72/russian_text_normalizer (https://huggingface.co/saarus72/russian_text_normalizer) as a system of worker.py.

The model only rewrites the spans it is shown in brackets. Which spans those are and how its answer is put back is the
code of the author's demo, app.py of the space saarus72/russian-text-normalization. That code is not copied here:
fetch_models.py downloads the file at a fixed revision, and its functions are run from there after a hash check. The
generate() call and its parameters are those of the demo.
"""
from __future__ import annotations

import ast
import hashlib
import os
import re
import warnings
from pathlib import Path

MODEL = ("saarus72/russian_text_normalizer", "9ddc3152c12c46000d78d74c4325d8c5e2486f0b")
SPACE = ("saarus72/russian-text-normalization", "0937ec8b433ce6d99ccc8269d80e35c073791af9")
APP_SHA256 = "47ff5fae6821351d1bc7a2085367bca364ae739620420aebaa49d053c73af193"
FROM_APP = {"re_tokens", "tokenize", "strip_numbers", "construct_prompt", "construct_answer"}
DEMO_MAX_NEW_TOKENS = 50


def folder(models: str) -> Path:
    return Path(models) / "saarus72"


def author_functions(app: Path) -> dict:
    """The text handling of app.py, without importing it: the module would also start the demo."""
    data = app.read_bytes()
    if hashlib.sha256(data).hexdigest() != APP_SHA256:
        raise SystemExit(f"{app} is not the app.py these measurements were made with")
    with warnings.catch_warnings():
        warnings.simplefilter("ignore", SyntaxWarning)
        body = [
            node for node in ast.parse(data.decode("utf-8")).body
            if (isinstance(node, ast.FunctionDef) and node.name in FROM_APP)
            or (isinstance(node, ast.Assign) and any(getattr(t, "id", None) in FROM_APP for t in node.targets))
        ]
        namespace = {"re": re}
        exec(compile(ast.Module(body=body, type_ignores=[]), str(app), "exec"), namespace)
    return namespace


def system(max_new_tokens: int):
    def load(args):
        os.environ["HF_HUB_OFFLINE"] = "1"
        os.environ["HF_HUB_DISABLE_TELEMETRY"] = "1"
        if args.device == "cpu":
            os.environ["CUDA_VISIBLE_DEVICES"] = ""
        import torch
        from transformers import GPT2Tokenizer, T5ForConditionalGeneration, logging

        logging.set_verbosity_error()
        if args.device == "cuda" and not torch.cuda.is_available():
            raise SystemExit("CUDA is not available")
        app = author_functions(folder(args.models) / "app.py")
        weights = folder(args.models) / "model"
        tokenizer = GPT2Tokenizer.from_pretrained(weights, eos_token="</s>")
        model = T5ForConditionalGeneration.from_pretrained(weights, dtype=getattr(torch, args.dtype))
        model.to(args.device).eval()

        def run(mode, text):
            prompt = app["construct_prompt"](text)
            if "<extra_id_" not in prompt:  # nothing to fill in: the demo would throw the model's answer away
                return app["construct_answer"](prompt, "")
            ids = torch.tensor([tokenizer.encode(prompt)], device=args.device)
            out = model.generate(ids, max_new_tokens=max_new_tokens, eos_token_id=tokenizer.eos_token_id,
                                 early_stopping=True)
            return app["construct_answer"](prompt, tokenizer.decode(out[0][1:]))

        return run

    return load
