//! Optional CPU inference for the offline-trained news ranker.
//!
//! The model and tokenizer are supplied from a mounted, externally published
//! artifact directory. They are never part of the backend image. Missing or
//! invalid artifacts leave the existing deterministic ranking available.
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::Read,
    path::Path,
    sync::Mutex,
};

use anyhow::{Context as _, ensure};
use ort::{
    session::Session,
    value::{DynTensor, Tensor},
};
use serde::Deserialize;
use sha2::{Digest as _, Sha256};
use tokenizers::{Tokenizer, utils::truncation::TruncationParams};
use tokuly_core::time::Time;

const FORMAT: &str = "tokuly-news-ranker";
const FORMAT_VERSION: u32 = 1;
const FEATURE_SCHEMA: &str = "outlet-categories-and-age-v1";
const MAX_HISTORY: usize = 50;
const MAX_SEQUENCE_LENGTH: usize = 512;

/// Serving-time metadata in the same order and shape used by the trainer:
/// outlet, then article categories/tags.
#[derive(Debug, Clone, sqlx::FromRow)]
pub(crate) struct ArticleFeatures {
    pub outlet: String,
    pub categories: Vec<String>,
    pub published_at: Time,
}

impl ArticleFeatures {
    fn text(&self, now: Time) -> String {
        let age_hours = (now - self.published_at).num_seconds().max(0) as f64 / 3600.0;
        let age = if age_hours < 6.0 {
            "under 6 hours"
        } else if age_hours < 24.0 {
            "6 to 24 hours"
        } else if age_hours < 72.0 {
            "1 to 3 days"
        } else if age_hours < 168.0 {
            "3 to 7 days"
        } else {
            "7 or more days"
        };
        let age = format!("Age: {age}");
        std::iter::once(self.outlet.as_str())
            .chain(self.categories.iter().map(String::as_str))
            .chain(std::iter::once(age.as_str()))
            .filter(|part| !part.trim().is_empty())
            .collect::<Vec<_>>()
            .join(" [SEP] ")
    }
}

#[derive(Deserialize)]
struct Manifest {
    format: String,
    format_version: u32,
    feature_schema: String,
    max_history: usize,
    max_length: usize,
    model_sha256: String,
    tokenizer_sha256: String,
}

/// An ONNX text classifier trained by `tools/news-recommender`.
pub(crate) struct NewsRanker {
    session: Mutex<Session>,
    tokenizer: Tokenizer,
    pad_id: i64,
    max_history: usize,
}

impl NewsRanker {
    /// Loads a versioned artifact, rejecting incomplete or mismatched files.
    pub(crate) fn load(directory: &Path) -> anyhow::Result<Self> {
        let manifest_path = directory.join("manifest.json");
        let manifest: Manifest = serde_json::from_reader(
            File::open(&manifest_path).with_context(|| format!("open {}", manifest_path.display()))?,
        )
        .with_context(|| format!("read {}", manifest_path.display()))?;
        ensure!(manifest.format == FORMAT, "unsupported news model format");
        ensure!(manifest.format_version == FORMAT_VERSION, "unsupported news model version");
        ensure!(manifest.feature_schema == FEATURE_SCHEMA, "unsupported news model feature schema");
        ensure!((1..=MAX_HISTORY).contains(&manifest.max_history), "news model history length is out of range");
        ensure!((3..=MAX_SEQUENCE_LENGTH).contains(&manifest.max_length), "news model sequence length is out of range");

        let model_path = directory.join("model.onnx");
        let tokenizer_path = directory.join("tokenizer.json");
        ensure!(sha256_file(&model_path)? == manifest.model_sha256, "news model checksum does not match its manifest");
        ensure!(
            sha256_file(&tokenizer_path)? == manifest.tokenizer_sha256,
            "news tokenizer checksum does not match its manifest"
        );

        let mut tokenizer =
            Tokenizer::from_file(&tokenizer_path).map_err(|error| anyhow::anyhow!("load news tokenizer: {error}"))?;
        tokenizer
            .with_truncation(Some(TruncationParams { max_length: manifest.max_length, ..Default::default() }))
            .map_err(|error| anyhow::anyhow!("configure news tokenizer: {error}"))?;
        let pad_id = tokenizer.token_to_id("[PAD]").context("news tokenizer has no [PAD] token")? as i64;

        let environment = ort::init().with_telemetry(false).build().context("initialize ONNX Runtime")?;
        let mut session_builder = Session::builder(&environment)?
            .with_intra_threads(2)
            .map_err(|error| anyhow::anyhow!("configure ONNX Runtime threads: {error}"))?;
        let session =
            session_builder.commit_from_file(&model_path).with_context(|| format!("load {}", model_path.display()))?;
        let input_names: HashSet<&str> = session.inputs().iter().map(|input| input.name()).collect();
        ensure!(input_names.contains("input_ids"), "news model has no input_ids input");
        ensure!(input_names.contains("attention_mask"), "news model has no attention_mask input");
        ensure!(input_names.contains("token_type_ids"), "news model has no token_type_ids input");
        ensure!(input_names.len() == 3, "news model has unsupported inputs: {input_names:?}");
        ensure!(session.outputs().iter().any(|output| output.name() == "logits"), "news model has no logits output");

        Ok(Self { session: Mutex::new(session), tokenizer, pad_id, max_history: manifest.max_history })
    }

    pub(crate) fn max_history(&self) -> usize {
        self.max_history
    }

    /// Scores a bounded set of candidates against the reader's recent history.
    /// The caller runs this on a blocking thread because ONNX inference is CPU work.
    pub(crate) fn score(
        &self,
        history: &[ArticleFeatures],
        candidates: &[ArticleFeatures],
        now: Time,
    ) -> anyhow::Result<Vec<f32>> {
        ensure!(!history.is_empty(), "news model needs at least one history item");
        ensure!(!candidates.is_empty(), "news model needs at least one candidate");

        // Do not spend CPU tokenizing requests that cannot run inference now.
        let mut session = self.session.try_lock().map_err(|_| anyhow::anyhow!("news model is busy"))?;
        let history_start = history.len().saturating_sub(self.max_history);
        let history_text =
            history[history_start..].iter().map(|article| article.text(now)).collect::<Vec<_>>().join(" [SEP] ");
        let encodings = candidates
            .iter()
            .map(|candidate| self.tokenizer.encode((history_text.as_str(), candidate.text(now)), true))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| anyhow::anyhow!("encode news model inputs: {error}"))?;
        let batch_size = encodings.len();
        let sequence_length = encodings.iter().map(|encoding| encoding.get_ids().len()).max().unwrap_or_default();
        ensure!(sequence_length > 0, "news model produced an empty token sequence");

        let mut input_ids = Vec::with_capacity(batch_size * sequence_length);
        let mut attention_mask = Vec::with_capacity(batch_size * sequence_length);
        let mut token_type_ids = Vec::with_capacity(batch_size * sequence_length);
        for encoding in &encodings {
            input_ids.extend(encoding.get_ids().iter().map(|id| i64::from(*id)));
            attention_mask.extend(encoding.get_attention_mask().iter().map(|mask| i64::from(*mask)));
            token_type_ids.extend(encoding.get_type_ids().iter().map(|id| i64::from(*id)));
            let padding = sequence_length - encoding.get_ids().len();
            input_ids.extend(std::iter::repeat_n(self.pad_id, padding));
            attention_mask.extend(std::iter::repeat_n(0, padding));
            token_type_ids.extend(std::iter::repeat_n(0, padding));
        }

        let mut inputs: HashMap<String, DynTensor> = HashMap::with_capacity(3);
        inputs.insert(
            "input_ids".into(),
            Tensor::<i64>::from_array(([batch_size, sequence_length], input_ids))?.upcast(),
        );
        inputs.insert(
            "attention_mask".into(),
            Tensor::<i64>::from_array(([batch_size, sequence_length], attention_mask))?.upcast(),
        );
        inputs.insert(
            "token_type_ids".into(),
            Tensor::<i64>::from_array(([batch_size, sequence_length], token_type_ids))?.upcast(),
        );
        let outputs = session.run(inputs)?;
        let logits = outputs.get("logits").context("news model returned no logits")?;
        let (shape, values) = logits.try_extract_tensor::<f32>()?;
        ensure!(shape.len() == 2, "news model returned logits with an unexpected rank");
        ensure!(shape[0] == batch_size as i64, "news model returned a different batch size");
        ensure!(shape[1] == 2, "news model must return negative and positive logits");
        // Training validation ranks by the positive-class probability, whose
        // binary-logit ordering is equivalent to positive minus negative.
        let scores: Vec<f32> = values.as_chunks::<2>().0.iter().map(|pair| pair[1] - pair[0]).collect();
        ensure!(
            scores.len() == batch_size && scores.iter().all(|score| score.is_finite()),
            "news model returned invalid logits"
        );
        Ok(scores)
    }
}

fn sha256_file(path: &Path) -> anyhow::Result<String> {
    let mut file = File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).with_context(|| format!("read {}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex::encode(hasher.finalize()))
}
