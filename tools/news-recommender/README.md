# News recommender experiments

This tool contains two offline experiments. `train.py` fits an item-sequence baseline from local Tokuly click history. `train_mind.py` fine-tunes a pretrained language Transformer to score each impression candidate from recent news history, following the candidate-ranking shape of [x-algorithm](https://github.com/xai-org/x-algorithm). On Apple Silicon, both use PyTorch's MPS backend when available.

Use Python 3.11–3.14 and `uv`. Export recent local interactions with a private pseudonymization key, then train:

```sh
eval "$(tools/dev/infra.sh env)"
export TOKULY_NEWS_EXPORT_SALT="$(openssl rand -hex 32)"
python3 tools/news-recommender/export.py tools/news-recommender/interactions.csv
uv run --project tools/news-recommender --python 3.14 python tools/news-recommender/train.py \
  tools/news-recommender/interactions.csv --output tools/news-recommender/artifacts
```

For the MIND benchmark, obtain the train and dev archives from the [official MIND site](https://msnews.github.io/), accept its terms, and extract them before running. The [Hugging Face dataset card](https://huggingface.co/datasets/Recommenders/MIND) describes the same benchmark and its research-only license. The default English encoder is [`google-bert/bert-base-uncased`](https://huggingface.co/google-bert/bert-base-uncased) (Apache-2.0).

```sh
uv run --project tools/news-recommender --python 3.14 python tools/news-recommender/train_mind.py \
  MINDsmall_train MINDsmall_dev --output tools/news-recommender/mind-artifacts
```

`export.py` reads at most the last 180 days from `news_clicks` in `TOKULY_DATABASE_URL`, which can be set by sourcing `tools/dev/infra.sh env`. It requires `TOKULY_NEWS_EXPORT_SALT` and writes HMAC-SHA256 pseudonyms instead of user IDs to an owner-only file. Keep the salt and export local. The CSV has one row per interaction with `user_id,item_id,timestamp,title,summary`; timestamps accept Unix seconds or ISO 8601. The table stores one row per user/article and `last_clicked_at`, so it supplies a sequence of distinct articles rather than every repeat click. The trainer keeps the newest row for a duplicate user/article pair.

The final article for each user with at least three distinct clicks is held out for validation. The item vocabulary comes only from training prefixes; final clicks not seen in any training prefix are counted as cold-start validation users and excluded from warm-start ranking metrics. Training examples use earlier prefixes. `metrics.json` reports the warm-start and cold-start validation counts plus Recall@K and NDCG@K for the Transformer and a popularity baseline. The `.pt` artifact is local and is not meant to be committed; it contains item identifiers from the input export.

The MIND fine-tune is an English benchmark, not a Tokuly production model. MIND is provided for research under Microsoft Research License Terms; do not deploy or distribute its fine-tuned weights without checking that license. Neither experiment currently loads a model in the Rust feed service.
