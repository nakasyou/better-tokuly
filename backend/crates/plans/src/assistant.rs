//! What a person's own assistant may be told about their plans: Tokuly Bot
//! answering 「明日の集合どこだっけ？」 in their direct conversation with it,
//! once they let it (chat's `BotTool.BOT_TOOL_PLANS`). The chat domain reaches
//! this through a bridge (`crates/server/src/bridges.rs`); it never reads
//! these tables itself.
//!
//! Only what the person sees of their own plans, and of that only what
//! answers "what, when, where": the title, the time, the place, their own
//! answer and whether they organize it, and, per field, everyone who ever
//! wrote the title or the place (`title_authors`, `place_authors`; former
//! organizers too), for the caller to apply their consent. Not the other
//! people in a plan (their names are theirs), nor descriptions, comments or
//! checklists. Never a plan with an organizer or an author in a block with
//! the person, either way, even one they said "going" to.
use chrono::{DateTime, NaiveDate, Utc};
use tokuly_core::prelude::*;

use crate::Plans;

/// The most plans [`Plans::plans_for_assistant`] gives.
pub const ASSISTANT_PLANS: i64 = 20;

/// When a plan happens, as the assistant is told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanWhen {
    /// Not decided yet (未定).
    Undecided,
    /// A time; `time_zone` is the plan's (IANA name).
    At { start: DateTime<Utc>, end: Option<DateTime<Utc>>, time_zone: String },
    /// A whole day, or several.
    Day { start: NaiveDate, end: Option<NaiveDate> },
}

impl PlanWhen {
    /// The time for reading, in the plan's own zone:
    /// `2026-12-01 10:00–12:00 (Asia/Tokyo)`, `2026-12-01`,
    /// `2026-12-01–2026-12-03`, or `undecided`.
    pub fn describe(&self) -> String {
        match self {
            Self::Undecided => "undecided".to_owned(),
            Self::Day { start, end } => match end {
                Some(end) if end != start => format!("{start}–{end}"),
                _ => start.to_string(),
            },
            Self::At { start, end, time_zone } => {
                let zone: chrono_tz::Tz = time_zone.parse().unwrap_or(chrono_tz::UTC);
                let start = start.with_timezone(&zone);
                let end = end.map(|end| end.with_timezone(&zone));
                let until = match end {
                    Some(end) if end.date_naive() == start.date_naive() => format!("–{}", end.format("%H:%M")),
                    Some(end) => format!("–{}", end.format("%Y-%m-%d %H:%M")),
                    None => String::new(),
                };
                format!("{}{until} ({zone})", start.format("%Y-%m-%d %H:%M"))
            }
        }
    }
}

/// The person's own answer to a plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanAnswer {
    Invited,
    Going,
    Maybe,
    Waitlisted,
}

/// One of the person's plans, as their assistant may be told about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssistantPlan {
    pub title: String,
    pub emoji: String,
    pub when: PlanWhen,
    pub place_name: String,
    pub place_address: String,
    pub answer: PlanAnswer,
    /// The person is its host or a co-host.
    pub hosting: bool,
    /// Its host and co-hosts (the person among them, when they are).
    pub organizer_ids: Vec<Uuid>,
    /// Everyone who ever wrote the title or the emoji.
    pub title_authors: Vec<Uuid>,
    /// Everyone who ever wrote the place's name or address.
    pub place_authors: Vec<Uuid>,
}

#[derive(sqlx::FromRow)]
struct Row {
    title: String,
    emoji: String,
    start_kind: i16,
    start_at: Option<DateTime<Utc>>,
    end_at: Option<DateTime<Utc>>,
    start_date: Option<NaiveDate>,
    end_date: Option<NaiveDate>,
    time_zone: String,
    place_name: String,
    place_address: String,
    rsvp: i16,
    organizer_ids: Vec<Uuid>,
    title_authors: Vec<Uuid>,
    place_authors: Vec<Uuid>,
}

impl Plans {
    /// `user_id`'s plans that are not over (and those that ended since
    /// yesterday), soonest first, the undecided ones last: the ones they are
    /// in and did not decline, not cancelled or removed, not organized or
    /// written by anyone in a block with them. At most [`ASSISTANT_PLANS`].
    pub async fn plans_for_assistant(&self, user_id: Uuid) -> AppResult<Vec<AssistantPlan>> {
        let blocked = tokuly_social::graph::blocked_ids_either(&self.core, user_id).await?;
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT p.title, p.emoji, p.start_kind, p.start_at, p.end_at, p.start_date, p.end_date, p.time_zone,
                    p.place_name, p.place_address, me.rsvp, o.organizer_ids, p.title_authors, p.place_authors
             FROM plans p JOIN plan_participants me ON me.plan_id = p.id AND me.user_id = $1
             CROSS JOIN LATERAL (
                 SELECT array_agg(DISTINCT id) AS organizer_ids FROM (
                     SELECT p.host_id AS id
                     UNION ALL
                     SELECT c.user_id FROM plan_participants c WHERE c.plan_id = p.id AND c.role IN (1, 2)
                 ) organizers
             ) o
             WHERE p.removed_at IS NULL AND p.status = 1 AND me.rsvp <> 4
               AND (p.over_at IS NULL OR p.over_at > now() - interval '1 day')
               AND NOT (o.organizer_ids && $3::uuid[] OR p.title_authors && $3::uuid[] OR p.place_authors && $3::uuid[])
             ORDER BY p.sort_at NULLS LAST, p.id
             LIMIT $2",
        )
        .bind(user_id)
        .bind(ASSISTANT_PLANS)
        .bind(&blocked)
        .fetch_all(&self.core.db)
        .await?;
        Ok(rows.into_iter().map(|row| row.into_plan(user_id)).collect())
    }
}

impl Row {
    fn into_plan(self, user_id: Uuid) -> AssistantPlan {
        let when = match (self.start_kind, self.start_at, self.start_date) {
            (1, Some(start), _) => PlanWhen::At { start, end: self.end_at, time_zone: self.time_zone },
            (2, _, Some(start)) => PlanWhen::Day { start, end: self.end_date },
            _ => PlanWhen::Undecided,
        };
        let answer = match self.rsvp {
            2 => PlanAnswer::Going,
            3 => PlanAnswer::Maybe,
            5 => PlanAnswer::Waitlisted,
            _ => PlanAnswer::Invited,
        };
        AssistantPlan {
            title: self.title,
            emoji: self.emoji,
            when,
            place_name: self.place_name,
            place_address: self.place_address,
            answer,
            hosting: self.organizer_ids.contains(&user_id),
            organizer_ids: self.organizer_ids,
            title_authors: self.title_authors,
            place_authors: self.place_authors,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_read_in_the_plans_own_zone() {
        let at = |s: &str| s.parse::<DateTime<Utc>>().unwrap();
        let day = |s: &str| s.parse::<NaiveDate>().unwrap();
        let tokyo = |start, end| PlanWhen::At { start: at(start), end, time_zone: "Asia/Tokyo".into() };
        assert_eq!(tokyo("2026-12-01T01:00:00Z", None).describe(), "2026-12-01 10:00 (Asia/Tokyo)");
        assert_eq!(
            tokyo("2026-12-01T01:00:00Z", Some(at("2026-12-01T03:30:00Z"))).describe(),
            "2026-12-01 10:00–12:30 (Asia/Tokyo)"
        );
        assert_eq!(PlanWhen::Day { start: day("2026-12-24"), end: None }.describe(), "2026-12-24");
        assert_eq!(
            PlanWhen::Day { start: day("2026-12-24"), end: Some(day("2026-12-26")) }.describe(),
            "2026-12-24–2026-12-26"
        );
        assert_eq!(PlanWhen::Undecided.describe(), "undecided");
    }
}
