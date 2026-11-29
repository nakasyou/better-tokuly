//! Tokuly Bot's runs: the model of the asker's route, the tools they allowed,
//! and a loop that calls the tools the model asks for until it answers
//! ([`rig_agent`], over the provider wires of [`rig_core`]).
//!
//! The runtime has no HTTP engine of its own here: every request goes
//! through [`GuardedHttp`], the same outbound guard as the other AI requests
//! ([`super::providers`]): the URL, what its name resolves to, the peer, and
//! a capped answer. It also notes when the model declined, since a run that
//! ends that way reports only a failed completion.
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use bytes::Bytes;
use rig_agent::{AgentBuilder, completion::PromptError};
use rig_core::{
    DynModel,
    http_client::{self, HttpClientExt, LazyBody, MultipartForm, StreamingResponse},
    message::AssistantContent,
    operation::Completion,
    providers::{anthropic::AnthropicConfig, openai::OpenAIConfig},
};
use tokuly_core::{
    egress::{self, HostAllowance, Policy},
    prelude::*,
};
use tokuly_proto::chat::AiProvider;
use url::Url;

use super::{
    MAX_ATTEMPTS, ai_refused, ai_unavailable,
    providers::{FALLBACK_BETA, MAX_ANSWER_BYTES, MAX_TOKENS},
    settings::Route,
    tools::PlansTool,
};
use crate::Chat;

/// Model calls in one run: the question, a tool or two, the answer.
const MAX_TURNS: usize = 4;

/// The bot's transport (see the module).
#[derive(Clone)]
pub(crate) struct GuardedHttp {
    policy: Policy,
    allowance: Option<HostAllowance>,
    timeout: Duration,
    /// Set once an answer said the model declined.
    refused: Arc<AtomicBool>,
}

fn guard_refused(what: &str, reason: impl std::fmt::Display) -> http_client::Error {
    http_client::Error::permanent(format!("the outbound guard refused the {what}: {reason}"))
}

impl GuardedHttp {
    async fn exchange(&self, request: http::Request<Bytes>) -> http_client::Result<http::Response<LazyBody>> {
        let (parts, body) = request.into_parts();
        let url = Url::parse(&parts.uri.to_string()).map_err(http_client::Error::permanent)?;
        egress::check_url_allowing(&url, self.policy, self.allowance.as_ref())
            .map_err(|refused| guard_refused("address", refused))?;
        let builder = match &self.allowance {
            Some(allowance) => egress::client_builder_allowing(self.policy, allowance.clone(), self.timeout),
            None => egress::client_builder(Some(self.policy), self.timeout),
        };
        let client = builder.user_agent("Tokuly/1.0").build().map_err(http_client::Error::permanent)?;
        let mut outgoing = client.request(parts.method, url);
        for (name, value) in &parts.headers {
            outgoing = outgoing.header(name, value);
        }
        let mut response = outgoing.body(body).send().await.map_err(|e| match egress::refusal_of(&e) {
            Some(refused) => guard_refused("address", refused),
            None => http_client::Error::transient(e.without_url()),
        })?;
        egress::check_peer_allowing(&response, self.policy, self.allowance.as_ref())
            .map_err(|refused| guard_refused("peer", refused))?;
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = egress::read_capped(&mut response, MAX_ANSWER_BYTES)
            .await
            .map_err(|e| http_client::Error::transient(e.without_url()))?;
        if status.is_success() && declined(&bytes) {
            self.refused.store(true, Ordering::Relaxed);
        }
        let mut answer = http::Response::builder().status(status);
        for (name, value) in &headers {
            answer = answer.header(name, value);
        }
        let body: LazyBody = Box::pin(async move { Ok(bytes) });
        answer.body(body).map_err(http_client::Error::permanent)
    }
}

/// Whether an answer of the Messages or Chat Completions API says the model
/// declined: `stop_reason: "refusal"`, `finish_reason: "content_filter"` or
/// a `refusal` text.
fn declined(bytes: &[u8]) -> bool {
    let Ok(answer) = serde_json::from_slice::<serde_json::Value>(bytes) else { return false };
    let choice = &answer["choices"][0];
    answer["stop_reason"] == "refusal"
        || choice["finish_reason"] == "content_filter"
        || choice["message"]["refusal"].as_str().is_some_and(|text| !text.is_empty())
}

impl HttpClientExt for GuardedHttp {
    fn send(
        &self,
        request: http::Request<Bytes>,
    ) -> impl Future<Output = http_client::Result<http::Response<LazyBody>>> + Send + 'static {
        let this = self.clone();
        async move { this.exchange(request).await }
    }

    // The trait asks for a `'static` future, which an `async fn` borrowing `&self` is not.
    #[allow(clippy::manual_async_fn)]
    fn send_multipart(
        &self,
        _: http::Request<MultipartForm>,
    ) -> impl Future<Output = http_client::Result<http::Response<LazyBody>>> + Send + 'static {
        async { Err(http_client::Error::permanent("the bot sends no forms")) }
    }

    async fn send_streaming(&self, _: http::Request<Bytes>) -> http_client::Result<StreamingResponse> {
        Err(http_client::Error::permanent("the bot does not stream"))
    }
}

/// The tools a run may use: none unless the asker allowed them
/// (`BotTool`, see [`super::tools`]).
#[derive(Default)]
pub(crate) struct BotTools {
    pub plans: Option<PlansTool>,
}

impl BotTools {
    pub(crate) fn is_empty(&self) -> bool {
        self.plans.is_none()
    }
}

/// One answer of the bot, ready to run.
pub(crate) struct BotRun {
    model: DynModel<Completion>,
    /// Body fields the wires have no option for (effort, fallbacks).
    extra: serde_json::Value,
    refused: Arc<AtomicBool>,
    kind: AiProvider,
    model_name: String,
    timeout: Duration,
}

impl BotRun {
    /// Connects the asker's route to its service, with the settings the
    /// assistant's other requests use (`Assistant::new`).
    pub(crate) fn new(chat: &Chat, route: Route) -> Self {
        let Route { settings, api_key } = route;
        let timeout = Duration::from_secs(chat.cfg.ai_timeout_seconds);
        let refused = Arc::new(AtomicBool::new(false));
        let http = GuardedHttp {
            policy: chat.ai_policy(),
            allowance: settings.allowance(),
            timeout,
            refused: refused.clone(),
        };
        let mut extra = serde_json::Map::new();
        let model: DynModel<Completion> = match settings.provider {
            AiProvider::AI_PROVIDER_ANTHROPIC => {
                let mut config = AnthropicConfig::new(api_key.unwrap_or_default())
                    .with_base_url(&settings.base_url)
                    .with_version(chat.cfg.anthropic_version.clone());
                if !chat.cfg.ai_effort.is_empty() {
                    extra.insert("output_config".into(), serde_json::json!({ "effort": chat.cfg.ai_effort }));
                }
                if chat.cfg.ai_refusal_fallback {
                    config = config.with_beta(FALLBACK_BETA);
                    extra.insert("fallbacks".into(), "default".into());
                }
                config.connect(http).completion(settings.model.clone()).into()
            }
            kind => {
                if kind == AiProvider::AI_PROVIDER_OPENAI && !chat.cfg.openai_reasoning_effort.is_empty() {
                    extra.insert("reasoning_effort".into(), chat.cfg.openai_reasoning_effort.clone().into());
                }
                OpenAIConfig::new(api_key.unwrap_or_default())
                    .with_base_url(settings.base_url.trim_end_matches('/'))
                    .connect(http)
                    .chat(settings.model.clone())
                    .into()
            }
        };
        Self {
            model,
            extra: serde_json::Value::Object(extra),
            refused,
            kind: settings.provider,
            model_name: settings.model,
            timeout,
        }
    }

    /// Runs the model on `prompt` with `tools` (and nothing else) at hand,
    /// and returns its answer. Transient failures are tried again; retries
    /// included, a run never takes longer than the AI timeout.
    pub(crate) async fn answer(&self, system: &str, prompt: &str, tools: &BotTools) -> AppResult<String> {
        let exchange = async {
            let mut attempt = 1;
            loop {
                let mut builder = AgentBuilder::new(self.model.clone())
                    .preamble(system)
                    .max_tokens(u64::from(MAX_TOKENS))
                    .additional_params(self.extra.clone());
                if let Some(plans) = &tools.plans {
                    builder = builder.tool(plans.clone());
                }
                self.refused.store(false, Ordering::Relaxed);
                let answered = builder.build().prompt(prompt).max_turns(MAX_TURNS).await;
                // A declined answer must never be posted as the bot's: rig reads a Chat Completions
                // `refusal` as text, so the transport's note decides, whatever the run returned.
                if self.refused.load(Ordering::Relaxed) {
                    break Err(ai_refused());
                }
                match answered {
                    Ok(response) => {
                        break Ok(response
                            .content
                            .iter()
                            .filter_map(|content| match content {
                                AssistantContent::Text(text) => Some(text.text.as_str()),
                                _ => None,
                            })
                            .collect::<String>());
                    }
                    Err(e) if attempt < MAX_ATTEMPTS && retryable(&e) => {
                        tracing::warn!(attempt, failure = %failure_of(&e), provider = ?self.kind, "bot run failed; retrying");
                        tokio::time::sleep(Duration::from_millis(400 * u64::from(attempt) * u64::from(attempt))).await;
                        attempt += 1;
                    }
                    Err(e) => {
                        tracing::error!(failure = %failure_of(&e), provider = ?self.kind, model = %self.model_name, "bot run failed");
                        break Err(ai_unavailable());
                    }
                }
            }
        };
        match tokio::time::timeout(self.timeout, exchange).await {
            Ok(answer) => answer,
            Err(_) => {
                tracing::warn!(provider = ?self.kind, "bot run timed out");
                Err(ai_unavailable())
            }
        }
    }
}

/// Worth another attempt: the service did not answer, or answered "busy".
fn retryable(error: &PromptError) -> bool {
    matches!(error, PromptError::Provider(e) if e.is_retryable())
}

/// What failed, for a log line: the kind of failure and the status only.
/// The error's message may quote the service's answer, which quotes user
/// text.
fn failure_of(error: &PromptError) -> String {
    match error {
        PromptError::Provider(e) => match e.provider_response_status() {
            Some(status) => format!("{:?} HTTP {status}", e.kind()),
            None => format!("{:?}", e.kind()),
        },
        _ => "agent run".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::declined;

    #[test]
    fn a_declined_answer_is_noticed_in_either_api() {
        assert!(declined(br#"{"type":"message","content":[],"stop_reason":"refusal"}"#));
        assert!(declined(br#"{"choices":[{"finish_reason":"content_filter","message":{}}]}"#));
        assert!(declined(br#"{"choices":[{"finish_reason":"stop","message":{"refusal":"I can't"}}]}"#));
        assert!(!declined(br#"{"type":"message","content":[{"type":"text","text":"hi"}],"stop_reason":"end_turn"}"#));
        assert!(!declined(br#"{"choices":[{"finish_reason":"stop","message":{"content":"hi","refusal":null}}]}"#));
        assert!(!declined(b"not json"));
    }
}
