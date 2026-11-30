//! Comments and posts edited after they were announced.
//!
//! A notification about a comment quotes it ("Bob commented: …"). When the
//! author edits it, engagement says so (`engagement.comment.edited`, with
//! the body notifications show for the new text and whom it mentions), and
//! every copy of the old text follows:
//!
//! - inbox entries quoting the comment show the new body;
//! - a mention the new text no longer contains is withdrawn from the inbox
//!   of the person it named — except the subject owner's of a top-level
//!   comment, which becomes their ordinary "new comment" entry (engagement
//!   told them once, with the mention, and would otherwise have told them
//!   about the comment);
//! - nobody the comment was hidden from (`notify_audiences`) is shown the
//!   new text;
//! - a request emitted before the edit but handled after it, and a push
//!   still queued from before it, carry the new body, or are dropped when
//!   they announce a mention that is gone.
//!
//! A reply or mention from another server is quoted the same way: the
//! federation domain names the interaction (`data.interaction_id`) and, when
//! the post is edited there (a content warning added, say), says what its
//! notifications show now (`federation.interaction.edited`).
//!
//! Every notification about a comment or interaction names the version it
//! quotes (`data.edited_at`, `null` before the first edit), and the latest
//! edit of each is remembered (`notify_edits`) for as long as events can
//! arrive late. So the order in which edits and requests are handled does
//! not matter: an older edit handled after a newer one changes nothing, and
//! nothing is updated to a version older than the one it shows.
use serde::Deserialize;
use sqlx::PgExecutor;
use tokuly_core::{events::Event, outbound::Localized, prelude::*};

use crate::{Notify, locks, sanitize::clean_body, withdraw::UNWITHDRAWABLE_CATEGORY};

pub const COMMENT_EDITED_TOPIC: &str = "engagement.comment.edited";
pub const INTERACTION_EDITED_TOPIC: &str = "federation.interaction.edited";
const MENTION_KIND: &str = "engagement.mention";

/// Notifications that quote something: those whose kind starts with
/// `kind_prefix`, quoting what `data.<id_field>` names.
#[derive(Debug, PartialEq, Eq)]
struct Quoting {
    kind_prefix: &'static str,
    id_field: &'static str,
}

/// The engagement domain's notifications quote a comment.
const COMMENTS: Quoting = Quoting { kind_prefix: "engagement.", id_field: "comment_id" };
/// The federation domain's quote a reply or mention from another server
/// (its likes and boosts name no interaction: they quote nothing).
const INTERACTIONS: Quoting = Quoting { kind_prefix: "note.remote_", id_field: "interaction_id" };

/// Our view of `engagement.comment.edited`.
#[derive(Debug, Clone, Deserialize)]
struct CommentEdited {
    comment_id: Uuid,
    author_id: Uuid,
    body: Localized,
    #[serde(default)]
    mentioned: Vec<Uuid>,
    #[serde(default)]
    owner_notice: Option<OwnerNotice>,
    /// The version the edit made; the event's time for producers that do not
    /// give one.
    #[serde(default)]
    edited_at: Option<Time>,
}

/// Our view of `federation.interaction.edited`: what the notifications of a
/// reply or mention from another server show since its post was edited.
#[derive(Debug, Clone, Deserialize)]
struct InteractionEdited {
    interaction_id: Uuid,
    /// The account here it is for.
    user_id: Uuid,
    body: Localized,
    #[serde(default)]
    edited_at: Option<Time>,
}

/// One edit, as this module applies it.
struct Edit<'a> {
    quoting: &'a Quoting,
    ref_id: Uuid,
    /// Whose edits these are: they go with that account (for an interaction
    /// from elsewhere, the account here it is for).
    author_id: Uuid,
    body: Localized,
    mentioned: Vec<Uuid>,
    owner: Option<(Uuid, String, Localized)>,
    edited_at: Time,
}

/// What the subject owner's mention of a top-level comment becomes when the
/// edit took the mention out.
#[derive(Debug, Clone, Deserialize)]
struct OwnerNotice {
    user_id: Uuid,
    kind: String,
    title: Localized,
}

/// The comment or interaction a notification quotes, and the version it
/// quotes (`None`: the text before any edit).
fn quoted(kind: &str, data: &serde_json::Value) -> Option<(Uuid, Option<Time>)> {
    let quoting = [COMMENTS, INTERACTIONS].into_iter().find(|quoting| kind.starts_with(quoting.kind_prefix))?;
    let ref_id = data.get(quoting.id_field)?.as_str().and_then(|id| Uuid::parse_str(id).ok())?;
    let version = data
        .get("edited_at")
        .filter(|value| !value.is_null())
        .and_then(|value| serde_json::from_value::<Time>(value.clone()).ok());
    Some((ref_id, version))
}

/// What a notification about a comment shows, given what is known of later
/// edits.
#[derive(Debug, Clone)]
pub(crate) enum Current {
    /// It quotes the latest known version.
    Unchanged,
    /// The comment was edited since: this is its body now, of this version,
    /// and — for the subject owner's mention the edit took out — the kind
    /// and title of the ordinary notification it becomes.
    Edited { body: Localized, edited_at: Time, becomes: Option<(String, Localized)> },
    /// It announces a mention the comment no longer contains.
    Unmentioned,
}

impl Current {
    /// Brings a notification's kind, title, body and data up to date.
    /// `false` when it is to be dropped.
    pub(crate) fn apply(
        self,
        kind: &mut String,
        title: &mut Localized,
        body: &mut Localized,
        data: &mut serde_json::Value,
    ) -> bool {
        match self {
            Current::Unchanged => true,
            Current::Unmentioned => false,
            Current::Edited { body: current, edited_at, becomes } => {
                *body = current;
                if let Some((new_kind, new_title)) = becomes {
                    *kind = new_kind;
                    *title = new_title;
                }
                if let Some(data) = data.as_object_mut() {
                    data.insert("edited_at".into(), serde_json::json!(edited_at));
                }
                true
            }
        }
    }
}

#[derive(sqlx::FromRow)]
struct EditRow {
    body_ja: String,
    body_en: String,
    mentioned: Vec<Uuid>,
    edited_at: Time,
    owner_id: Option<Uuid>,
    owner_kind: Option<String>,
    owner_title_ja: Option<String>,
    owner_title_en: Option<String>,
}

/// What a notification of `kind` to `user_id` with `data` should show now.
pub(crate) async fn current<'e, E: PgExecutor<'e>>(
    executor: E,
    kind: &str,
    user_id: Uuid,
    data: &serde_json::Value,
) -> AppResult<Current> {
    let Some((ref_id, version)) = quoted(kind, data) else {
        return Ok(Current::Unchanged);
    };
    let edit: Option<EditRow> = sqlx::query_as(
        "SELECT body_ja, body_en, mentioned, edited_at, owner_id, owner_kind, owner_title_ja, owner_title_en
         FROM notify_edits WHERE ref_id = $1 AND ($2::timestamptz IS NULL OR edited_at > $2)",
    )
    .bind(ref_id)
    .bind(version)
    .fetch_optional(executor)
    .await?;
    let Some(edit) = edit else { return Ok(Current::Unchanged) };
    let body = Localized::new(edit.body_ja, edit.body_en);
    if kind != MENTION_KIND || edit.mentioned.contains(&user_id) {
        return Ok(Current::Edited { body, edited_at: edit.edited_at, becomes: None });
    }
    Ok(match (edit.owner_id, edit.owner_kind, edit.owner_title_ja, edit.owner_title_en) {
        (Some(owner), Some(owner_kind), Some(ja), Some(en)) if owner == user_id => {
            Current::Edited { body, edited_at: edit.edited_at, becomes: Some((owner_kind, Localized::new(ja, en))) }
        }
        _ => Current::Unmentioned,
    })
}

impl Notify {
    /// `engagement.comment.edited`: entries quoting an older version of the
    /// comment show the new one, and mentions the new text dropped are
    /// withdrawn (the subject owner's becomes their "new comment" entry).
    /// Nobody the comment was hidden from is shown the new text. Serialized
    /// with the requests about the comment on its withdrawal lock.
    /// Idempotent, and an older edit than the latest one handled changes
    /// nothing.
    pub async fn handle_comment_edited(&self, event: &Event) -> AppResult<()> {
        let edit: CommentEdited = event.data()?;
        // Only an engagement kind, and only for a top-level comment's owner.
        let owner = edit
            .owner_notice
            .as_ref()
            .filter(|notice| notice.kind.starts_with(COMMENTS.kind_prefix) && notice.kind != MENTION_KIND)
            .map(|notice| (notice.user_id, notice.kind.clone(), clean_body(&notice.title)));
        self.apply_edit(Edit {
            quoting: &COMMENTS,
            ref_id: edit.comment_id,
            author_id: edit.author_id,
            body: clean_body(&edit.body),
            mentioned: edit.mentioned,
            owner,
            edited_at: edit.edited_at.unwrap_or(event.occurred_at),
        })
        .await
    }

    /// `federation.interaction.edited`: the entries of a reply or mention
    /// from another server quoting an older version of its post show the
    /// new body. The same rules as for a comment, without mentions to take
    /// out (a post narrowed or deleted there is withdrawn instead).
    pub async fn handle_interaction_edited(&self, event: &Event) -> AppResult<()> {
        let edit: InteractionEdited = event.data()?;
        self.apply_edit(Edit {
            quoting: &INTERACTIONS,
            ref_id: edit.interaction_id,
            author_id: edit.user_id,
            body: clean_body(&edit.body),
            mentioned: Vec::new(),
            owner: None,
            edited_at: edit.edited_at.unwrap_or(event.occurred_at),
        })
        .await
    }

    async fn apply_edit(&self, edit: Edit<'_>) -> AppResult<()> {
        let Edit { quoting, ref_id, author_id, body, mentioned, owner, edited_at } = edit;
        let mut tx = self.core.db.begin().await?;
        locks::lock(&mut tx, locks::key(ref_id)).await?;
        let latest: bool = sqlx::query_scalar(
            "INSERT INTO notify_edits AS e
                 (ref_id, author_id, body_ja, body_en, mentioned, edited_at, owner_id, owner_kind, owner_title_ja, owner_title_en)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
             ON CONFLICT (ref_id) DO UPDATE SET
                 author_id = EXCLUDED.author_id, body_ja = EXCLUDED.body_ja, body_en = EXCLUDED.body_en,
                 mentioned = EXCLUDED.mentioned, edited_at = EXCLUDED.edited_at,
                 owner_id = EXCLUDED.owner_id, owner_kind = EXCLUDED.owner_kind,
                 owner_title_ja = EXCLUDED.owner_title_ja, owner_title_en = EXCLUDED.owner_title_en,
                 recorded_at = now()
             WHERE e.edited_at <= EXCLUDED.edited_at
             RETURNING true",
        )
        .bind(ref_id)
        .bind(author_id)
        .bind(&body.ja)
        .bind(&body.en)
        .bind(&mentioned)
        .bind(edited_at)
        .bind(owner.as_ref().map(|(user_id, _, _)| *user_id))
        .bind(owner.as_ref().map(|(_, kind, _)| kind.as_str()))
        .bind(owner.as_ref().map(|(_, _, title)| title.ja.as_str()))
        .bind(owner.as_ref().map(|(_, _, title)| title.en.as_str()))
        .fetch_optional(&mut *tx)
        .await?
        .unwrap_or(false);
        if !latest {
            tx.commit().await?;
            return Ok(());
        }
        // Entries quoting it ($1), at an older version than this one ($4).
        const QUOTES: &str =
            "refs @> ARRAY[$1]::uuid[] AND jsonb_typeof(data) = 'object' AND data->>$2::text = $1::text
               AND (data->>'edited_at' IS NULL OR (data->>'edited_at')::timestamptz < $4)";
        // Entries it was hidden from (by an audience change that has not
        // reached them yet, or that they were spared by being newer) are
        // left alone: the new text is not for them.
        const VISIBLE: &str = "NOT EXISTS (
                 SELECT 1 FROM notify_audiences a
                 WHERE a.ref_id = $1 AND a.visible_to IS NOT NULL AND n.occurred_at <= a.changed_at
                   AND a.owner_id <> n.user_id AND NOT n.user_id = ANY(a.visible_to)
             )";
        // The owner's mention the edit took out: their "new comment" entry now.
        if let Some((owner_id, owner_kind, title)) = &owner {
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "UPDATE notifications n SET kind = $5, title_ja = $6, title_en = $7, body_ja = $3, body_en = $8,
                     data = jsonb_set(data, '{{edited_at}}', to_jsonb($4::timestamptz))
                 WHERE {QUOTES} AND kind = $9 AND user_id = $10 AND NOT $10 = ANY($11) AND {VISIBLE}"
            )))
            .bind(ref_id)
            .bind(quoting.id_field)
            .bind(&body.ja)
            .bind(edited_at)
            .bind(owner_kind)
            .bind(&title.ja)
            .bind(&title.en)
            .bind(&body.en)
            .bind(MENTION_KIND)
            .bind(owner_id)
            .bind(&mentioned)
            .execute(&mut *tx)
            .await?;
        }
        // A comment or post reaches a handful of people (the owner, the
        // people it answers and mentions), so this is one statement each.
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE notifications n SET body_ja = $3, body_en = $5,
                 data = jsonb_set(data, '{{edited_at}}', to_jsonb($4::timestamptz))
             WHERE {QUOTES} AND starts_with(kind, $6) AND category <> $7
               AND NOT (kind = $8 AND NOT user_id = ANY($9))
               AND {VISIBLE}"
        )))
        .bind(ref_id)
        .bind(quoting.id_field)
        .bind(&body.ja)
        .bind(edited_at)
        .bind(&body.en)
        .bind(quoting.kind_prefix)
        .bind(UNWITHDRAWABLE_CATEGORY)
        .bind(MENTION_KIND)
        .bind(&mentioned)
        .execute(&mut *tx)
        .await?;
        let removed: Vec<(Uuid, Uuid)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "DELETE FROM notifications WHERE {QUOTES} AND kind = $3 AND NOT user_id = ANY($5) RETURNING user_id, id"
        )))
        .bind(ref_id)
        .bind(quoting.id_field)
        .bind(MENTION_KIND)
        .bind(edited_at)
        .bind(&mentioned)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        self.announce_removed(removed).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engagement_kinds_quote_a_comment_and_remote_kinds_an_interaction() {
        let comment = Uuid::now_v7();
        let at = now();
        let data = serde_json::json!({ "comment_id": comment, "parent_id": null, "edited_at": at });
        assert_eq!(quoted("engagement.reply", &data), Some((comment, Some(at))));
        assert_eq!(quoted("community.reply", &data), None);
        let never_edited = serde_json::json!({ "comment_id": comment, "edited_at": null });
        assert_eq!(quoted("engagement.comment", &never_edited), Some((comment, None)));
        assert_eq!(quoted("engagement.comment", &serde_json::json!({ "comment_id": comment })), Some((comment, None)));
        assert_eq!(quoted("engagement.like", &serde_json::json!({})), None);
        let reply =
            serde_json::json!({ "interaction_id": comment, "url": "https://elsewhere.example/1", "edited_at": at });
        assert_eq!(quoted("note.remote_reply", &reply), Some((comment, Some(at))));
        assert_eq!(quoted("note.remote_like", &serde_json::json!({ "url": "" })), None, "a like quotes nothing");
        assert_eq!(quoted("engagement.comment", &reply), None, "each kind names its own field");
    }

    #[test]
    fn an_edit_replaces_the_body_and_the_version() {
        let at = now();
        let (mut kind, mut title) = ("engagement.mention".to_owned(), Localized::same("mentioned you"));
        let (mut body, mut data) =
            (Localized::same("old"), serde_json::json!({ "comment_id": "x", "edited_at": null }));
        let edited = Current::Edited { body: Localized::same("new"), edited_at: at, becomes: None };
        assert!(edited.apply(&mut kind, &mut title, &mut body, &mut data));
        assert_eq!((kind.as_str(), body.ja.as_str()), ("engagement.mention", "new"));
        assert_eq!(serde_json::from_value::<Time>(data["edited_at"].clone()).unwrap(), at);
        let becomes = Some(("engagement.comment".to_owned(), Localized::same("commented")));
        let converted = Current::Edited { body: Localized::same("new"), edited_at: at, becomes };
        assert!(converted.apply(&mut kind, &mut title, &mut body, &mut data));
        assert_eq!((kind.as_str(), title.ja.as_str()), ("engagement.comment", "commented"));
        assert!(!Current::Unmentioned.apply(&mut kind, &mut title, &mut body, &mut data));
    }
}
