#!/usr/bin/env python3
"""Fine-tune a pretrained text Transformer for MIND impression ranking."""

from __future__ import annotations

import argparse
import csv
import json
import math
import random
from collections import Counter
from dataclasses import dataclass
from pathlib import Path

import torch
from torch import Tensor
from transformers import AutoModelForSequenceClassification, AutoTokenizer


@dataclass(frozen=True)
class News:
    title: str
    abstract: str

    @property
    def text(self) -> str:
        return f"{self.title}. {self.abstract}".strip()


@dataclass(frozen=True)
class Candidate:
    news_id: str
    label: int


@dataclass(frozen=True)
class Impression:
    history: str
    candidates: list[Candidate]


def read_news(path: Path) -> dict[str, News]:
    news: dict[str, News] = {}
    with path.open(encoding="utf-8", newline="") as source:
        for row in csv.reader(source, delimiter="\t"):
            if len(row) < 5:
                continue
            news[row[0]] = News(row[3], row[4])
    return news


def read_impressions(path: Path, news: dict[str, News], max_rows: int) -> list[Impression]:
    impressions: list[Impression] = []
    with path.open(encoding="utf-8", newline="") as source:
        for row in csv.reader(source, delimiter="\t"):
            if len(row) != 5:
                continue
            history_ids = (row[3] or "").split()
            history = " [SEP] ".join(news[item].text for item in history_ids[-20:] if item in news)
            candidates: list[Candidate] = []
            for value in (row[4] or "").split():
                news_id, separator, label = value.rpartition("-")
                if separator and label in {"0", "1"} and news_id in news:
                    candidates.append(Candidate(news_id, int(label)))
            if history and candidates and any(candidate.label for candidate in candidates):
                impressions.append(Impression(history, candidates))
            if max_rows and len(impressions) >= max_rows:
                break
    return impressions


def training_pairs(impressions: list[Impression], negatives_per_positive: int) -> list[tuple[str, str, float]]:
    rng = random.Random(42)
    pairs: list[tuple[str, str, float]] = []
    for impression in impressions:
        positive = [candidate for candidate in impression.candidates if candidate.label]
        negative = [candidate for candidate in impression.candidates if not candidate.label]
        if not negative:
            continue
        rng.shuffle(negative)
        limit = max(1, len(positive) * negatives_per_positive)
        selected = positive + negative[:limit]
        pairs.extend((impression.history, candidate.news_id, float(candidate.label)) for candidate in selected)
    return pairs


def choose_device(name: str) -> torch.device:
    if name != "auto":
        device = torch.device(name)
        if device.type == "mps" and not torch.backends.mps.is_available():
            raise RuntimeError("MPS was requested, but PyTorch cannot use the Mac GPU")
        return device
    if torch.backends.mps.is_available():
        return torch.device("mps")
    if torch.cuda.is_available():
        return torch.device("cuda")
    return torch.device("cpu")


def encode_batch(
    tokenizer,
    pairs: list[tuple[str, str, float]],
    news: dict[str, News],
    max_length: int,
    device: torch.device,
) -> tuple[dict[str, Tensor], Tensor]:
    encoded = tokenizer(
        [pair[0] for pair in pairs],
        [news[pair[1]].text for pair in pairs],
        max_length=max_length,
        truncation="longest_first",
        padding=True,
        return_tensors="pt",
    )
    return {name: value.to(device) for name, value in encoded.items()}, torch.tensor(
        [pair[2] for pair in pairs], dtype=torch.float32, device=device
    )


def batches(values: list, size: int, shuffle: bool):
    order = list(range(len(values)))
    if shuffle:
        random.shuffle(order)
    for start in range(0, len(order), size):
        yield [values[index] for index in order[start : start + size]]


def ranking_metrics(impressions: list[Impression], scores: list[list[float]]) -> dict[str, float]:
    reciprocal_ranks: list[float] = []
    ndcg5: list[float] = []
    ndcg10: list[float] = []
    for impression, impression_scores in zip(impressions, scores, strict=True):
        ranked = sorted(zip(impression_scores, impression.candidates, strict=True), key=lambda pair: pair[0], reverse=True)
        labels = [candidate.label for _, candidate in ranked]
        first = next((rank for rank, label in enumerate(labels, 1) if label), None)
        reciprocal_ranks.append(0.0 if first is None else 1.0 / first)
        for k, values in ((5, ndcg5), (10, ndcg10)):
            dcg = sum(label / math.log2(rank + 1) for rank, label in enumerate(labels[:k], 1))
            ideal = sum(1.0 / math.log2(rank + 1) for rank in range(1, min(sum(labels), k) + 1))
            values.append(dcg / ideal if ideal else 0.0)
    return {
        "mrr": sum(reciprocal_ranks) / max(len(reciprocal_ranks), 1),
        "ndcg@5": sum(ndcg5) / max(len(ndcg5), 1),
        "ndcg@10": sum(ndcg10) / max(len(ndcg10), 1),
    }


def score_impressions(
    model,
    tokenizer,
    impressions: list[Impression],
    news: dict[str, News],
    device: torch.device,
    max_length: int,
    batch_size: int,
) -> dict[str, float]:
    pairs = [
        (impression.history, candidate.news_id, 0.0)
        for impression in impressions
        for candidate in impression.candidates
    ]
    counts = [len(impression.candidates) for impression in impressions]
    all_scores: list[float] = []
    model.eval()
    with torch.inference_mode():
        for batch in batches(pairs, batch_size, shuffle=False):
            inputs, _ = encode_batch(tokenizer, batch, news, max_length, device)
            all_scores.extend(model(**inputs).logits.squeeze(-1).float().cpu().tolist())
    grouped_scores: list[list[float]] = []
    offset = 0
    for count in counts:
        grouped_scores.append(all_scores[offset : offset + count])
        offset += count
    return ranking_metrics(impressions, grouped_scores)


def popularity_metrics(impressions: list[Impression], popularity: Counter[str]) -> dict[str, float]:
    scores = [[float(popularity[candidate.news_id]) for candidate in impression.candidates] for impression in impressions]
    return ranking_metrics(impressions, scores)


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("train_dir", type=Path, help="Extracted MIND train folder with news.tsv and behaviors.tsv")
    parser.add_argument("valid_dir", type=Path, help="Extracted MIND dev folder with news.tsv and behaviors.tsv")
    parser.add_argument("--model", default="google-bert/bert-base-uncased")
    parser.add_argument("--output", type=Path, default=Path("mind-artifacts"))
    parser.add_argument("--device", default="auto")
    parser.add_argument("--max-train-impressions", type=int, default=20000)
    parser.add_argument("--max-valid-impressions", type=int, default=1000)
    parser.add_argument("--max-length", type=int, default=256)
    parser.add_argument("--batch-size", type=int, default=8)
    parser.add_argument("--epochs", type=int, default=2)
    parser.add_argument("--negative-per-positive", type=int, default=4)
    return parser.parse_args()


def main() -> None:
    args = parse_args()
    if min(args.max_length, args.batch_size, args.epochs, args.negative_per_positive) < 1:
        raise ValueError("max-length, batch-size, epochs, and negative-per-positive must be positive")
    random.seed(42)
    torch.manual_seed(42)
    device = choose_device(args.device)

    train_news = read_news(args.train_dir / "news.tsv")
    valid_news = read_news(args.valid_dir / "news.tsv")
    # The dev set may contain news items absent from the train set.
    news = train_news | valid_news
    train_impressions = read_impressions(args.train_dir / "behaviors.tsv", news, args.max_train_impressions)
    valid_impressions = read_impressions(args.valid_dir / "behaviors.tsv", news, args.max_valid_impressions)
    pairs = training_pairs(train_impressions, args.negative_per_positive)
    if not pairs or not valid_impressions:
        raise ValueError("MIND train and dev folders need usable impressions and article text")

    tokenizer = AutoTokenizer.from_pretrained(args.model)
    model = AutoModelForSequenceClassification.from_pretrained(args.model, num_labels=1).to(device)
    optimizer = torch.optim.AdamW(model.parameters(), lr=2e-5, weight_decay=0.01)
    loss_fn = torch.nn.BCEWithLogitsLoss()
    popularity = Counter(
        candidate.news_id
        for impression in train_impressions
        for candidate in impression.candidates
        if candidate.label
    )
    for epoch in range(1, args.epochs + 1):
        model.train()
        losses: list[float] = []
        for batch in batches(pairs, args.batch_size, shuffle=True):
            inputs, labels = encode_batch(tokenizer, batch, news, args.max_length, device)
            optimizer.zero_grad(set_to_none=True)
            logits = model(**inputs).logits.squeeze(-1)
            loss = loss_fn(logits, labels)
            loss.backward()
            optimizer.step()
            losses.append(float(loss.detach().cpu()))
        print(f"epoch={epoch} loss={sum(losses) / len(losses):.4f}")

    metrics = {
        "fine_tuned_transformer": score_impressions(
            model, tokenizer, valid_impressions, news, device, args.max_length, args.batch_size
        ),
        "popularity_baseline": popularity_metrics(valid_impressions, popularity),
    }
    args.output.mkdir(parents=True, exist_ok=True)
    model.to("cpu")
    model.save_pretrained(args.output, safe_serialization=True)
    tokenizer.save_pretrained(args.output)
    report = {
        "device": str(device),
        "base_model": args.model,
        "train_impressions": len(train_impressions),
        "train_pairs": len(pairs),
        "valid_impressions": len(valid_impressions),
        "metrics": metrics,
        "license_note": "MIND is available for research purposes under Microsoft Research License Terms; do not deploy these weights without checking that license.",
    }
    (args.output / "metrics.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
