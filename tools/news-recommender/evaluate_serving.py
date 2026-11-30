#!/usr/bin/env python3
"""Offline simulation of Tokuly's 64-slot news rerank policy on IDEA-shaped data."""

from __future__ import annotations

import argparse
import json
import random
import string
import sys
from collections import Counter, defaultdict
from itertools import groupby
from pathlib import Path
from typing import Callable

import numpy as np
import torch
from transformers import AutoModelForSequenceClassification, AutoTokenizer

sys.path.insert(0, str(Path(__file__).resolve().parent))
import train as trainer  # noqa: E402

MAX_U64 = (1 << 64) - 1
PHI = 0x9E3779B97F4A7C15
TOKEN_ALPHABET = string.digits + string.ascii_uppercase + string.ascii_lowercase
RANDOM_PERCENT = 20
RERANK_WINDOW = 64
SEED_REPEATS = 10
INFERENCE_BATCH_SIZE = 32
MISTRAL_MODEL_TYPES = {"mistral", "mistral3", "voxtral", "ministral", "pixtral"}


def queries_from_full_validation(data: Path, validation_fraction: float, max_history: int):
    articles = trainer.read_articles(data / "articles.json")
    sequences = trainer.read_sequences(data / "interactions.json", articles)
    all_events = sorted(event.occurred_at for events in sequences.values() for event in events)
    cutoff_index = min(max(int(len(all_events) * (1.0 - validation_fraction)), 1), len(all_events) - 1)
    cutoff = all_events[cutoff_index]
    published = sorted((article.published_at, article_id) for article_id, article in articles.items())
    publication_times = [published_at for published_at, _ in published]
    published_ids = [article_id for _, article_id in published]
    queries = []
    popularity: Counter[str] = Counter()

    for _, events in sorted(sequences.items()):
        training_events = [event for event in events if event.occurred_at < cutoff]
        if not training_events:
            continue
        popularity.update({event.article_id for event in training_events})
        history_items = trainer.latest_click_history(training_events)
        history_events = training_events.copy()
        seen = {event.article_id for event in training_events}
        validation_events = [event for event in events if event.occurred_at >= cutoff]

        for occurred_at, same_time_events in groupby(validation_events, key=lambda event: event.occurred_at):
            same_time_events = list(same_time_events)
            same_time_items = list(dict.fromkeys(event.article_id for event in same_time_events))
            new_items = [article_id for article_id in same_time_items if article_id not in seen]
            available = set(trainer.serving_pool(published_ids, publication_times, occurred_at))
            targets = [article_id for article_id in new_items if article_id in available]
            if targets:
                queries.append(
                    {
                        "history": trainer.article_history(history_items, articles, max_history, occurred_at),
                        "history_events": history_events.copy(),
                        "clicked": {event.article_id for event in history_events},
                        "targets": set(targets),
                        "at": occurred_at,
                    }
                )
                break

            for article_id in same_time_items:
                if article_id in history_items:
                    history_items.remove(article_id)
                history_items.append(article_id)
            history_events.extend(same_time_events)
            seen.update(same_time_items)

    if not queries:
        raise ValueError("the dataset needs an unseen post-cutoff interaction in the available article pool")
    return articles, queries, published_ids, publication_times, cutoff, popularity


def next_splitmix64(state: int) -> tuple[int, int]:
    state = (state + PHI) & MAX_U64
    value = state
    value = ((value ^ (value >> 30)) * 0xBF58476D1CE4E5B9) & MAX_U64
    value = ((value ^ (value >> 27)) * 0x94D049BB133111EB) & MAX_U64
    return state, value ^ (value >> 31)


def rust_shuffle(values: list[str], seed: int) -> list[str]:
    result = values.copy()
    state = seed
    for index in range(len(result) - 1, 0, -1):
        state, value = next_splitmix64(state)
        target = value % (index + 1)
        result[index], result[target] = result[target], result[index]
    return result


def fnv_seed(token: str) -> int:
    value = 0xCBF29CE484222325
    for byte in token.encode("ascii"):
        value = ((value ^ byte) * 0x100000001B3) & MAX_U64
    return value


def recommend(base_order: list[str], initial_order: list[str], clicked: set[str], token: str):
    random_order = rust_shuffle(
        [article_id for article_id in initial_order if article_id not in clicked], fnv_seed(token)
    )
    used: set[str] = set()
    result: list[tuple[str, bool]] = []
    ranked_index = random_index = owed = 0
    while len(result) < len(base_order):
        owed += RANDOM_PERCENT
        if owed >= 100:
            owed -= 100
            while random_index < len(random_order):
                article_id = random_order[random_index]
                random_index += 1
                if article_id not in used:
                    used.add(article_id)
                    result.append((article_id, True))
                    break
            if len(result) % 5 == 0:
                continue
        while ranked_index < len(base_order) and base_order[ranked_index] in used:
            ranked_index += 1
        if ranked_index >= len(base_order):
            break
        article_id = base_order[ranked_index]
        ranked_index += 1
        used.add(article_id)
        result.append((article_id, False))
    return result


def metrics(targets: set[str], ranked: list[str]) -> tuple[float, float, float]:
    target_ranks = [rank for rank, article_id in enumerate(ranked, 1) if article_id in targets]
    if not target_ranks:
        return 0.0, 0.0, 0.0
    hits = [rank for rank in target_ranks if rank <= 10]
    reciprocal_rank = 1.0 / target_ranks[0]
    recall = len(hits) / len(targets)
    dcg = sum(1.0 / np.log2(rank + 1.0) for rank in hits)
    ideal_count = min(len(targets), 10)
    ideal = sum(1.0 / np.log2(rank + 1.0) for rank in range(1, ideal_count + 1))
    return reciprocal_rank, recall, dcg / ideal


def rerank(
    baseline: list[tuple[str, bool]], clicked: set[str], score_for_article: Callable[[str], float]
) -> list[tuple[str, bool]]:
    result = baseline.copy()
    positions = [
        position
        for position, (article_id, random_pick) in enumerate(result[:RERANK_WINDOW])
        if not random_pick and article_id not in clicked
    ]
    previous_position = {result[position][0]: position for position in positions}
    ranked = sorted(
        previous_position,
        key=lambda article_id: (-score_for_article(article_id), previous_position[article_id]),
    )
    for position, article_id in zip(positions, ranked, strict=True):
        result[position] = (article_id, False)
    return result


def score_records(records, tokenizer, model, device: torch.device, max_length: int):
    scores: dict[int, dict[str, float]] = defaultdict(dict)
    print(f"{device} model loaded; scoring {len(records):,} eligible pairs", flush=True)

    for start in range(0, len(records), INFERENCE_BATCH_SIZE):
        chunk = records[start : start + INFERENCE_BATCH_SIZE]
        encoded = tokenizer(
            [history for _, _, history, _ in chunk],
            [candidate for _, _, _, candidate in chunk],
            max_length=max_length,
            truncation="longest_first",
            padding=True,
            return_tensors="pt",
        )
        encoded = {key: value.to(device) for key, value in encoded.items()}
        with torch.inference_mode():
            logits = model(**encoded).logits
            deltas = (logits[:, 1] - logits[:, 0]).float().cpu().tolist()
        for (query_index, article_id, _, _), score in zip(chunk, deltas, strict=True):
            scores[query_index][article_id] = float(score)
        done = start + len(chunk)
        if done % (INFERENCE_BATCH_SIZE * 20) == 0 or done == len(records):
            print(f"scored {done:,}/{len(records):,} pairs", flush=True)
    return scores


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dataset_dir", type=Path, help="IDEA-shaped articles.json/interactions.json directory")
    parser.add_argument("model_dir", type=Path, help="Hugging Face model directory produced by train.py")
    parser.add_argument("--evaluation-dataset", required=True, help="label for the data being evaluated")
    parser.add_argument("--output", type=Path, help="metrics output path (default: model_dir/serving-metrics.json)")
    parser.add_argument("--dataset-revision", help="source dataset revision, if known")
    parser.add_argument("--seed-repeats", type=int, default=SEED_REPEATS)
    args = parser.parse_args()
    if args.seed_repeats < 1:
        parser.error("--seed-repeats must be positive")

    # Check the SplitMix64 implementation against rand_xoshiro's reference vector.
    state, observed = 1477776061723855037, []
    for _ in range(3):
        state, output = next_splitmix64(state)
        observed.append(output)
    assert observed == [1985237415132408290, 2979275885539914483, 13511426838097143398]

    trained_metrics = json.loads((args.model_dir / "metrics.json").read_text())
    max_length = int(trained_metrics["max_length"])
    max_history = int(trained_metrics["max_history"])
    validation_fraction = float(trained_metrics["validation_fraction"])
    affinity_half_life_days = int(trained_metrics["affinity_half_life_days"])
    articles, queries, published_ids, publication_times, cutoff, popularity = queries_from_full_validation(
        args.dataset_dir, validation_fraction, max_history
    )
    model_type = json.loads((args.model_dir / "config.json").read_text()).get("model_type")
    tokenizer_options = {}
    if model_type not in MISTRAL_MODEL_TYPES:
        # Transformers 4.57.3-4.x can misclassify local, large-vocabulary BERT tokenizers.
        tokenizer_options["fix_mistral_regex"] = False
    tokenizer = AutoTokenizer.from_pretrained(str(args.model_dir), **tokenizer_options)
    if torch.cuda.is_available():
        device = torch.device("cuda")
    elif torch.backends.mps.is_available():
        device = torch.device("mps")
    else:
        device = torch.device("cpu")
    model = AutoModelForSequenceClassification.from_pretrained(str(args.model_dir)).to(device).eval()

    query_state: list[dict] = []
    inference_records = []
    for query_index, query in enumerate(queries):
        affinity = trainer.affinity_at(query["history_events"], articles, query["at"], affinity_half_life_days)
        pool_ids = trainer.serving_pool(published_ids, publication_times, query["at"])
        clicked = query["clicked"]
        scored = {
            article_id: trainer.feed_score(articles[article_id], affinity, query["at"])
            * (0.25 if article_id in clicked else 1.0)
            for article_id in pool_ids
        }
        initial = sorted(pool_ids, key=lambda article_id: (articles[article_id].published_at, article_id), reverse=True)
        base_order = sorted(initial, key=lambda article_id: scored[article_id], reverse=True)
        assert query["targets"] <= set(pool_ids)
        candidate_ids = [article_id for article_id in base_order[: RERANK_WINDOW + 13] if article_id not in clicked]
        for article_id in candidate_ids:
            inference_records.append(
                (query_index, article_id, query["history"], articles[article_id].features_at(query["at"]))
            )
        query_state.append(
            {
                "targets": query["targets"],
                "clicked": clicked,
                "initial_order": initial,
                "base_order": base_order,
            }
        )

    print(
        f"queries={len(queries)}, cutoff={trainer.datetime.fromtimestamp(cutoff, trainer.timezone.utc).isoformat()}, "
        f"candidate pool min={min(len(q['base_order']) for q in query_state)}, "
        f"max={max(len(q['base_order']) for q in query_state)}, model pairs={len(inference_records):,}",
        flush=True,
    )
    model_scores = score_records(inference_records, tokenizer, model, device, max_length)

    token_rng = random.Random(0x84564)
    rows = {"feed_score_category_proxy": [], "popularity_baseline": [], "transformer": []}
    for _ in range(args.seed_repeats):
        for query_index, query in enumerate(query_state):
            token = "".join(token_rng.choice(TOKEN_ALPHABET) for _ in range(12))
            baseline = recommend(query["base_order"], query["initial_order"], query["clicked"], token)
            model_order = rerank(
                baseline,
                query["clicked"],
                lambda article_id: model_scores[query_index][article_id],
            )
            rows["feed_score_category_proxy"].append(metrics(query["targets"], [item[0] for item in baseline]))
            popularity_order = rerank(
                baseline, query["clicked"], lambda article_id: float(popularity[article_id])
            )
            rows["popularity_baseline"].append(
                metrics(query["targets"], [item[0] for item in popularity_order])
            )
            rows["transformer"].append(metrics(query["targets"], [item[0] for item in model_order]))

    report = {
        "training_dataset_source": trained_metrics["dataset"],
        "evaluation_dataset": args.evaluation_dataset,
        "dataset_revision": args.dataset_revision,
        "validation_cutoff_utc": trainer.datetime.fromtimestamp(cutoff, trainer.timezone.utc).isoformat(),
        "validation_queries": len(queries),
        "seed_repeats_per_query": args.seed_repeats,
        "training_settings": {
            "max_history": max_history,
            "max_length": max_length,
            "validation_fraction": validation_fraction,
            "affinity_half_life_days": affinity_half_life_days,
        },
        "candidate_pool_size": {
            "min": min(len(q["base_order"]) for q in query_state),
            "max": max(len(q["base_order"]) for q in query_state),
        },
        "model_inference_device": str(device),
        "random_slots": "Rust 20% policy with FNV-1a cursor seed and SplitMix64 shuffle; synthetic 12-char base62 tokens",
        "rerank_window": RERANK_WINDOW,
        "model_pairs_scored": len(inference_records),
        "metrics_averaged_over_queries_and_synthetic_tokens": {
            label: {
                "mrr": float(np.mean([row[0] for row in values])),
                "recall@10": float(np.mean([row[1] for row in values])),
                "ndcg@10": float(np.mean([row[2] for row in values])),
            }
            for label, values in rows.items()
        },
        "limitations": [
            "IDEA is English UK news, not Tokuly's Japanese feed.",
            "Candidate tie order uses public article IDs, not production UUIDs.",
            "The dataset cannot reproduce Tokuly visibility/removal filters, source defaults, or title-derived tags.",
            "Synthetic cursor tokens sample the random-slot policy, not historical live sessions.",
        ],
    }
    output = args.output or args.model_dir / "serving-metrics.json"
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2), flush=True)


if __name__ == "__main__":
    main()
