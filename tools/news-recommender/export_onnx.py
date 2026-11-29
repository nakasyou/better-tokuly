#!/usr/bin/env python3
"""Export a locally trained news ranker to the Rust serving artifact format."""

from __future__ import annotations

import argparse
import hashlib
import json
import shutil
from pathlib import Path

from optimum.exporters.onnx import main_export


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as file:
        for chunk in iter(lambda: file.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def parse_args() -> argparse.Namespace:
    artifacts = Path(__file__).resolve().parent / "artifacts"
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--model-dir", type=Path, default=artifacts, help="Directory produced by train.py")
    parser.add_argument("--output", type=Path, default=artifacts / "runtime", help="Runtime artifact directory")
    return parser.parse_args()


def main() -> None:
    args = parse_args()
    metrics_path = args.model_dir / "metrics.json"
    tokenizer_path = args.model_dir / "tokenizer.json"
    if not metrics_path.is_file() or not tokenizer_path.is_file():
        raise ValueError("model-dir must contain metrics.json and tokenizer.json from train.py")

    report = json.loads(metrics_path.read_text(encoding="utf-8"))
    max_history = int(report["max_history"])
    max_length = int(report["max_length"])
    if not 1 <= max_history <= 50 or not 3 <= max_length <= 512:
        raise ValueError("the trained history and sequence lengths are outside the Rust runtime limits")

    args.output.mkdir(parents=True, exist_ok=True)
    main_export(str(args.model_dir), str(args.output), task="text-classification", device="cpu")
    exported_model = args.output / "model.onnx"
    if not exported_model.is_file():
        raise FileNotFoundError(f"ONNX exporter did not create {exported_model}")
    shutil.copyfile(tokenizer_path, args.output / "tokenizer.json")

    manifest = {
        "format": "tokuly-news-ranker",
        "format_version": 1,
        "feature_schema": "outlet-categories-and-age-v1",
        "max_history": max_history,
        "max_length": max_length,
        "model_sha256": sha256(exported_model),
        "tokenizer_sha256": sha256(args.output / "tokenizer.json"),
    }
    (args.output / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(manifest, indent=2))


if __name__ == "__main__":
    main()
