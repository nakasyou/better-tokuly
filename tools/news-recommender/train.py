#!/usr/bin/env python3
"""Fine-tune a text Transformer to rank next-article candidates on public data."""

from __future__ import annotations

import argparse
import json
import random
from bisect import bisect_right
from collections import Counter, defaultdict
from dataclasses import dataclass
from datetime import datetime, timezone
from pathlib import Path

import torch
from torch.utils.data import Dataset
from torchmetrics.retrieval import RetrievalMRR, RetrievalNormalizedDCG, RetrievalRecall
from transformers import AutoModelForSequenceClassification, AutoTokenizer, Trainer, TrainingArguments


@dataclass(frozen=True)
class Article:
    outlet: str
    categories: tuple[str, ...]
    published_at: float

    @property
    def features(self) -> str:
        return " [SEP] ".join(part for part in (self.outlet, *self.categories) if part)


@dataclass(frozen=True)
class Interaction:
    occurred_at: float
    article_id: str


@dataclass(frozen=True)
class Example:
    history: str
    article_id: str
    article_features: str
    label: int
    group: int


def read_json(path: Path):
    raw = path.read_bytes()
    errors: list[Exception] = []
    for encoding in ("utf-8-sig", "cp1252"):
        try:
            return json.loads(raw.decode(encoding))
        except (UnicodeDecodeError, json.JSONDecodeError) as error:
            errors.append(error)
    raise ValueError(f"{path} is not valid UTF-8 or Windows-1252 JSON") from errors[-1]


def read_articles(path: Path) -> dict[str, Article]:
    rows = read_json(path)
    if not isinstance(rows, list):
        raise ValueError(f"{path} must contain a JSON array")
    articles: dict[str, Article] = {}
    for row in rows:
        if not isinstance(row, dict):
            continue
        article_id = str(row.get("articleId") or "").strip()
        outlet = str(row.get("outlet") or "").strip()
        categories: list[str] = []
        for field in ("primaryCategory", "subCategories"):
            value = row.get(field)
            if isinstance(value, str) and value.strip():
                categories.append(value.strip())
            elif isinstance(value, list):
                categories.extend(item.strip() for item in value if isinstance(item, str) and item.strip())
        if article_id and (outlet or categories):
            try:
                published_at = timestamp(row.get("datePublished"))
            except (ValueError, OverflowError):
                continue
            articles[article_id] = Article(outlet, tuple(categories), published_at)
    return articles


def timestamp(value: object) -> float:
    if isinstance(value, (int, float)):
        return float(value)
    text = str(value or "").strip()
    try:
        return float(text)
    except ValueError:
        parsed = datetime.fromisoformat(text.replace("Z", "+00:00"))
        if parsed.tzinfo is None:
            parsed = parsed.replace(tzinfo=timezone.utc)
        return parsed.timestamp()


def read_sequences(path: Path, articles: dict[str, Article]) -> dict[str, list[Interaction]]:
    rows = read_json(path)
    if not isinstance(rows, list):
        raise ValueError(f"{path} must contain a JSON array")
    events: dict[str, list[Interaction]] = defaultdict(list)
    for row in rows:
        if not isinstance(row, dict):
            continue
        user_id = str(row.get("informfully_id") or "").strip()
        article_id = str(row.get("articleId") or "").strip()
        if not user_id or article_id not in articles:
            continue
        occurred_at = timestamp(row.get("createdAt") or row.get("date"))
        if articles[article_id].published_at > occurred_at:
            continue
        events[user_id].append(Interaction(occurred_at, article_id))
    return {
        user_id: sorted(user_events, key=lambda event: (event.occurred_at, event.article_id))
        for user_id, user_events in events.items()
    }


def article_history(article_ids: list[str], articles: dict[str, Article], max_history: int) -> str:
    return " [SEP] ".join(articles[article_id].features for article_id in article_ids[-max_history:])


def sample_negatives(
    candidates: list[str],
    publication_times: list[float],
    articles: dict[str, Article],
    available_at: float,
    consumed: set[str],
    count: int,
    rng: random.Random,
) -> list[str]:
    available_count = bisect_right(publication_times, available_at)
    consumed_available_count = sum(articles[article_id].published_at <= available_at for article_id in consumed)
    wanted = min(count, max(available_count - consumed_available_count, 0))
    selected: list[str] = []
    selected_ids: set[str] = set()
    attempts = 0
    while len(selected) < wanted and attempts < max(100, wanted * 100):
        article_id = candidates[rng.randrange(available_count)]
        if article_id not in consumed and article_id not in selected_ids:
            selected.append(article_id)
            selected_ids.add(article_id)
        attempts += 1
    if len(selected) < wanted:
        for article_id in candidates[:available_count]:
            if article_id not in consumed and article_id not in selected_ids:
                selected.append(article_id)
                if len(selected) == wanted:
                    break
    return selected


def build_examples(
    sequences: dict[str, list[Interaction]],
    articles: dict[str, Article],
    *,
    max_history: int,
    max_train_positives: int,
    max_valid_users: int,
    negatives_per_positive: int,
    validation_negatives: int,
    seed: int,
) -> tuple[list[Example], list[Example], Counter[str]]:
    rng = random.Random(seed)
    published = sorted((article.published_at, article_id) for article_id, article in articles.items())
    publication_times = [published_at for published_at, _ in published]
    published_ids = [article_id for _, article_id in published]
    training_positives: list[tuple[str, str, set[str], float]] = []
    validation_users: list[tuple[str, str, set[str], float]] = []
    popularity: Counter[str] = Counter()

    for user_id, events in sorted(sequences.items()):
        sequence = [event.article_id for event in events]
        if len(sequence) < 3:
            continue
        training_events = events[:-1]
        training_items = [event.article_id for event in training_events]
        popularity.update(training_items)
        for offset in range(1, len(training_events)):
            history = article_history(training_items[:offset], articles, max_history)
            # A training example may only exclude the prefix and its target.
            # Excluding later clicks would let future behavior affect negatives.
            consumed_prefix = set(training_items[: offset + 1])
            target_event = training_events[offset]
            training_positives.append(
                (history, target_event.article_id, consumed_prefix, target_event.occurred_at)
            )
        consumed = set(sequence)
        validation_event = events[-1]
        validation_users.append(
            (
                article_history(training_items, articles, max_history),
                validation_event.article_id,
                consumed,
                validation_event.occurred_at,
            )
        )

    if max_train_positives:
        rng.shuffle(training_positives)
        training_positives = training_positives[:max_train_positives]
    rng.shuffle(validation_users)
    validation_users = validation_users[:max_valid_users] if max_valid_users else validation_users

    training: list[Example] = []
    for history, positive_id, consumed, available_at in training_positives:
        training.append(Example(history, positive_id, articles[positive_id].features, 1, -1))
        for negative_id in sample_negatives(
            published_ids, publication_times, articles, available_at, consumed, negatives_per_positive, rng
        ):
            training.append(Example(history, negative_id, articles[negative_id].features, 0, -1))

    validation: list[Example] = []
    for group, (history, positive_id, consumed, available_at) in enumerate(validation_users):
        validation.append(Example(history, positive_id, articles[positive_id].features, 1, group))
        for negative_id in sample_negatives(
            published_ids, publication_times, articles, available_at, consumed, validation_negatives, rng
        ):
            validation.append(Example(history, negative_id, articles[negative_id].features, 0, group))
    return training, validation, popularity


class RankingDataset(Dataset):
    def __init__(self, examples: list[Example]):
        self.examples = examples

    def __len__(self) -> int:
        return len(self.examples)

    def __getitem__(self, index: int) -> dict[str, str | int]:
        example = self.examples[index]
        return {"history": example.history, "candidate": example.article_features, "labels": example.label}


class PairCollator:
    def __init__(self, tokenizer, max_length: int):
        self.tokenizer = tokenizer
        self.max_length = max_length

    def __call__(self, rows: list[dict[str, str | int]]) -> dict[str, torch.Tensor]:
        batch = self.tokenizer(
            [str(row["history"]) for row in rows],
            [str(row["candidate"]) for row in rows],
            max_length=self.max_length,
            truncation="longest_first",
            padding=True,
            return_tensors="pt",
        )
        batch["labels"] = torch.tensor([int(row["labels"]) for row in rows], dtype=torch.long)
        return batch


def ranking_metrics(examples: list[Example], scores: list[float]) -> dict[str, float]:
    predictions = torch.tensor(scores, dtype=torch.float32)
    targets = torch.tensor([example.label for example in examples], dtype=torch.long)
    indexes = torch.tensor([example.group for example in examples], dtype=torch.long)
    return {
        "mrr": float(RetrievalMRR(empty_target_action="error")(predictions, targets, indexes=indexes)),
        "recall@10": float(RetrievalRecall(top_k=10, empty_target_action="error")(predictions, targets, indexes=indexes)),
        "ndcg@10": float(
            RetrievalNormalizedDCG(top_k=10, empty_target_action="error")(predictions, targets, indexes=indexes)
        ),
    }


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dataset_dir", type=Path, help="IDEA dataset directory with articles.json and interactions.json")
    parser.add_argument("--model", default="google-bert/bert-base-multilingual-cased")
    parser.add_argument("--output", type=Path, default=Path(__file__).resolve().parent / "artifacts")
    parser.add_argument("--max-history", type=int, default=20)
    parser.add_argument("--max-length", type=int, default=256)
    parser.add_argument("--max-train-positives", type=int, default=3000)
    parser.add_argument("--max-valid-users", type=int, default=200)
    parser.add_argument("--negatives-per-positive", type=int, default=4)
    parser.add_argument("--validation-negatives", type=int, default=49)
    parser.add_argument("--batch-size", type=int, default=8)
    parser.add_argument("--epochs", type=int, default=1)
    parser.add_argument("--seed", type=int, default=42)
    parser.add_argument("--cpu", action="store_true", help="Force CPU instead of using MPS or CUDA when available")
    return parser.parse_args()


def main() -> None:
    args = parse_args()
    if min(
        args.max_history,
        args.max_length,
        args.batch_size,
        args.epochs,
        args.negatives_per_positive,
        args.validation_negatives,
    ) < 1:
        raise ValueError("history, max-length, batch-size, epochs, and negative counts must be positive")
    if args.max_train_positives < 0 or args.max_valid_users < 0:
        raise ValueError("max-train-positives and max-valid-users cannot be negative")

    articles = read_articles(args.dataset_dir / "articles.json")
    sequences = read_sequences(args.dataset_dir / "interactions.json", articles)
    training, validation, popularity = build_examples(
        sequences,
        articles,
        max_history=args.max_history,
        max_train_positives=args.max_train_positives,
        max_valid_users=args.max_valid_users,
        negatives_per_positive=args.negatives_per_positive,
        validation_negatives=args.validation_negatives,
        seed=args.seed,
    )
    if not training or not validation:
        raise ValueError("the dataset needs usable article metadata and at least three interactions for some users")

    args.output.mkdir(parents=True, exist_ok=True)
    tokenizer = AutoTokenizer.from_pretrained(args.model)
    model = AutoModelForSequenceClassification.from_pretrained(args.model, num_labels=2)
    training_args = TrainingArguments(
        output_dir=str(args.output / "trainer-state"),
        num_train_epochs=args.epochs,
        per_device_train_batch_size=args.batch_size,
        learning_rate=2e-5,
        weight_decay=0.01,
        save_strategy="no",
        report_to="none",
        logging_strategy="epoch",
        dataloader_pin_memory=False,
        dataloader_num_workers=0,
        remove_unused_columns=False,
        use_cpu=args.cpu,
        seed=args.seed,
        data_seed=args.seed,
    )
    trainer = Trainer(
        model=model,
        args=training_args,
        train_dataset=RankingDataset(training),
        data_collator=PairCollator(tokenizer, args.max_length),
        processing_class=tokenizer,
    )
    trainer.train()
    prediction = trainer.predict(RankingDataset(validation))
    probabilities = torch.softmax(torch.as_tensor(prediction.predictions), dim=-1)[:, 1].tolist()
    metrics = {
        "fine_tuned_transformer": ranking_metrics(validation, probabilities),
        "popularity_baseline": ranking_metrics(
            validation, [float(popularity[example.article_id]) for example in validation]
        ),
    }

    trainer.save_model(str(args.output))
    tokenizer.save_pretrained(args.output)
    report = {
        "dataset": "Informfully IDEA",
        "base_model": args.model,
        "device": str(training_args.device),
        "train_pairs": len(training),
        "validation_users": len({example.group for example in validation}),
        "metrics": metrics,
        "evaluation": "one held-out next interaction per user ranked against sampled articles published by the interaction time",
    }
    (args.output / "metrics.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
