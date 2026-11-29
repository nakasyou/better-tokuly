# News recommender experiment

This offline experiment fine-tunes a multilingual BERT ranker on the publicly released Informfully IDEA news dataset. It uses article outlet/category metadata and the dataset's interaction records to form next-article examples, then compares the model with a popularity baseline. It does not pass scraped article titles or leads to the model, and it does not read Tokuly's database or use Tokuly user data. IDEA covers UK news in English, so this benchmark says nothing about ranking quality for Japanese Tokuly feeds.

## Run locally

Clone the public dataset repository, then run the experiment from the project root:

    git clone --depth 1 https://github.com/Informfully/Datasets.git /tmp/Informfully-Datasets
    uv run --project tools/news-recommender --python 3.14 python tools/news-recommender/train.py \
      /tmp/Informfully-Datasets/IDEA/dataset --output tools/news-recommender/artifacts

The script uses Hugging Face Trainer, which selects Apple's MPS device when available, CUDA on supported Linux machines, or CPU otherwise. Pass --cpu to force CPU. The default model is google-bert/bert-base-multilingual-cased.

The default run samples up to 3,000 positive training examples, uses four articles published by each event time and not yet seen in that prefix as training negatives, and holds out one final interaction per user. It ranks each held-out positive against 49 sampled articles that were published by that interaction time and had not been read by that user. The validation users are sampled deterministically with the configured seed. Recall@10, MRR, and NDCG@10 come from TorchMetrics retrieval metrics. These sampled-candidate results are an offline experiment, not a production quality claim.

## Data and model licenses

The Informfully repository licenses its contents under MIT; the IDEA paper is CC BY 4.0. Give credit to Informfully and cite the paper when reusing the data. The model uses only outlet/category metadata from articles, not scraped article text, surveys, or user-profile fields. Released interaction IDs are used only to group events in memory and are not written to the model or metrics. The base model is Apache-2.0.

- Dataset: [Informfully/Datasets](https://github.com/Informfully/Datasets)
- Dataset paper: [IDEA – Informfully Dataset with Enhanced Attributes](https://ceur-ws.org/Vol-3898/paper1.pdf)
- Base model: [google-bert/bert-base-multilingual-cased](https://huggingface.co/google-bert/bert-base-multilingual-cased)

Model weights and metrics stay under the local artifacts/ directory and are excluded from Docker build contexts. This experiment does not change the Rust feed ranking; a production model and its non-ML fallback need separate work.
