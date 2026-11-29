#!/usr/bin/env python3
"""Train a small next-article Transformer from a local interaction export."""

from __future__ import annotations

import argparse
import csv
import json
import math
import random
from collections import Counter, defaultdict
from dataclasses import dataclass
from datetime import datetime, timezone
from pathlib import Path
from typing import Iterable

import torch
from torch import Tensor, nn

PAD = 0


@dataclass(frozen=True)
class Event:
    user_id: str
    item_id: str
    timestamp: float


@dataclass(frozen=True)
class Example:
    history: list[int]
    target: int


def timestamp(value: str) -> float:
    try:
        return float(value)
    except ValueError:
        parsed = datetime.fromisoformat(value.replace("Z", "+00:00"))
        if parsed.tzinfo is None:
            parsed = parsed.replace(tzinfo=timezone.utc)
        return parsed.timestamp()


def read_events(path: Path) -> dict[str, list[Event]]:
    by_user: dict[str, list[Event]] = defaultdict(list)
    with path.open(newline="", encoding="utf-8") as source:
        reader = csv.DictReader(source)
        required = {"user_id", "item_id", "timestamp"}
        if not reader.fieldnames or not required.issubset(reader.fieldnames):
            raise ValueError("CSV needs user_id, item_id, and timestamp columns")
        for row in reader:
            user_id = (row["user_id"] or "").strip()
            item_id = (row["item_id"] or "").strip()
            if not user_id or not item_id:
                continue
            by_user[user_id].append(Event(user_id, item_id, timestamp(row["timestamp"] or "")))

    # The current news_clicks table has one row per user/article, so a user
    # cannot contribute duplicate items. Keep the newest row if an export has
    # repeated events, matching that table's last_clicked_at semantics.
    sequences: dict[str, list[Event]] = {}
    for user_id, events in by_user.items():
        newest: dict[str, Event] = {}
        for event in events:
            if event.item_id not in newest or event.timestamp > newest[event.item_id].timestamp:
                newest[event.item_id] = event
        sequences[user_id] = sorted(newest.values(), key=lambda event: (event.timestamp, event.item_id))
    return sequences


def split_sequences(
    sequences: dict[str, list[Event]], item_index: dict[str, int], max_length: int
) -> tuple[list[Example], list[Example], Counter[int], int]:
    train: list[Example] = []
    validation: list[Example] = []
    popularity: Counter[int] = Counter()
    cold_start_validation_users = 0

    for events in sequences.values():
        if len(events) < 3:
            continue
        train_items = [item_index[event.item_id] for event in events[:-1]]
        popularity.update(train_items)
        for target_offset in range(1, len(train_items)):
            history = train_items[max(0, target_offset - max_length) : target_offset]
            train.append(Example(history, train_items[target_offset]))
        validation_target = item_index.get(events[-1].item_id)
        if validation_target is None:
            cold_start_validation_users += 1
        else:
            validation.append(Example(train_items[-max_length:], validation_target))

    return train, validation, popularity, cold_start_validation_users


class NextArticleTransformer(nn.Module):
    def __init__(self, item_count: int, max_length: int, width: int, layers: int, heads: int) -> None:
        super().__init__()
        self.max_length = max_length
        self.items = nn.Embedding(item_count, width, padding_idx=PAD)
        self.positions = nn.Embedding(max_length, width)
        layer = nn.TransformerEncoderLayer(
            d_model=width,
            nhead=heads,
            dim_feedforward=width * 4,
            dropout=0.1,
            batch_first=True,
            norm_first=True,
            activation="gelu",
        )
        self.encoder = nn.TransformerEncoder(layer, num_layers=layers, enable_nested_tensor=False)
        self.norm = nn.LayerNorm(width)
        self.output = nn.Linear(width, item_count)

    def forward(self, item_ids: Tensor) -> Tensor:
        padding = item_ids.eq(PAD)
        positions = torch.arange(item_ids.shape[1], device=item_ids.device).unsqueeze(0)
        encoded = self.encoder(self.items(item_ids) + self.positions(positions), src_key_padding_mask=padding)
        last = item_ids.ne(PAD).sum(dim=1).sub(1).clamp_min(0)
        state = encoded[torch.arange(item_ids.shape[0], device=item_ids.device), last]
        return self.output(self.norm(state))


def batches(examples: list[Example], batch_size: int, max_length: int, shuffle: bool) -> Iterable[list[Example]]:
    order = list(range(len(examples)))
    if shuffle:
        random.shuffle(order)
    for start in range(0, len(order), batch_size):
        yield [examples[index] for index in order[start : start + batch_size]]


def tensors(batch: list[Example], max_length: int, device: torch.device) -> tuple[Tensor, Tensor]:
    width = min(max_length, max(len(example.history) for example in batch))
    inputs = torch.full((len(batch), width), PAD, dtype=torch.long)
    targets = torch.empty(len(batch), dtype=torch.long)
    for row, example in enumerate(batch):
        history = example.history[-width:]
        inputs[row, : len(history)] = torch.tensor(history, dtype=torch.long)
        targets[row] = example.target
    return inputs.to(device), targets.to(device)


def ranking_metrics(
    model: NextArticleTransformer,
    examples: list[Example],
    item_count: int,
    max_length: int,
    device: torch.device,
    k: int,
    popularity: Counter[int] | None = None,
) -> dict[str, float]:
    if not examples:
        return {f"recall@{k}": 0.0, f"ndcg@{k}": 0.0}

    recalls: list[float] = []
    discounts: list[float] = []
    if popularity is not None:
        scores = torch.zeros(item_count, dtype=torch.float32)
        for item, count in popularity.items():
            scores[item] = float(count)
        scores = scores.to(device)

    model.eval()
    with torch.inference_mode():
        for batch in batches(examples, 256, max_length, shuffle=False):
            inputs, targets = tensors(batch, max_length, device)
            scores = scores.expand(len(batch), -1).clone() if popularity is not None else model(inputs)
            scores[:, PAD] = -torch.inf
            for row, example in enumerate(batch):
                scores[row, example.history[-max_length:]] = -torch.inf
            top = scores.topk(min(k, item_count - 1), dim=1).indices.cpu().tolist()
            for row, example in enumerate(batch):
                try:
                    position = top[row].index(example.target)
                except ValueError:
                    recalls.append(0.0)
                    discounts.append(0.0)
                else:
                    recalls.append(1.0)
                    discounts.append(1.0 / math.log2(position + 2))

    return {f"recall@{k}": sum(recalls) / len(recalls), f"ndcg@{k}": sum(discounts) / len(discounts)}


def choose_device(requested: str) -> torch.device:
    if requested != "auto":
        device = torch.device(requested)
        if device.type == "mps" and not torch.backends.mps.is_available():
            raise RuntimeError("MPS was requested, but this PyTorch install cannot use the Mac GPU")
        return device
    if torch.backends.mps.is_available():
        return torch.device("mps")
    if torch.cuda.is_available():
        return torch.device("cuda")
    return torch.device("cpu")


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("interactions", type=Path, help="CSV with user_id,item_id,timestamp columns")
    parser.add_argument("--output", type=Path, default=Path("artifacts"))
    parser.add_argument("--device", default="auto", help="auto, mps, cuda, or cpu")
    parser.add_argument("--epochs", type=int, default=10)
    parser.add_argument("--batch-size", type=int, default=128)
    parser.add_argument("--max-length", type=int, default=50)
    parser.add_argument("--width", type=int, default=64)
    parser.add_argument("--layers", type=int, default=2)
    parser.add_argument("--heads", type=int, default=4)
    parser.add_argument("--top-k", type=int, default=20)
    parser.add_argument("--seed", type=int, default=42)
    return parser.parse_args()


def main() -> None:
    args = parse_args()
    if args.epochs < 1 or args.max_length < 1 or args.batch_size < 1 or args.top_k < 1:
        raise ValueError("epochs, max-length, batch-size, and top-k must be positive")
    if args.width < 1 or args.layers < 1 or args.heads < 1 or args.width % args.heads:
        raise ValueError("width and layers must be positive, and width must be divisible by heads")

    random.seed(args.seed)
    torch.manual_seed(args.seed)
    device = choose_device(args.device)
    sequences = read_events(args.interactions)
    # Build the vocabulary from training-visible history only. Validation
    # targets unseen in any training prefix are cold-start and cannot be ranked
    # by this item-ID model.
    item_ids = sorted(
        {
            event.item_id
            for events in sequences.values()
            if len(events) >= 3
            for event in events[:-1]
        }
    )
    if not item_ids:
        raise ValueError("interaction export contains no usable rows")
    item_index = {item_id: index + 1 for index, item_id in enumerate(item_ids)}
    train, validation, popularity, cold_start_validation_users = split_sequences(
        sequences, item_index, args.max_length
    )
    if not train or not validation:
        raise ValueError("need train examples and at least one warm-start validation target")

    model = NextArticleTransformer(len(item_ids) + 1, args.max_length, args.width, args.layers, args.heads).to(device)
    optimizer = torch.optim.AdamW(model.parameters(), lr=1e-3, weight_decay=1e-4)
    loss_fn = nn.CrossEntropyLoss()
    for epoch in range(1, args.epochs + 1):
        model.train()
        losses: list[float] = []
        for batch in batches(train, args.batch_size, args.max_length, shuffle=True):
            inputs, targets = tensors(batch, args.max_length, device)
            optimizer.zero_grad(set_to_none=True)
            loss = loss_fn(model(inputs), targets)
            loss.backward()
            optimizer.step()
            losses.append(float(loss.detach().cpu()))
        print(f"epoch={epoch} loss={sum(losses) / len(losses):.4f}")

    model_metrics = ranking_metrics(model, validation, len(item_ids) + 1, args.max_length, device, args.top_k)
    baseline_metrics = ranking_metrics(
        model, validation, len(item_ids) + 1, args.max_length, device, args.top_k, popularity
    )
    metrics = {
        "warm_start_validation_users": len(validation),
        "cold_start_validation_users": cold_start_validation_users,
        "transformer": model_metrics,
        "popularity_baseline": baseline_metrics,
    }

    args.output.mkdir(parents=True, exist_ok=True)
    torch.save(
        {
            "schema_version": 1,
            "model_config": {
                "item_count": len(item_ids) + 1,
                "max_length": args.max_length,
                "width": args.width,
                "layers": args.layers,
                "heads": args.heads,
            },
            "item_ids": item_ids,
            "state_dict": model.cpu().state_dict(),
        },
        args.output / "news-recommender.pt",
    )
    (args.output / "metrics.json").write_text(json.dumps(metrics, indent=2) + "\n", encoding="utf-8")
    print(
        json.dumps(
            {
                "device": str(device),
                "users": len(sequences),
                "items": len(item_ids),
                "train_examples": len(train),
                "validation_users": len(validation),
                "cold_start_validation_users": cold_start_validation_users,
                "metrics": metrics,
            },
            indent=2,
        )
    )


if __name__ == "__main__":
    main()
