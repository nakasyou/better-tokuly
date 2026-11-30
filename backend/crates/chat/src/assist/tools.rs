//! What Tokuly Bot may look at for the person it answers (`BotTool`), with
//! their leave: a row per tool in `chat_bot_tool_consents`, none until they
//! turn one on. A tool runs only in the asker's own direct conversation with
//! the bot ([`super::bot`]): in a group its answer would show everyone there
//! what the asker holds.
//!
//! The things themselves live in other domains, which this one does not
//! depend on: each is a small trait here (`PersonalPlans`) that
//! `crates/server/src/bridges.rs` implements over the owner's documented
//! read API (`tokuly_plans::Plans::plans_for_assistant`).
use std::sync::Arc;

use async_trait::async_trait;
use buffa::Enumeration as _;
use rig_agent::tool::{Tool, ToolContext};
use serde::Serialize;
use tokuly_core::prelude::*;
use tokuly_proto::chat::BotTool;

use crate::Chat;

/// One of the person's plans, as the plans domain lets their assistant be
/// told: what, when, where, and their own part in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BotPlan {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub emoji: String,
    /// In the plan's own zone (`2026-12-01 10:00–12:00 (Asia/Tokyo)`), a day
    /// (`2026-12-01`) or `undecided`.
    pub when: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub place: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub address: String,
    /// `invited` (no answer yet), `going`, `maybe` or `waitlisted`.
    pub my_answer: &'static str,
    /// The asker is its host or a co-host.
    pub hosting: bool,
    /// Everyone who ever wrote the title or the emoji: never sent, for their
    /// consent.
    #[serde(skip)]
    pub title_authors: Vec<Uuid>,
    /// Everyone who ever wrote the place's name or address: never sent, for
    /// their consent.
    #[serde(skip)]
    pub place_authors: Vec<Uuid>,
    /// The title and the emoji left out: someone who wrote them does not let
    /// AI services read their words.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub title_withheld: bool,
    /// The place left out, for the same reason.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub place_withheld: bool,
}

/// The person's plans, from the plans domain.
#[async_trait]
pub trait PersonalPlans: Send + Sync + 'static {
    /// `user_id`'s plans that are not over (or ended since yesterday),
    /// soonest first.
    async fn plans_for_assistant(&self, user_id: Uuid) -> AppResult<Vec<BotPlan>>;
}

/// The bot's look at the asker's plans (`BOT_TOOL_PLANS`). A plan's title
/// and its place are the words of whoever wrote them (the plans domain keeps
/// each field's authors, former organizers too): each goes to the AI service
/// only when everyone who wrote it, the asker aside, allows AI use of their
/// words, the same consent as for their messages
/// (`Chat::ai_message_use_allowed`); otherwise it is left out.
#[derive(Clone)]
pub(crate) struct PlansTool {
    plans: Arc<dyn PersonalPlans>,
    chat: Chat,
    asker: Uuid,
}

/// Why a tool gave nothing: what the model is told, without details.
#[derive(Debug)]
pub(crate) struct ToolUnavailable;

impl std::fmt::Display for ToolUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("this could not be looked up right now")
    }
}

impl std::error::Error for ToolUnavailable {}

impl Tool for PlansTool {
    const NAME: &'static str = "my_plans";
    type Args = serde_json::Value;
    type Output = String;
    type Error = ToolUnavailable;

    fn description(&self) -> String {
        "The asker's own plans (予定) that are not over yet, and those that ended since yesterday, soonest first: \
         what, when (in the plan's time zone), where, the asker's answer and whether they host it. \
         A plan marked title_withheld or place_withheld lacks that field: someone who wrote it keeps their words from AI services. Use it when the \
         asker asks about their plans: when or where to meet, what is coming up. `now` is the current time in UTC."
            .to_owned()
    }

    fn parameters(&self) -> serde_json::Value {
        serde_json::json!({ "type": "object", "properties": {} })
    }

    async fn call(&self, _: &mut ToolContext, _: Self::Args) -> Result<String, ToolUnavailable> {
        let unavailable = |e: AppError| {
            tracing::warn!(error = %e, "the bot could not read the asker's plans");
            ToolUnavailable
        };
        let mut plans = self.plans.plans_for_assistant(self.asker).await.map_err(unavailable)?;
        let mut others: Vec<Uuid> = plans
            .iter()
            .flat_map(|plan| plan.title_authors.iter().chain(&plan.place_authors).copied())
            .filter(|id| *id != self.asker)
            .collect();
        others.sort_unstable();
        others.dedup();
        let allowed = self.chat.ai_message_use_allowed(&others).await.map_err(unavailable)?;
        // Words go only with the consent of everyone who wrote them, the asker aside.
        let consented = |authors: &[Uuid]| {
            authors.iter().filter(|id| **id != self.asker).all(|id| allowed.get(id).copied().unwrap_or(false))
        };
        for plan in &mut plans {
            if !consented(&plan.title_authors) {
                plan.title.clear();
                plan.emoji.clear();
                plan.title_withheld = true;
            }
            if !consented(&plan.place_authors) {
                plan.place.clear();
                plan.address.clear();
                plan.place_withheld = true;
            }
        }
        let answer = serde_json::json!({
            "now": chrono::Utc::now().format("%Y-%m-%d %H:%M UTC").to_string(),
            "plans": plans,
        });
        Ok(answer.to_string())
    }
}

/// A `BotTool` the server knows, or BOT_TOOL_INVALID.
pub(crate) fn known_tool(tool: &buffa::EnumValue<BotTool>) -> AppResult<BotTool> {
    tool.as_known()
        .filter(|tool| *tool != BotTool::BOT_TOOL_UNSPECIFIED)
        .ok_or_else(|| AppError::invalid("BOT_TOOL_INVALID", "unknown tool"))
}

impl Chat {
    /// Connects the plans domain (see the module).
    pub fn set_personal_plans(&self, plans: Arc<dyn PersonalPlans>) {
        *self.personal_plans.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(plans);
    }

    fn personal_plans(&self) -> Option<Arc<dyn PersonalPlans>> {
        self.personal_plans.read().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
    }

    /// What `user_id` lets the bot use, in the order of `BotTool`.
    pub(crate) async fn bot_tools_allowed(&self, user_id: Uuid) -> AppResult<Vec<BotTool>> {
        let tools: Vec<i16> =
            sqlx::query_scalar("SELECT tool FROM chat_bot_tool_consents WHERE user_id = $1 ORDER BY tool")
                .bind(user_id)
                .fetch_all(&self.core.db)
                .await?;
        Ok(tools.into_iter().filter_map(|tool| BotTool::from_i32(i32::from(tool))).collect())
    }

    /// Turns one of `user_id`'s tools on or off.
    pub(crate) async fn save_bot_tool_allowed(&self, user_id: Uuid, tool: BotTool, allowed: bool) -> AppResult<()> {
        let tool =
            i16::try_from(tool.to_i32()).map_err(|_| AppError::internal(anyhow::anyhow!("a BotTool past i16")))?;
        let query = if allowed {
            "INSERT INTO chat_bot_tool_consents (user_id, tool) VALUES ($1, $2) ON CONFLICT DO NOTHING"
        } else {
            "DELETE FROM chat_bot_tool_consents WHERE user_id = $1 AND tool = $2"
        };
        sqlx::query(query).bind(user_id).bind(tool).execute(&self.core.db).await?;
        Ok(())
    }

    /// The tools of a run answering `asker`: those they allowed that this
    /// server can serve.
    pub(crate) async fn bot_tools_for(&self, asker: Uuid) -> AppResult<super::agent::BotTools> {
        let allowed = self.bot_tools_allowed(asker).await?;
        let mut tools = super::agent::BotTools::default();
        if allowed.contains(&BotTool::BOT_TOOL_PLANS)
            && let Some(plans) = self.personal_plans()
        {
            tools.plans = Some(PlansTool { plans, chat: self.clone(), asker });
        }
        Ok(tools)
    }
}
