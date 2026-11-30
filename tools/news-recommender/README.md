# News recommender experiment

This offline experiment fine-tunes a multilingual BERT ranker from an IDEA-shaped export. For Tokuly training, create the input with `tokuly news-training-export`; the command includes only consenting adults' eligible clicks. The export is pseudonymized behavioral data and remains sensitive. Keep it in a trusted, private directory outside the repository and never commit, upload, or publish it. The training script reads the two JSON files directly and does not connect to Tokuly's database.

## Train from the Tokuly export

Run the export command in a trusted environment with access to the configured Tokuly database. It refuses an existing output directory and writes owner-only files. The generated directory contains `articles.json` and `interactions.json` in the format consumed by `train.py`.

From the project root, keep both the export and resulting checkpoint in a private local directory:

    private_root="$(mktemp -d)"
    export_dir="$private_root/export"
    model_dir="$private_root/model"
    tokuly news-training-export --out "$export_dir" --days 180
    uv run --project tools/news-recommender --python 3.14 python tools/news-recommender/train.py \
      "$export_dir" --dataset-source tokuly-opt-in-export --output "$model_dir"

The export contains, at most, each eligible reader's latest click per article since opt-in and within the requested window (180 days by default). Each reader receives a fresh random ID for that export, and click times are rounded to the UTC day. Because exact same-day ordering is lost, `train.py` treats each event as available at UTC midnight and skips a click if its article's precise publication timestamp is later that day. Candidate availability and article-age features therefore use a day-start approximation. The export includes metadata only for articles clicked by that cohort, so its candidate catalog is not the full Tokuly feed. Keep the export and trained checkpoint private unless a separate review approves publishing derived artifacts. Neither file is copied into the repository by this workflow.

The script uses Hugging Face Trainer, which selects Apple's MPS device when available, CUDA on supported Linux machines, or CPU otherwise. Pass `--cpu` to force CPU. The default model is `google-bert/bert-base-multilingual-cased`, pinned to Hub commit `3f076fdb1ab68d5b2880cb87a0886f315b8146f8`. Use `--model-revision` to select a different revision; use a commit SHA for reproducible custom-model runs. The chosen revision string is recorded in `metrics.json`.

## Public IDEA benchmark

To reproduce the public-data benchmark separately, clone Informfully's dataset repository and label that run explicitly:

    git clone https://github.com/Informfully/Datasets.git /tmp/Informfully-Datasets
    git -C /tmp/Informfully-Datasets checkout 9a71a3e439daf3e0efc933b1927907235afa0575
    uv run --project tools/news-recommender --python 3.14 python tools/news-recommender/train.py \
      /tmp/Informfully-Datasets/IDEA/dataset --dataset-source informfully-idea \
      --output /tmp/tokuly-news-ranker-idea-benchmark

To compare those weights in the serving-shaped replay, run:

    uv run --project tools/news-recommender --python 3.14 python tools/news-recommender/evaluate_serving.py \
      /tmp/Informfully-Datasets/IDEA/dataset /tmp/tokuly-news-ranker-idea-benchmark \
      --evaluation-dataset informfully-idea \
      --dataset-revision 9a71a3e439daf3e0efc933b1927907235afa0575

IDEA covers UK news in English; its benchmark does not establish ranking quality for Japanese Tokuly feeds. Do not mix public benchmark interactions and Tokuly exports in one training run without making the sources and consent scope explicit.

The `--dataset-source` value is an operator-supplied label recorded in `metrics.json`; the script does not verify the input directory's provenance. Use the label matching the data actually supplied. The default model is `google-bert/bert-base-multilingual-cased`.

For either source, the default run samples up to 3,000 positive training examples and uses four unseen articles from the 500 newest articles published by each event time as training negatives. A single global timestamp cutoff separates roughly the earliest 80% of interactions for training from later interactions for validation, so neither model training nor either baseline sees post-cutoff events. Training positives and validation targets are limited to a simulated pool of the 500 newest published articles present in the input directory; when a user's first unseen post-cutoff click is outside the pool, their history advances until an in-pool target is found. Each validation target is ranked against up to 49 sampled unseen articles from that same pool. Unseen in-pool articles clicked at the same timestamp are treated as simultaneous positives in one slate. Validation users are sampled deterministically with the configured seed. Recall@10, MRR, and NDCG@10 come from TorchMetrics retrieval metrics; tied scores break by newest publication time and then article ID. For a Tokuly export, the catalog contains only articles clicked by the opted-in cohort, so these candidates do not represent the full feed; clicks on articles published after the beginning of their UTC click day are also omitted because their exact time is unknown. The simulated pool does not reproduce Tokuly's historical visibility/removal filters or its UUID tie order, and the sampled slate does not reproduce inference's 64-position rerank window. These results are an offline experiment, not a production quality claim.

The category proxy applies the current deterministic feed score: 36-hour article freshness half-life, plus click-only category affinity with a configurable decay half-life (30 days by default), bounded tag scores, and the feed's interest gain and clamp. The Tokuly export contains no source defaults or title/summary-derived tags, and its clicked-article catalog is not the full feed, so it is not a full replay of production ranking. Random exploration slots are excluded because this compares deterministic retrieval scores. Recall@10, MRR, and NDCG@10 come from TorchMetrics retrieval metrics; tied scores break by newest publication time and then article ID. These sampled-candidate results are an offline experiment, not a production quality claim.

`evaluate_serving.py` adds a second, serving-shaped comparison. For each validation query, it constructs the same time-available article pool and feed-score order, applies the 20% random-slot policy, then reranks eligible non-random entries within the first 64 positions. It compares the feed-score order, a popularity baseline based on each article's distinct pre-cutoff readers, and the Transformer. Popularity and Transformer ties preserve their feed position. The script writes aggregate metrics only; it does not write user or interaction identifiers. Random-slot tokens are synthetic, and this replay does not reproduce Tokuly visibility/removal filters or production UUID tie order.

## Data and model licenses

The public Informfully dataset repository is MIT-licensed; the IDEA paper is CC BY 4.0. Credit Informfully and cite the paper when reusing those public data. Tokuly exports contain opted-in users' behavioral data and are not public datasets. The model uses outlet/category metadata and article-age buckets, not titles, summaries, URLs, or account identifiers. Export pseudonyms are used only to group events in memory and are not written to model inputs or metrics. The base model is Apache-2.0.

- Dataset: [Informfully/Datasets](https://github.com/Informfully/Datasets)
- Dataset paper: [IDEA – Informfully Dataset with Enhanced Attributes](https://ceur-ws.org/Vol-3898/paper1.pdf)
- Base model: [google-bert/bert-base-multilingual-cased](https://huggingface.co/google-bert/bert-base-multilingual-cased)

Model weights and metrics are written to the output directory. Keep outputs from Tokuly exports private until their release has been reviewed. The default `tools/news-recommender/artifacts/` output is ignored by Git, and the entire recommender tool is excluded from Docker build contexts; the workflow above writes to a private directory outside the repository.

## Export for the Rust ranker

After a checkpoint has passed review for the intended feed and release, export it to the runtime format:

    uv run --project tools/news-recommender --extra export --python 3.14 python tools/news-recommender/export_onnx.py \
      --model-dir "$model_dir" --output "$private_root/runtime"

The output directory contains `model.onnx`, `tokenizer.json`, and a checksum- and feature-versioned `manifest.json`. Keep the raw Tokuly export out of the runtime artifact and any public release. Publish a reviewed model artifact outside the repository and Docker build context. Set `TOKULY_NEWS_RANKER_MODEL_DIR` to the mounted directory to enable inference. If it is unset or the artifact cannot load, the existing non-ML ranking remains active. At serving time, the ranker uses recent local click history per request; this online history is not exported to the training pipeline.
