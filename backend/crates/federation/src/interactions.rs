//! What accounts on other servers do to our notes and accounts
//! (`federation_interactions`): likes (`Like`) and boosts (`Announce`) of a
//! note we published, replies to it, and mentions of an account here.
//!
//! Taken only when the note is published to other servers (or, for a
//! mention, the account federates) — so never a minor's, never a suspended
//! account's — and neither side blocked the other. One like and one boost
//! per account and note; each stored one counts towards the account's cap
//! (`inbox`). The note's counts are the notes domain's: this domain hands
//! over its own count each time (`RemoteTimeline::set_counts`), so a repeat
//! or a late Undo gives the same numbers.
//!
//! Who hears of it (a notification through `outbound::notify`): the note's
//! author or the mentioned account — not when they hide the server, not
//! when its server is silenced and they do not follow the account, not when
//! the text of a reply or mention holds one of their muted words.
use axum::http::StatusCode;
use serde_json::Value;
use sqlx::PgConnection;
use tokuly_core::{
    outbound::{self, Localized, NotificationRequest},
    prelude::*,
};
use tokuly_proto::common::SubjectType;

use crate::{Federation, html, inbox::Answer, instances::covering_hosts, remote::RemoteActor};

/// Accounts here one post may mention and be heard by.
pub(crate) const MAX_MENTIONS: usize = 5;
/// Mentions of accounts here one post is read for (the first ones).
pub(crate) const MENTIONS_READ: usize = 4 * MAX_MENTIONS;
/// The part of a reply or mention a notification quotes.
const EXCERPT_CHARS: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Like,
    Announce,
    Reply,
    Mention,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Like => "like",
            Self::Announce => "announce",
            Self::Reply => "reply",
            Self::Mention => "mention",
        }
    }
}

/// One interaction, as it arrived.
pub(crate) struct Incoming<'a> {
    pub kind: Kind,
    /// The Like or Announce, or the post of a reply or mention.
    pub activity_id: &'a str,
    /// The note of ours (not for a mention).
    pub note_id: Option<Uuid>,
    /// The account here (for a mention; for the others, the note's author).
    pub user_id: Option<Uuid>,
    /// Where it can be read (a reply or mention).
    pub url: &'a str,
    /// Its text (a reply or mention), plain: what muted words are matched
    /// against, and what a notification quotes.
    pub text: &'a str,
    /// Its content warning (a reply or mention), when it has one: a
    /// notification quotes that instead (empty: a warning without words).
    pub warning: Option<&'a str>,
}

impl Federation {
    /// The author of a note of ours other servers were sent and may still have.
    async fn published_author(&self, note_id: Uuid) -> AppResult<Option<Uuid>> {
        Ok(sqlx::query_scalar("SELECT author_id FROM federation_notes WHERE note_id = $1 AND state = 'published'")
            .bind(note_id)
            .fetch_optional(&self.core.db)
            .await?)
    }

    /// The note of ours an object ID names, if any.
    pub(crate) fn our_note(&self, object: &str) -> Option<Uuid> {
        self.urls.note_id(object)
    }

    /// Takes one interaction (see the module documentation); a word for the answer.
    pub(crate) async fn interacted(&self, signer: &RemoteActor, incoming: Incoming<'_>) -> AppResult<Answer> {
        let ignored = Ok((StatusCode::ACCEPTED, "ignored"));
        if incoming.activity_id.is_empty() || incoming.activity_id.len() > 2048 {
            return Ok((StatusCode::BAD_REQUEST, "no activity ID"));
        }
        let user_id = match (incoming.note_id, incoming.user_id) {
            (Some(note_id), _) => match self.published_author(note_id).await? {
                Some(author) => author,
                None => return ignored,
            },
            (None, Some(user_id)) => user_id,
            (None, None) => return ignored,
        };
        // A minor's, a suspended or deleted account's, one turned off: nothing.
        if self.federating(user_id).await?.is_none() {
            return ignored;
        }
        let (blocked, follows, hidden): (bool, bool, bool) = sqlx::query_as(
            "SELECT EXISTS (SELECT 1 FROM federation_blocked_actors WHERE user_id = $1 AND actor_uri = $2)
                 OR EXISTS (SELECT 1 FROM federation_blocked_by WHERE user_id = $1 AND actor_uri = $2),
                    EXISTS (SELECT 1 FROM federation_following WHERE user_id = $1 AND actor_uri = $2 AND state = 'accepted'),
                    EXISTS (SELECT 1 FROM federation_hidden_hosts WHERE user_id = $1 AND host = ANY($3))",
        )
        .bind(user_id)
        .bind(&signer.uri)
        .bind(covering_hosts(&signer.host))
        .fetch_one(&self.core.db)
        .await?;
        if blocked {
            return ignored;
        }
        let policy = self.policy_of(&signer.host).await?;
        let muted = !incoming.text.is_empty() && self.timeline().mutes(user_id, incoming.text).await?;
        let announce = !hidden && !muted && (follows || !policy.reaches_followers_only());

        let mut tx = self.core.db.begin().await?;
        let stored: Option<Uuid> = sqlx::query_scalar(
            "INSERT INTO federation_interactions (kind, user_id, note_id, actor_uri, activity_id, url)
             VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT DO NOTHING RETURNING id",
        )
        .bind(incoming.kind.as_str())
        .bind(user_id)
        .bind(incoming.note_id)
        .bind(&signer.uri)
        .bind(incoming.activity_id)
        .bind(incoming.url)
        .fetch_optional(&mut *tx)
        .await?;
        // A repeat (or a second like of the same note) is no new interaction and uses no cap.
        if stored.is_none() {
            return ignored;
        }
        if let Some(cap) = self.over_post_cap(&signer.uri).await? {
            tx.rollback().await?;
            self.dropped(&signer.uri, cap);
            return Ok((StatusCode::ACCEPTED, "dropped"));
        }
        if let Some(note_id) = incoming.note_id {
            self.recount(&mut tx, &[note_id]).await?;
        }
        if announce {
            outbound::notify(&mut *tx, &notice(signer, &incoming, user_id)).await?;
        }
        tx.commit().await?;
        Ok((StatusCode::ACCEPTED, "taken"))
    }

    /// `Undo` of a Like or Announce (`object` is it or its ID), by its own actor.
    pub(crate) async fn undone(&self, signer: &RemoteActor, object: &Value) -> AppResult<Answer> {
        let Some(id) = object.as_str().or_else(|| object["id"].as_str()) else {
            return Ok((StatusCode::ACCEPTED, "ignored"));
        };
        self.withdraw_interactions(signer, id, &["like", "announce"]).await
    }

    /// A reply or mention's post was deleted by its author.
    pub(crate) async fn post_withdrawn(&self, signer: &RemoteActor, uri: &str) -> AppResult<Answer> {
        self.withdraw_interactions(signer, uri, &["reply", "mention"]).await
    }

    async fn withdraw_interactions(&self, signer: &RemoteActor, id: &str, kinds: &[&str]) -> AppResult<Answer> {
        let mut tx = self.core.db.begin().await?;
        let notes: Vec<Option<Uuid>> = sqlx::query_scalar(
            "DELETE FROM federation_interactions WHERE actor_uri = $1 AND activity_id = $2 AND kind = ANY($3)
             RETURNING note_id",
        )
        .bind(&signer.uri)
        .bind(id)
        .bind(kinds)
        .fetch_all(&mut *tx)
        .await?;
        let removed = !notes.is_empty();
        self.recount(&mut tx, &notes.into_iter().flatten().collect::<Vec<_>>()).await?;
        tx.commit().await?;
        Ok((StatusCode::ACCEPTED, if removed { "withdrawn" } else { "ignored" }))
    }

    /// Hands the notes domain this domain's counts of `note_ids` as they are now.
    pub(crate) async fn recount(&self, tx: &mut PgConnection, note_ids: &[Uuid]) -> AppResult<()> {
        let mut note_ids = note_ids.to_vec();
        note_ids.sort_unstable();
        note_ids.dedup();
        for note_id in note_ids {
            let (likes, boosts, replies): (i64, i64, i64) = sqlx::query_as(
                "SELECT count(*) FILTER (WHERE kind = 'like'), count(*) FILTER (WHERE kind = 'announce'),
                        count(*) FILTER (WHERE kind = 'reply')
                 FROM federation_interactions WHERE note_id = $1",
            )
            .bind(note_id)
            .fetch_one(&mut *tx)
            .await?;
            self.timeline().set_counts(tx, note_id, likes, boosts, replies).await?;
        }
        Ok(())
    }

    /// The account elsewhere is gone, or its server suspended: its
    /// interactions go and the notes' counts are put right.
    pub(crate) async fn forget_interactions(&self, tx: &mut PgConnection, actor_uris: &[String]) -> AppResult<()> {
        let notes: Vec<Option<Uuid>> =
            sqlx::query_scalar("DELETE FROM federation_interactions WHERE actor_uri = ANY($1) RETURNING note_id")
                .bind(actor_uris)
                .fetch_all(&mut *tx)
                .await?;
        self.recount(tx, &notes.into_iter().flatten().collect::<Vec<_>>()).await
    }
}

/// The notification of an interaction for `user_id`.
fn notice(actor: &RemoteActor, incoming: &Incoming<'_>, user_id: Uuid) -> NotificationRequest {
    let name = if actor.display_name.is_empty() { actor.address() } else { actor.display_name.clone() };
    // Behind a warning, the warning is quoted, never what it covers.
    let quoted = match incoming.warning {
        Some("") => Localized::new("注意書きのついた投稿", "A post with a content warning"),
        Some(line) => Localized::same(format!("⚠️ {}", html::excerpt(line, EXCERPT_CHARS))),
        None => Localized::same(html::excerpt(incoming.text, EXCERPT_CHARS)),
    };
    let address = actor.address();
    let (kind, title, body) = match incoming.kind {
        Kind::Like => (
            "note.remote_like",
            Localized::new(format!("{name}さんがいいねしたよ!"), format!("{name} liked your note")),
            Localized::same(address.clone()),
        ),
        Kind::Announce => (
            "note.remote_boost",
            Localized::new(format!("{name}さんがブーストしたよ!"), format!("{name} boosted your note")),
            Localized::same(address.clone()),
        ),
        Kind::Reply => (
            "note.remote_reply",
            Localized::new(format!("{name}さんから返信がきたよ!"), format!("{name} replied to your note")),
            quoted,
        ),
        Kind::Mention => (
            "note.remote_mention",
            Localized::new(format!("{name}さんがメンションしたよ!"), format!("{name} mentioned you")),
            quoted,
        ),
    };
    // Likes and boosts open the note; a reply or mention opens who wrote
    // it, where they can be blocked or their server hidden.
    let path = match (incoming.kind, incoming.note_id) {
        (Kind::Like | Kind::Announce, Some(note_id)) => format!("/notes/{note_id}"),
        _ => format!("/fediverse/{address}"),
    };
    let mut request = NotificationRequest::new(user_id, kind, title, body, path)
        .data(serde_json::json!({ "actor_url": actor.uri, "address": address, "url": incoming.url }));
    if let Some(note_id) = incoming.note_id {
        request = request.subject(SubjectType::SUBJECT_TYPE_NOTE, note_id);
        // Likes and boosts of one note gather into one notification.
        if matches!(incoming.kind, Kind::Like | Kind::Announce) {
            request = request.collapse(format!("{kind}:{note_id}"));
        }
    }
    request
}
