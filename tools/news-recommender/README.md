# News recommender experiment

This offline experiment fine-tunes a multilingual BERT ranker on the publicly released Informfully IDEA news dataset. It uses article outlet/category metadata, article-age buckets, and the dataset's interaction records to form next-article examples, then compares the model with popularity and a proxy that applies Tokuly's freshness/tag-affinity score to the dataset's categories. It does not pass scraped article titles or leads to the model, and it does not read Tokuly's database or use Tokuly user data. IDEA covers UK news in English, so this benchmark says nothing about ranking quality for Japanese Tokuly feeds.

## Run locally

Clone the public dataset repository, then run the experiment from the project root:

    git clone --depth 1 https://github.com/Informfully/Datasets.git /tmp/Informfully-Datasets
    uv run --project tools/news-recommender --python 3.14 python tools/news-recommender/train.py \
      /tmp/Informfully-Datasets/IDEA/dataset --output tools/news-recommender/artifacts

The script uses Hugging Face Trainer, which selects Apple's MPS device when available, CUDA on supported Linux machines, or CPU otherwise. Pass --cpu to force CPU. The default model is google-bert/bert-base-multilingual-cased.

The default run samples up to 3,000 positive training examples and uses four unseen articles from the 500 newest articles published by each event time as training negatives. A single global timestamp cutoff separates roughly the earliest 80% of interactions for training from later interactions for validation, so neither model training nor either baseline sees post-cutoff events. Training positives and validation targets are limited to a simulated pool of the 500 newest published IDEA articles; when a user's first unseen post-cutoff click is outside the pool, their history advances until an in-pool target is found. Each validation target is ranked against up to 49 sampled unseen articles from that same pool. Unseen in-pool articles clicked at the same timestamp are treated as simultaneous positives in one slate. Validation users are sampled deterministically with the configured seed. Recall@10, MRR, and NDCG@10 come from TorchMetrics retrieval metrics; tied scores break by newest publication time and then article ID. This pool does not reproduce Tokuly's historical visibility/removal filters or its UUID tie order, and the sampled slate does not reproduce inference's 64-position rerank window. These results are an offline experiment, not a production quality claim.

The category proxy applies the current deterministic feed score: 36-hour article freshness half-life, plus click-only category affinity with a configurable decay half-life (30 days by default), bounded tag scores, and the feed's interest gain and clamp. IDEA lacks Tokuly's source defaults and title/summary-derived tags, so this is not a full replay of the production feed. Random exploration slots are excluded because this compares deterministic retrieval scores. Recall@10, MRR, and NDCG@10 come from TorchMetrics retrieval metrics; tied scores break by newest publication time and then article ID. These sampled-candidate results are an offline experiment, not a production quality claim.

## Data and model licenses

The Informfully repository licenses its contents under MIT; the IDEA paper is CC BY 4.0. Give credit to Informfully and cite the paper when reusing the data. The model uses only outlet/category metadata from articles, not scraped article text, surveys, or user-profile fields. Released interaction IDs are used only to group events in memory and are not written to the model or metrics. The base model is Apache-2.0.

- Dataset: [Informfully/Datasets](https://github.com/Informfully/Datasets)
- Dataset paper: [IDEA – Informfully Dataset with Enhanced Attributes](https://ceur-ws.org/Vol-3898/paper1.pdf)
- Base model: [google-bert/bert-base-multilingual-cased](https://huggingface.co/google-bert/bert-base-multilingual-cased)

Model weights and metrics stay under the local artifacts/ directory and are excluded from Docker build contexts. The offline experiment does not access Tokuly's database or collect Tokuly user data.

## Export for the Rust ranker

After training, export the local checkpoint to the runtime format:

    uv run --project tools/news-recommender --extra export --python 3.14 python tools/news-recommender/export_onnx.py

The output directory contains `model.onnx`, `tokenizer.json`, and a checksum- and feature-versioned `manifest.json`. Only publish a model artifact after held-out evaluation shows a useful improvement over the feed-score category proxy; keep weights outside the repository and Docker build context. Set `TOKULY_NEWS_RANKER_MODEL_DIR` to the mounted directory to enable inference. If it is unset or the artifact cannot load, the existing non-ML ranking remains active. The ranker uses recent local click history only for each request; that history is not exported to the training pipeline.
