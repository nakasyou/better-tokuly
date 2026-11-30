//! Following accounts on other servers (`federation_following`): finding
//! them by address, Follow and Undo, their server's answer, and blocks
//! either way.
//!
//! Only an account that federates follows out — never a minor, never one
//! that is suspended (see `accounts`). A follow is `pending` until the
//! other server accepts it, then `accepted`: from then on that account's
//! public posts are taken (`inbox`) and reach the follower's following timeline
//! ([`crate::RemoteTimeline`]). A `Reject`, an Undo, a block either way, the
//! other account's `Delete` or this one leaving the fediverse ends it.
//!
//! Limits per account: [`LOOKUPS_PER_MINUTE`] lookups (each may fetch from
//! another server), [`FOLLOW_CHANGES_PER_HOUR`] follows, unfollows and
//! blocks (each is a delivery), and `max_following` follows at a time.
use std::time::Duration;

use axum::http::StatusCode;
use serde_json::Value;
use sqlx::PgConnection;
use tokuly_core::prelude::*;
use tokuly_media::link_preview::image_proxy::{self, Kind};
use tokuly_proto::{
    common::{Image, PageInfo},
    federation::{RemoteAccount, RemoteEmoji, RemoteFollowState, RemoteProfileField},
};

use crate::{
    Federation,
    delivery::{self, Outgoing},
    documents::{self, LocalActor},
    inbox::Answer,
    instances::covering_hosts,
    remote::{FetchError, RemoteActor, parse_address},
};

const LOOKUPS_PER_MINUTE: u32 = 30;
const FOLLOW_CHANGES_PER_HOUR: u32 = 60;

/// An account elsewhere as the owner of `user_id` sees it.
fn account_view(core: &Core, actor: &RemoteActor, state: Option<&str>, blocked: bool) -> RemoteAccount {
    // Through the image proxy: the other server never learns who looks.
    let picture = |url: &str, kind: Kind| {
        (!url.is_empty()).then(|| Image { url: image_proxy::proxy_url(core, kind, url), ..Default::default() })
    };
    RemoteAccount {
        id: actor.id.to_string(),
        avatar: picture(&actor.avatar_url, Kind::Icon).into(),
        header: picture(&actor.header_url, Kind::Image).into(),
        fields: actor
            .fields
            .iter()
            .map(|field| RemoteProfileField {
                name: field.name.clone(),
                value: field.value.clone(),
                ..Default::default()
            })
            .collect(),
        emojis: actor
            .emojis
            .iter()
            .filter_map(|emoji| {
                Some(RemoteEmoji {
                    name: emoji.name.clone(),
                    image: picture(&emoji.url, Kind::Icon)?.into(),
                    ..Default::default()
                })
            })
            .collect(),
        actor_url: actor.uri.clone(),
        address: actor.address(),
        display_name: actor.display_name.clone(),
        summary: actor.summary.clone(),
        profile_url: actor.profile_url.clone(),
        bot: actor.bot,
        follow_state: match state {
            Some("accepted") => RemoteFollowState::REMOTE_FOLLOW_STATE_FOLLOWING,
            Some(_) => RemoteFollowState::REMOTE_FOLLOW_STATE_PENDING,
            None => RemoteFollowState::REMOTE_FOLLOW_STATE_UNSPECIFIED,
        }
        .into(),
        blocked,
        ..Default::default()
    }
}

fn not_found(e: FetchError) -> AppError {
    tracing::debug!(error = %e, "federation: remote account not had");
    match e {
        FetchError::Limited => AppError::rate_limited("RATE_LIMITED", "too many requests to that server just now"),
        _ => AppError::not_found("REMOTE_ACCOUNT_NOT_FOUND", "no such account on that server"),
    }
}

#[derive(sqlx::FromRow)]
struct FollowingRow {
    id: Uuid,
    state: String,
    #[sqlx(flatten)]
    actor: RemoteActor,
}

impl Federation {
    async fn require_federating(&self, user_id: Uuid) -> AppResult<LocalActor> {
        self.federating(user_id)
            .await?
            .ok_or_else(|| AppError::precondition("FEDERATION_OFF", "the account does not federate"))
    }

    async fn limit_follow_changes(&self, user_id: Uuid) -> AppResult<()> {
        self.core
            .cache
            .rate_limit(&format!("federation:follows:{user_id}"), FOLLOW_CHANGES_PER_HOUR, Duration::from_secs(3600))
            .await
    }

    /// Where the owner of `user_id` stands with `actor`.
    async fn view(&self, user_id: Uuid, actor: &RemoteActor) -> AppResult<RemoteAccount> {
        let (state, blocked, hidden): (Option<String>, bool, bool) = sqlx::query_as(
            "SELECT (SELECT state FROM federation_following WHERE user_id = $1 AND actor_uri = $2),
                    EXISTS (SELECT 1 FROM federation_blocked_actors WHERE user_id = $1 AND actor_uri = $2),
                    EXISTS (SELECT 1 FROM federation_hidden_hosts WHERE user_id = $1 AND host = ANY($3))",
        )
        .bind(user_id)
        .bind(&actor.uri)
        .bind(covering_hosts(&actor.host))
        .fetch_one(&self.core.db)
        .await?;
        Ok(RemoteAccount { server_hidden: hidden, ..account_view(&self.core, actor, state.as_deref(), blocked) })
    }

    /// `LookUpRemoteAccount`: the account at an address or actor URL.
    pub(crate) async fn look_up(
        &self,
        user_id: Uuid,
        address: &str,
        requester: Option<&str>,
    ) -> AppResult<RemoteAccount> {
        self.require_federating(user_id).await?;
        self.core
            .cache
            .rate_limit(&format!("federation:lookups:{user_id}"), LOOKUPS_PER_MINUTE, Duration::from_secs(60))
            .await?;
        let address = address.trim();
        let actor = if address.starts_with("https://") || address.starts_with("http://") {
            self.actor_at(address, requester).await
        } else {
            let (name, host) = parse_address(address)
                .ok_or_else(|| AppError::invalid("INVALID_ADDRESS", "an address looks like @name@host"))?;
            ensure!(!self.urls.is_host(&host), invalid, "INVALID_ADDRESS", "that is an account of this server");
            self.actor_by_address(&name, &host, requester).await
        }
        .map_err(not_found)?;
        self.view(user_id, &actor).await
    }

    /// `FollowRemoteAccount`: asks the account's server to let `user_id` follow it.
    pub(crate) async fn follow_remote(
        &self,
        user_id: Uuid,
        actor_url: &str,
        requester: Option<&str>,
    ) -> AppResult<RemoteAccount> {
        let me = self.require_federating(user_id).await?;
        self.limit_follow_changes(user_id).await?;
        let actor = self.actor_at(actor_url, requester).await.map_err(not_found)?;
        ensure!(
            !self.policy_of(&actor.host).await?.refuses_follows(),
            precondition,
            "REMOTE_SERVER_LIMITED",
            "this server does not take new follows of that server's accounts"
        );
        let mut tx = self.core.db.begin().await?;
        // Follows of one account are counted and stored one at a time.
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('federation-following:' || $1::text, 0))")
            .bind(user_id)
            .execute(&mut *tx)
            .await?;
        let (blocked, already, count): (bool, bool, i64) = sqlx::query_as(
            "SELECT EXISTS (SELECT 1 FROM federation_blocked_actors WHERE user_id = $1 AND actor_uri = $2)
                 OR EXISTS (SELECT 1 FROM federation_blocked_by WHERE user_id = $1 AND actor_uri = $2),
                    EXISTS (SELECT 1 FROM federation_following WHERE user_id = $1 AND actor_uri = $2),
                    (SELECT count(*) FROM federation_following WHERE user_id = $1)",
        )
        .bind(user_id)
        .bind(&actor.uri)
        .fetch_one(&mut *tx)
        .await?;
        ensure!(!blocked, precondition, "REMOTE_ACCOUNT_BLOCKED", "one of you blocked the other");
        if !already {
            ensure!(
                count < self.cfg.max_following,
                precondition,
                "FOLLOWING_LIMIT_REACHED",
                "you follow as many accounts on other servers as you may"
            );
            let follow_id = documents::new_follow_id(&self.urls, me.actor_id);
            sqlx::query("INSERT INTO federation_following (user_id, actor_uri, follow_id) VALUES ($1, $2, $3)")
                .bind(user_id)
                .bind(&actor.uri)
                .bind(&follow_id)
                .execute(&mut *tx)
                .await?;
            let follow = documents::follow_out(&self.urls, me.actor_id, &follow_id, &actor.uri);
            let queued = delivery::queue(
                &mut tx,
                &Outgoing { user_id, kind: "follow", activity: &follow, note: None },
                std::slice::from_ref(&actor.inbox),
            )
            .await?;
            tx.commit().await?;
            self.dispatch(&queued).await;
        }
        self.view(user_id, &actor).await
    }

    /// `UnfollowRemoteAccount`.
    pub(crate) async fn unfollow_remote(&self, user_id: Uuid, actor_url: &str) -> AppResult<()> {
        self.limit_follow_changes(user_id).await?;
        let mut tx = self.core.db.begin().await?;
        let actor_id: Option<Uuid> = sqlx::query_scalar("SELECT actor_id FROM federation_accounts WHERE user_id = $1")
            .bind(user_id)
            .fetch_optional(&mut *tx)
            .await?;
        let Some(actor_id) = actor_id else { return Ok(()) };
        let queued = self.end_follow(&mut tx, user_id, actor_id, actor_url).await?;
        tx.commit().await?;
        self.dispatch(&queued).await;
        Ok(())
    }

    /// Ends the follow of `actor_uri` by `user_id`, if there is one: the
    /// posts leave the following timeline, and its server is told (`Undo`).
    /// Hand the deliveries to `dispatch` after the commit.
    pub(crate) async fn end_follow(
        &self,
        tx: &mut PgConnection,
        user_id: Uuid,
        actor_id: Uuid,
        actor_uri: &str,
    ) -> AppResult<Vec<Uuid>> {
        let ended: Option<(String, String)> = sqlx::query_as(
            "DELETE FROM federation_following f USING federation_remote_actors a
             WHERE a.uri = f.actor_uri AND f.user_id = $1 AND f.actor_uri = $2
             RETURNING f.follow_id, a.inbox",
        )
        .bind(user_id)
        .bind(actor_uri)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((follow_id, inbox)) = ended else { return Ok(Vec::new()) };
        self.timeline().remove_reader(tx, user_id, Some(actor_uri)).await?;
        let undo = documents::undo_follow(&self.urls, actor_id, &follow_id, actor_uri, new_id());
        delivery::queue(tx, &Outgoing { user_id, kind: "undo_follow", activity: &undo, note: None }, &[inbox]).await
    }

    /// Ends every follow of `user_id` (the account leaves the fediverse).
    pub(crate) async fn unfollow_all(
        &self,
        tx: &mut PgConnection,
        user_id: Uuid,
        actor_id: Uuid,
    ) -> AppResult<Vec<Uuid>> {
        let followed: Vec<String> = sqlx::query_scalar("SELECT actor_uri FROM federation_following WHERE user_id = $1")
            .bind(user_id)
            .fetch_all(&mut *tx)
            .await?;
        let mut queued = Vec::new();
        for actor_uri in followed {
            queued.extend(self.end_follow(tx, user_id, actor_id, &actor_uri).await?);
        }
        self.timeline().remove_reader(tx, user_id, None).await?;
        Ok(queued)
    }

    /// `BlockRemoteAccount`: neither follows the other any more (its server
    /// is told), its follows are refused and its posts no longer arrive.
    pub(crate) async fn block_remote(&self, user_id: Uuid, actor_url: &str) -> AppResult<()> {
        let url = self
            .check_remote_url(actor_url)
            .map_err(|_| AppError::not_found("REMOTE_ACCOUNT_NOT_FOUND", "no such account on that server"))?;
        let actor_uri = url.as_str();
        self.limit_follow_changes(user_id).await?;
        let mut tx = self.core.db.begin().await?;
        sqlx::query(
            "INSERT INTO federation_blocked_actors (user_id, actor_uri) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        )
        .bind(user_id)
        .bind(actor_uri)
        .execute(&mut *tx)
        .await?;
        let actor_id: Option<Uuid> = sqlx::query_scalar("SELECT actor_id FROM federation_accounts WHERE user_id = $1")
            .bind(user_id)
            .fetch_optional(&mut *tx)
            .await?;
        let mut queued = Vec::new();
        if let Some(actor_id) = actor_id {
            queued.extend(self.end_follow(&mut tx, user_id, actor_id, actor_uri).await?);
            let follower: Option<(String, String)> = sqlx::query_as(
                "DELETE FROM federation_followers f USING federation_remote_actors a
                 WHERE a.uri = f.actor_uri AND f.user_id = $1 AND f.actor_uri = $2
                 RETURNING f.follow_id, a.inbox",
            )
            .bind(user_id)
            .bind(actor_uri)
            .fetch_optional(&mut *tx)
            .await?;
            if let Some((follow_id, inbox)) = follower {
                let reject = documents::answer(&self.urls, "Reject", actor_id, &follow_id, actor_uri, new_id());
                queued.extend(
                    delivery::queue(
                        &mut tx,
                        &Outgoing { user_id, kind: "reject", activity: &reject, note: None },
                        &[inbox],
                    )
                    .await?,
                );
            }
        }
        tx.commit().await?;
        self.dispatch(&queued).await;
        Ok(())
    }

    /// `UnblockRemoteAccount`.
    pub(crate) async fn unblock_remote(&self, user_id: Uuid, actor_url: &str) -> AppResult<()> {
        self.limit_follow_changes(user_id).await?;
        let actor_uri =
            self.check_remote_url(actor_url).map(|url| url.to_string()).unwrap_or_else(|_| actor_url.to_owned());
        sqlx::query("DELETE FROM federation_blocked_actors WHERE user_id = $1 AND actor_uri = $2")
            .bind(user_id)
            .bind(actor_uri)
            .execute(&self.core.db)
            .await?;
        Ok(())
    }

    /// `ListRemoteFollowing`, newest first.
    pub(crate) async fn list_following(&self, user_id: Uuid, page: &Page) -> AppResult<(Vec<RemoteAccount>, PageInfo)> {
        let before: Option<Uuid> = page.decode()?;
        let mut rows: Vec<FollowingRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT f.id, f.state, {columns}
             FROM federation_following f JOIN federation_remote_actors a ON a.uri = f.actor_uri
             WHERE f.user_id = $1 AND ($2::uuid IS NULL OR f.id < $2)
             ORDER BY f.id DESC LIMIT $3",
            columns = crate::remote::prefixed_actor_columns("a"),
        )))
        .bind(user_id)
        .bind(before)
        .bind(page.fetch())
        .fetch_all(&self.core.db)
        .await?;
        let info = page.finish(&mut rows, |row| row.id);
        // A blocked account is followed by nobody who blocked it.
        Ok((rows.iter().map(|row| account_view(&self.core, &row.actor, Some(&row.state), false)).collect(), info))
    }

    /// `Accept` or `Reject` (`accepted`) of a Follow sent from here.
    pub(crate) async fn follow_answered(
        &self,
        signer: &RemoteActor,
        activity: &Value,
        accepted: bool,
    ) -> AppResult<Answer> {
        let object = &activity["object"];
        let follow_id = object.as_str().or_else(|| object["id"].as_str()).unwrap_or_default();
        let mut tx = self.core.db.begin().await?;
        // Only the account that was asked answers.
        let user_id: Option<Uuid> = if accepted {
            sqlx::query_scalar(
                "UPDATE federation_following SET state = 'accepted', accepted_at = COALESCE(accepted_at, now())
                 WHERE follow_id = $1 AND actor_uri = $2 RETURNING user_id",
            )
        } else {
            sqlx::query_scalar(
                "DELETE FROM federation_following WHERE follow_id = $1 AND actor_uri = $2 RETURNING user_id",
            )
        }
        .bind(follow_id)
        .bind(&signer.uri)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(user_id) = user_id else { return Ok((StatusCode::ACCEPTED, "ignored")) };
        if accepted {
            // Someone who hides the server follows its accounts without reading them.
            if !self.hides(&mut tx, user_id, &signer.host).await? {
                self.timeline().add_reader(&mut tx, user_id, &signer.author()).await?;
            }
        } else {
            self.timeline().remove_reader(&mut tx, user_id, Some(&signer.uri)).await?;
        }
        tx.commit().await?;
        Ok((StatusCode::ACCEPTED, if accepted { "accepted" } else { "rejected" }))
    }

    /// `Block` of an account here (`blocked`), or its `Undo`: while it
    /// stands, neither follows the other.
    pub(crate) async fn blocked_by(
        &self,
        signer: &RemoteActor,
        target: Option<&str>,
        blocked: bool,
    ) -> AppResult<Answer> {
        let actor_id = target.and_then(|target| self.urls.actor_id(target));
        let Some(user_id) = (match actor_id {
            Some(actor_id) => self.account_of_actor(actor_id).await?,
            None => None,
        }) else {
            return Ok((StatusCode::ACCEPTED, "ignored"));
        };
        let mut tx = self.core.db.begin().await?;
        if blocked {
            sqlx::query(
                "INSERT INTO federation_blocked_by (user_id, actor_uri) VALUES ($1, $2) ON CONFLICT DO NOTHING",
            )
            .bind(user_id)
            .bind(&signer.uri)
            .execute(&mut *tx)
            .await?;
            // They no longer take anything from here; nothing to tell them.
            for sql in [
                "DELETE FROM federation_following WHERE user_id = $1 AND actor_uri = $2",
                "DELETE FROM federation_followers WHERE user_id = $1 AND actor_uri = $2",
            ] {
                sqlx::query(sql).bind(user_id).bind(&signer.uri).execute(&mut *tx).await?;
            }
            self.timeline().remove_reader(&mut tx, user_id, Some(&signer.uri)).await?;
        } else {
            sqlx::query("DELETE FROM federation_blocked_by WHERE user_id = $1 AND actor_uri = $2")
                .bind(user_id)
                .bind(&signer.uri)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok((StatusCode::ACCEPTED, if blocked { "blocked" } else { "unblocked" }))
    }
}
