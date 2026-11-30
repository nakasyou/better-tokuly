#!/usr/bin/env python3
"""Fine-tune a text Transformer to rank candidates from an IDEA-shaped export."""

from __future__ import annotations

import argparse
import json
import math
import random
from bisect import bisect_right
from collections import Counter, defaultdict
from dataclasses import dataclass
from datetime import datetime, timezone
from itertools import groupby
from pathlib import Path

import torch
from torch.utils.data import Dataset
from torchmetrics.retrieval import RetrievalMRR, RetrievalNormalizedDCG, RetrievalRecall
from transformers import AutoModelForSequenceClassification, AutoTokenizer, Trainer, TrainingArguments

DEFAULT_MODEL = "google-bert/bert-base-multilingual-cased"
DEFAULT_MODEL_REVISION = "3f076fdb1ab68d5b2880cb87a0886f315b8146f8"
DEFAULT_AFFINITY_HALF_LIFE_DAYS = 30
SERVING_POOL_SIZE = 500


@dataclass(frozen=True)
class Article:
    outlet: str
    categories: tuple[str, ...]
    published_at: float

    def features_at(self, available_at: float) -> str:
        age_hours = max(available_at - self.published_at, 0.0) / 3600.0
        if age_hours < 6:
            age = "under 6 hours"
        elif age_hours < 24:
            age = "6 to 24 hours"
        elif age_hours < 72:
            age = "1 to 3 days"
        elif age_hours < 168:
            age = "3 to 7 days"
        else:
            age = "7 or more days"
        return " [SEP] ".join(part for part in (self.outlet, *self.categories, f"Age: {age}") if part)


@dataclass(frozen=True)
class Interaction:
    occurred_at: float
    article_id: str


@dataclass(frozen=True)
class Example:
    history: str
    article_id: str
    article_features: str
    published_at: float
    label: int
    group: int
    fallback_score: float = 0.0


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
        categories = list(dict.fromkeys(categories))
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


def article_history(article_ids: list[str], articles: dict[str, Article], max_history: int, available_at: float) -> str:
    return " [SEP] ".join(articles[article_id].features_at(available_at) for article_id in article_ids[-max_history:])


def latest_click_history(events: list[Interaction]) -> list[str]:
    """Match the serving history: one row per article, ordered by last click."""
    last_clicked_at = {event.article_id: event.occurred_at for event in events}
    return sorted(last_clicked_at, key=lambda article_id: (last_clicked_at[article_id], article_id))


def sample_negatives(
    candidates: list[str],
    publication_times: list[float],
    articles: dict[str, Article],
    available_at: float,
    consumed: set[str],
    count: int,
    rng: random.Random,
) -> list[str]:
    eligible = [article_id for article_id in serving_pool(candidates, publication_times, available_at) if article_id not in consumed]
    rng.shuffle(eligible)
    return eligible[:count]


def serving_pool(candidates: list[str], publication_times: list[float], available_at: float) -> list[str]:
    available_end = bisect_right(publication_times, available_at)
    available_start = max(available_end - SERVING_POOL_SIZE, 0)
    return candidates[available_start:available_end]


def affinity_at(
    history: list[Interaction], articles: dict[str, Article], available_at: float, half_life_days: int
) -> dict[str, float]:
    """Mirror the feed's click-only tag affinity at a validation timestamp."""
    half_life_seconds = float(half_life_days * 24 * 60 * 60)
    states: dict[str, tuple[float, float]] = {}
    seen_articles: set[str] = set()
    for event in history:
        if event.article_id in seen_articles:
            continue
        seen_articles.add(event.article_id)
        for tag in set(articles[event.article_id].categories):
            score, updated_at = states.get(tag, (0.0, event.occurred_at))
            decayed = score * 0.5 ** (max(event.occurred_at - updated_at, 0.0) / half_life_seconds)
            states[tag] = (min(20.0, max(-20.0, decayed + 1.0)), event.occurred_at)
    return {
        tag: score * 0.5 ** (max(available_at - updated_at, 0.0) / half_life_seconds)
        for tag, (score, updated_at) in states.items()
    }


def feed_score(article: Article, affinity: dict[str, float], available_at: float) -> float:
    age_hours = max(available_at - article.published_at, 0.0) / 3600.0
    freshness = 0.5 ** (age_hours / 36.0)
    interest = sum(affinity.get(tag, 0.0) for tag in sorted(set(article.categories)))
    return freshness * math.exp(min(6.0, max(-6.0, interest)) * 0.35)


def build_examples(
    sequences: dict[str, list[Interaction]],
    articles: dict[str, Article],
    *,
    max_history: int,
    max_train_positives: int,
    max_valid_users: int,
    negatives_per_positive: int,
    validation_negatives: int,
    validation_fraction: float,
    seed: int,
    affinity_half_life_days: int = DEFAULT_AFFINITY_HALF_LIFE_DAYS,
) -> tuple[list[Example], list[Example], Counter[str], float]:
    rng = random.Random(seed)
    all_events = sorted(event.occurred_at for user_events in sequences.values() for event in user_events)
    if len(all_events) < 2:
        raise ValueError("the dataset needs at least two dated interactions")
    cutoff_index = min(max(int(len(all_events) * (1 - validation_fraction)), 1), len(all_events) - 1)
    validation_cutoff = all_events[cutoff_index]

    published = sorted((article.published_at, article_id) for article_id, article in articles.items())
    publication_times = [published_at for published_at, _ in published]
    published_ids = [article_id for _, article_id in published]
    training_positives: list[tuple[str, str, set[str], float]] = []
    validation_users: list[tuple[str, list[Interaction], list[str], set[str], float]] = []
    popularity: Counter[str] = Counter()

    for user_id, events in sorted(sequences.items()):
        training_events = [event for event in events if event.occurred_at < validation_cutoff]
        training_items = [event.article_id for event in training_events]
        if not training_items:
            continue
        popularity.update(set(training_items))
        training_history: list[str] = []
        seen_training: set[str] = set()
        for occurred_at, same_time_events in groupby(training_events, key=lambda event: event.occurred_at):
            same_time_items = list(dict.fromkeys(event.article_id for event in same_time_events))
            new_items = [article_id for article_id in same_time_items if article_id not in seen_training]
            reachable_items = set(serving_pool(published_ids, publication_times, occurred_at))
            train_targets = [article_id for article_id in new_items if article_id in reachable_items]
            if training_history and train_targets:
                history = article_history(training_history, articles, max_history, occurred_at)
                consumed_prefix = seen_training | set(same_time_items)
                for article_id in train_targets:
                    training_positives.append((history, article_id, consumed_prefix, occurred_at))
            for article_id in same_time_items:
                if article_id in training_history:
                    training_history.remove(article_id)
                training_history.append(article_id)
            seen_training.update(same_time_items)

        # Simulate a reader continuing after the global cutoff. Repeated reads
        # update history, but the target must be a previously unseen article.
        history_items = latest_click_history(training_events)
        history_events = training_events.copy()
        seen = set(training_items)
        validation_events = [event for event in events if event.occurred_at >= validation_cutoff]
        for occurred_at, same_time_events in groupby(validation_events, key=lambda event: event.occurred_at):
            same_time_events = list(same_time_events)
            same_time_items = list(dict.fromkeys(event.article_id for event in same_time_events))
            new_items = [article_id for article_id in same_time_items if article_id not in seen]
            reachable_items = set(serving_pool(published_ids, publication_times, occurred_at))
            validation_targets = [article_id for article_id in new_items if article_id in reachable_items]
            if validation_targets:
                validation_users.append(
                    (
                        article_history(history_items, articles, max_history, occurred_at),
                        history_events.copy(),
                        validation_targets,
                        seen | set(same_time_items),
                        occurred_at,
                    )
                )
                break
            for article_id in same_time_items:
                if article_id in history_items:
                    history_items.remove(article_id)
                history_items.append(article_id)
            history_events.extend(same_time_events)
            seen.update(same_time_items)

    if max_train_positives:
        rng.shuffle(training_positives)
        training_positives = training_positives[:max_train_positives]
    rng.shuffle(validation_users)
    validation_users = validation_users[:max_valid_users] if max_valid_users else validation_users

    training: list[Example] = []
    for history, positive_id, consumed, available_at in training_positives:
        training.append(
            Example(
                history,
                positive_id,
                articles[positive_id].features_at(available_at),
                articles[positive_id].published_at,
                1,
                -1,
            )
        )
        for negative_id in sample_negatives(
            published_ids, publication_times, articles, available_at, consumed, negatives_per_positive, rng
        ):
            training.append(
                Example(
                    history,
                    negative_id,
                    articles[negative_id].features_at(available_at),
                    articles[negative_id].published_at,
                    0,
                    -1,
                )
            )

    validation: list[Example] = []
    for group, (history, history_events, positive_ids, consumed, available_at) in enumerate(validation_users):
        affinity = affinity_at(history_events, articles, available_at, half_life_days=affinity_half_life_days)
        for positive_id in positive_ids:
            validation.append(
                Example(
                    history,
                    positive_id,
                    articles[positive_id].features_at(available_at),
                    articles[positive_id].published_at,
                    1,
                    group,
                    feed_score(articles[positive_id], affinity, available_at),
                )
            )
        for negative_id in sample_negatives(
            published_ids, publication_times, articles, available_at, consumed, validation_negatives, rng
        ):
            validation.append(
                Example(
                    history,
                    negative_id,
                    articles[negative_id].features_at(available_at),
                    articles[negative_id].published_at,
                    0,
                    group,
                    feed_score(articles[negative_id], affinity, available_at),
                )
            )
    return training, validation, popularity, validation_cutoff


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
    ordered_scores = [0.0] * len(examples)
    groups: dict[int, list[int]] = defaultdict(list)
    for index, example in enumerate(examples):
        groups[example.group].append(index)
    for indexes in groups.values():
        # Use freshness, then article ID, for tied scores so retrieval metrics
        # do not depend on the input row order.
        ranked = sorted(
            indexes,
            key=lambda index: (-scores[index], -examples[index].published_at, examples[index].article_id),
        )
        for rank, index in enumerate(ranked):
            ordered_scores[index] = float(len(ranked) - rank)

    predictions = torch.tensor(ordered_scores, dtype=torch.float32)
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
    parser.add_argument(
        "dataset_dir", type=Path, help="directory with articles.json and interactions.json from an IDEA-shaped export"
    )
    parser.add_argument(
        "--dataset-source",
        choices=("tokuly-opt-in-export", "informfully-idea"),
        required=True,
        help="operator-supplied source label for metrics.json; the input directory is not verified",
    )
    parser.add_argument("--model", default=DEFAULT_MODEL)
    parser.add_argument(
        "--model-revision",
        help="Hugging Face revision to train from; use a commit SHA for reproducible custom-model runs",
    )
    parser.add_argument("--output", type=Path, default=Path(__file__).resolve().parent / "artifacts")
    parser.add_argument("--max-history", type=int, default=20)
    parser.add_argument("--max-length", type=int, default=256)
    parser.add_argument("--max-train-positives", type=int, default=3000)
    parser.add_argument("--max-valid-users", type=int, default=200)
    parser.add_argument("--negatives-per-positive", type=int, default=4)
    parser.add_argument("--validation-negatives", type=int, default=49)
    parser.add_argument("--validation-fraction", type=float, default=0.2)
    parser.add_argument(
        "--affinity-half-life-days",
        type=int,
        default=DEFAULT_AFFINITY_HALF_LIFE_DAYS,
        help="match TOKULY_NEWS_AFFINITY_HALF_LIFE_DAYS when comparing the feed baseline",
    )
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
    if not 0 < args.validation_fraction < 1:
        raise ValueError("validation-fraction must be between 0 and 1")
    if args.affinity_half_life_days < 1:
        raise ValueError("affinity-half-life-days must be positive")

    articles = read_articles(args.dataset_dir / "articles.json")
    sequences = read_sequences(args.dataset_dir / "interactions.json", articles)
    training, validation, popularity, validation_cutoff = build_examples(
        sequences,
        articles,
        max_history=args.max_history,
        max_train_positives=args.max_train_positives,
        max_valid_users=args.max_valid_users,
        negatives_per_positive=args.negatives_per_positive,
        validation_negatives=args.validation_negatives,
        validation_fraction=args.validation_fraction,
        affinity_half_life_days=args.affinity_half_life_days,
        seed=args.seed,
    )
    if not training or not validation:
        raise ValueError("the dataset needs metadata, pre-cutoff history, and unseen post-cutoff interactions")

    args.output.mkdir(parents=True, exist_ok=True)
    model_revision = args.model_revision
    if model_revision is None and args.model == DEFAULT_MODEL:
        model_revision = DEFAULT_MODEL_REVISION
    model_load_kwargs = {"revision": model_revision} if model_revision is not None else {}
    tokenizer = AutoTokenizer.from_pretrained(args.model, **model_load_kwargs)
    model = AutoModelForSequenceClassification.from_pretrained(
        args.model, num_labels=2, **model_load_kwargs
    )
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
        "feed_score_category_proxy_baseline": ranking_metrics(
            validation, [example.fallback_score for example in validation]
        ),
    }

    trainer.save_model(str(args.output))
    tokenizer.save_pretrained(args.output)
    report = {
        "dataset": args.dataset_source,
        "base_model": args.model,
        "base_model_revision": model_revision,
        "device": str(training_args.device),
        "interaction_timestamp_precision": (
            "UTC day" if args.dataset_source == "tokuly-opt-in-export" else "as published by source"
        ),
        "candidate_catalog_scope": (
            "articles clicked by the opted-in cohort; not the full Tokuly feed"
            if args.dataset_source == "tokuly-opt-in-export"
            else "articles present in the public IDEA dataset"
        ),
        "max_history": args.max_history,
        "max_length": args.max_length,
        "validation_fraction": args.validation_fraction,
        "affinity_half_life_days": args.affinity_half_life_days,
        "serving_pool_size": SERVING_POOL_SIZE,
        "validation_cutoff_utc": datetime.fromtimestamp(validation_cutoff, timezone.utc).isoformat(),
        "train_pairs": len(training),
        "validation_users": len({example.group for example in validation}),
        "metrics": metrics,
        "evaluation": "first unseen post-cutoff event group with targets in the simulated latest-500 published-article pool, ranked against time-available sampled articles; ties use publication time then article ID",
    }
    (args.output / "metrics.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
