//! Activities other servers post to the inboxes (an account's, or the
//! shared one).
//!
//! Nothing is believed before the signature is: the request must be signed
//! (see [`crate::signatures`]) by a key whose owner is the activity's
//! actor. The key is fetched from its server through the egress guard and
//! cached; a signature that fails with a cached key fetches it once more
//! (the other side may have rotated it). The request must have been made to
//! this server's host. Each server may post `inbox_per_host_per_minute`
//! activities a minute, counted once its signature holds. A signed request
//! is taken once: the same key, inbox, date and body again is refused.
//!
//! Understood:
//!
//! - `Follow` of an account that federates (accepted at once, unless that
//!   account blocked the follower or has as many followers as allowed: then
//!   rejected), and `Undo` of it;
//! - `Accept` and `Reject` of a Follow sent from here (`following`);
//! - `Create` and `Update` of a public post (a `Note` or a poll) by the
//!   signer itself, taken only while someone here has an accepted follow of
//!   it and only up to `posts_per_actor_per_minute` and `_per_day` stored
//!   posts of that account (repeats and edits of posts never taken do not
//!   count; more are acknowledged, dropped and counted in
//!   `tokuly.federation.posts_dropped`), and `Delete` of such a post, always
//!   honoured;
//! - `Block` of an account here, and its `Undo` (`following`);
//! - `Delete` of the actor itself (its follows and posts go).
//!
//! Everything else — replies, boosts, likes, followers-only and direct
//! posts — is acknowledged and ignored for now.
use std::time::Duration;

use axum::http::{HeaderMap, Method, StatusCode};
use serde_json::Value;
use tokuly_core::prelude::*;

use crate::{
    Federation, RemoteImage, RemotePost,
    as2::{self, id_of, ids_of, is_public, time_of},
    delivery::{self, Outgoing},
    documents, html,
    instances::Policy,
    interactions::{Incoming, Kind, MAX_MENTIONS, MENTIONS_READ, Quoted},
    remote::{self, FetchError, RemoteActor, authority},
    signatures::{SignedRequest, Verified},
};

/// The largest activity accepted.
pub(crate) const MAX_ACTIVITY_BYTES: usize = 256 * 1024;
/// Activities one address may post per minute, whoever signs them.
const POSTS_PER_ADDRESS_PER_MINUTE: u32 = 600;
/// How long a signed request is remembered: the dates a signature is
/// accepted with lie within this span (`signatures::MAX_SKEW` either way).
const REPLAY_MEMORY: Duration = Duration::from_secs(2 * 3600 + 300);
/// A cached key that fails is fetched again only if it is older than this.
const REFETCH_AFTER: chrono::Duration = chrono::Duration::minutes(1);

/// What an inbox answers.
pub(crate) type Answer = (StatusCode, &'static str);

/// An inbox request as it arrived.
pub(crate) struct Delivered<'a> {
    /// The actor ID whose inbox it is; `None` for the shared inbox.
    pub inbox_of: Option<Uuid>,
    pub method: &'a Method,
    pub path_and_query: &'a str,
    pub host: Option<&'a str>,
    pub headers: &'a HeaderMap,
    pub body: &'a [u8],
    pub client_ip: Option<String>,
}

/// The activities understood here; the actor types an `Update` may be of.
const ACTIVITIES: &[&str] =
    &["Follow", "Undo", "Like", "Announce", "Accept", "Reject", "Block", "Create", "Update", "Delete"];
const ACTORS: &[&str] = &["Person", "Service", "Application", "Group", "Organization"];

/// The most pictures of one post that are shown; the rest stay a link.
pub(crate) const MAX_IMAGES: usize = 4;
/// The longest description of a picture kept.
const MAX_ALT_CHARS: usize = 1500;
/// The largest width or height believed of a picture (the proxy decides anyway).
const MAX_SIDE: u64 = 16_384;

/// A post's attachments as pictures to show (at most [`MAX_IMAGES`], each
/// an image by its media type, its URL one `checked` accepts) and whether
/// anything else is left that only its server shows (videos, audio, more).
fn images_of(attachment: &Value, checked: impl Fn(&str) -> Option<String>) -> (Vec<RemoteImage>, bool) {
    let mut images = Vec::new();
    let mut rest = false;
    for item in as2::values(attachment) {
        let media_type = item["mediaType"].as_str().unwrap_or_default();
        let is_image = media_type.starts_with("image/") || (media_type.is_empty() && as2::has_type(item, "Image"));
        // An attachment by IRI alone is something only its server shows.
        let url = as2::urls(item).into_iter().find_map(&checked);
        match url {
            Some(url) if is_image && images.len() < MAX_IMAGES => {
                let side = |value: &Value| value.as_u64().filter(|side| *side <= MAX_SIDE).unwrap_or(0) as u32;
                images.push(RemoteImage {
                    url,
                    alt: remote::clean_text(as2::text(item, "name").map_or("", |(name, _)| name), MAX_ALT_CHARS),
                    width: side(&item["width"]),
                    height: side(&item["height"]),
                });
            }
            _ => rest = true,
        }
    }
    (images, rest)
}

/// A post's content warning, as Mastodon writes it: the line in `summary`
/// (plain, at most [`MAX_WARNING_CHARS`]), or `sensitive` without one (an
/// empty line); `None` without either.
fn content_warning(object: &Value) -> Option<String> {
    let line = as2::text(object, "summary")
        .map(|(line, _)| html::plain(line, MAX_WARNING_CHARS))
        .filter(|line| !line.is_empty());
    line.or_else(|| (object["sensitive"].as_bool() == Some(true)).then(String::new))
}

/// When a post was last edited (`updated`), never later than now.
fn edited_at(object: &Value) -> Option<Time> {
    time_of(&object["updated"]).map(|time| time.min(chrono::Utc::now()))
}

/// The longest content-warning line kept.
const MAX_WARNING_CHARS: usize = 100;

impl Federation {
    /// Handles one posted activity; the status (and a word for logs) to answer with.
    pub(crate) async fn receive(&self, request: Delivered<'_>) -> Answer {
        match self.try_receive(request).await {
            Ok(answer) | Err(answer) => answer,
        }
    }

    async fn try_receive(&self, request: Delivered<'_>) -> Result<Answer, Answer> {
        if request.body.len() > MAX_ACTIVITY_BYTES {
            return Err((StatusCode::PAYLOAD_TOO_LARGE, "too large"));
        }
        if let Some(ip) = &request.client_ip {
            self.core
                .cache
                .rate_limit(&format!("federation:inbox:ip:{ip}"), POSTS_PER_ADDRESS_PER_MINUTE, Duration::from_secs(60))
                .await
                .map_err(|_| (StatusCode::TOO_MANY_REQUESTS, "slow down"))?;
        }
        let now = chrono::Utc::now();
        let signed = SignedRequest::read(
            request.method,
            &self.urls.origin(),
            request.path_and_query,
            request.host,
            request.headers,
            Some(request.body),
            now,
        )
        .map_err(|_| (StatusCode::UNAUTHORIZED, "signature"))?;
        // The signature covers the host: a request recorded at another server's inbox is not for this one.
        if !request.host.is_some_and(|host| self.urls.is_host(host)) {
            return Err((StatusCode::UNAUTHORIZED, "host"));
        }
        let activity = as2::parse(request.body).map_err(|_| (StatusCode::BAD_REQUEST, "not ActivityStreams"))?;
        let actor_uri = activity["actor"].as_str().ok_or((StatusCode::BAD_REQUEST, "no actor"))?.to_owned();
        let actor_url = self.check_remote_url(&actor_uri).map_err(|_| (StatusCode::BAD_REQUEST, "actor"))?;
        let host = authority(&actor_url).ok_or((StatusCode::BAD_REQUEST, "actor"))?;
        // A suspended server, or an account a moderator suspended, is not
        // listened to: acknowledged (so it stops sending) and dropped before
        // anything is fetched for it.
        match self.policy_of(&host).await {
            Ok(Policy::Suspend) => return Ok((StatusCode::ACCEPTED, "suspended")),
            Ok(_) => {}
            Err(_) => return Err((StatusCode::SERVICE_UNAVAILABLE, "try again")),
        }
        match self.actor_suspended(&actor_uri).await {
            Ok(true) => return Ok((StatusCode::ACCEPTED, "suspended")),
            Ok(false) => {}
            Err(_) => return Err((StatusCode::SERVICE_UNAVAILABLE, "try again")),
        }
        // The key must be on the actor's server before anything is fetched for it.
        let key_host = url::Url::parse(&signed.key_id).ok().and_then(|url| authority(&url));
        if key_host.as_deref() != Some(host.as_str()) {
            return Err((StatusCode::UNAUTHORIZED, "key"));
        }
        let is_self_delete =
            as2::has_type(&activity, "Delete") && id_of(&activity["object"]) == Some(actor_uri.as_str());
        let requester = request.client_ip.as_deref();
        let (signer, verified) = match self.verified_signer(&signed, requester).await {
            Ok(found) => found,
            // An account that is gone cannot show its key any more: nothing to undo.
            Err(_) if is_self_delete => return Ok((StatusCode::ACCEPTED, "unknown actor")),
            Err(answer) => return Err(answer),
        };
        if signer.uri != actor_uri {
            return Err((StatusCode::UNAUTHORIZED, "signed by someone else"));
        }
        // A request is taken once: a recording sent again (Follow after Undo) is refused.
        let first = self
            .core
            .cache
            .set_nx(&format!("federation:seen:{}", verified.replay_key()), "1", REPLAY_MEMORY)
            .await
            .map_err(|_| (StatusCode::SERVICE_UNAVAILABLE, "try again"))?;
        if !first {
            return Err((StatusCode::UNAUTHORIZED, "replayed"));
        }
        // Counted once the signature holds: nobody else can use up a server's share by naming it.
        self.core
            .cache
            .rate_limit(
                &format!("federation:inbox:host:{host}"),
                self.cfg.inbox_per_host_per_minute,
                Duration::from_secs(60),
            )
            .await
            .map_err(|_| (StatusCode::TOO_MANY_REQUESTS, "slow down"))?;
        self.act(request.inbox_of, &signer, &activity).await.map_err(|e| {
            tracing::warn!(error = %e, actor = %signer.uri, "federation: activity not handled");
            (StatusCode::INTERNAL_SERVER_ERROR, "error")
        })
    }

    /// The actor whose key made the signature, and the request as verified.
    async fn verified_signer(
        &self,
        signed: &SignedRequest,
        requester: Option<&str>,
    ) -> Result<(RemoteActor, Verified), Answer> {
        let unverified = |e: FetchError| {
            tracing::debug!(error = %e, key = %signed.key_id, "federation: key not had");
            (StatusCode::UNAUTHORIZED, "key")
        };
        let actor = self.actor_for_key(&signed.key_id, false, requester).await.map_err(unverified)?;
        if let Some(verified) = signed.verify(&actor.public_key_pem) {
            return Ok((actor, verified));
        }
        if chrono::Utc::now() - actor.fetched_at < REFETCH_AFTER {
            return Err((StatusCode::UNAUTHORIZED, "signature"));
        }
        let actor = self.actor_for_key(&signed.key_id, true, requester).await.map_err(unverified)?;
        match signed.verify(&actor.public_key_pem) {
            Some(verified) => Ok((actor, verified)),
            None => Err((StatusCode::UNAUTHORIZED, "signature")),
        }
    }

    async fn act(&self, inbox_of: Option<Uuid>, signer: &RemoteActor, activity: &Value) -> AppResult<Answer> {
        let object = &activity["object"];
        let undone = as2::type_among(object, &["Block", "Like", "Announce", "Follow"]);
        match as2::type_among(activity, ACTIVITIES) {
            Some("Follow") => self.followed(inbox_of, signer, activity).await,
            Some("Undo") if undone == Some("Block") => self.blocked_by(signer, id_of(&object["object"]), false).await,
            Some("Undo") if matches!(undone, Some("Like" | "Announce")) => self.undone(signer, object).await,
            Some("Undo") if undone == Some("Follow") => self.unfollowed(signer, activity).await,
            // Only an ID: a follow, or a like or boost, of this actor's.
            Some("Undo") if object.is_string() => match self.unfollowed(signer, activity).await? {
                (_, "ignored") => self.undone(signer, object).await,
                answer => Ok(answer),
            },
            Some(kind @ ("Like" | "Announce")) => {
                let Some(note_id) = id_of(object).and_then(|object| self.our_note(object)) else {
                    // A boost of someone else's post: a later step.
                    return Ok((StatusCode::ACCEPTED, "ignored"));
                };
                // Its ID is on the signer's server: nobody can take another's first.
                let activity_id = activity["id"].as_str().unwrap_or_default();
                let on_host = url::Url::parse(activity_id).ok().and_then(|url| authority(&url));
                if on_host.as_deref() != Some(signer.host.as_str()) {
                    return Ok((StatusCode::BAD_REQUEST, "not the signer's activity"));
                }
                let incoming = Incoming {
                    kind: if kind == "Like" { Kind::Like } else { Kind::Announce },
                    activity_id,
                    note_id: Some(note_id),
                    user_id: None,
                    url: "",
                    text: "",
                    warning: None,
                    edited_at: None,
                };
                self.interacted(signer, incoming).await
            }
            Some("Accept") => self.follow_answered(signer, activity, true).await,
            Some("Reject") => self.follow_answered(signer, activity, false).await,
            Some("Block") => self.blocked_by(signer, id_of(object), true).await,
            Some("Create") => self.posted(signer, object, false).await,
            Some("Update") if as2::type_among(object, ACTORS).is_none() => self.posted(signer, object, true).await,
            Some("Delete") if id_of(object) == Some(signer.uri.as_str()) => {
                // The account is gone on its server: so are its follows and posts.
                let mut tx = self.core.db.begin().await?;
                self.timeline().forget_author(&mut tx, &signer.uri).await?;
                self.forget_interactions(&mut tx, std::slice::from_ref(&signer.uri)).await?;
                sqlx::query("DELETE FROM federation_remote_actors WHERE uri = $1")
                    .bind(&signer.uri)
                    .execute(&mut *tx)
                    .await?;
                tx.commit().await?;
                Ok((StatusCode::ACCEPTED, "deleted"))
            }
            Some("Delete") => {
                let Some(uri) = id_of(object) else { return Ok((StatusCode::BAD_REQUEST, "no object")) };
                // Whoever deletes a post deletes only their own.
                let mut tx = self.core.db.begin().await?;
                self.timeline().delete(&mut tx, &signer.uri, uri).await?;
                tx.commit().await?;
                // A reply or mention it was goes too.
                self.post_withdrawn(signer, uri).await?;
                Ok((StatusCode::ACCEPTED, "deleted"))
            }
            _ => Ok((StatusCode::ACCEPTED, "ignored")),
        }
    }

    /// `Create` (or, `edit`, `Update`) of a post: taken when it is the
    /// signer's own, public, not a reply, and someone here follows the signer.
    async fn posted(&self, signer: &RemoteActor, object: &Value, edit: bool) -> AppResult<Answer> {
        if as2::type_among(object, &["Note", "Question"]).is_none() {
            return Ok((StatusCode::ACCEPTED, "ignored"));
        }
        let Some(uri) = object["id"].as_str().filter(|uri| uri.len() <= 2048) else {
            return Ok((StatusCode::BAD_REQUEST, "no object ID"));
        };
        let on_host =
            self.check_remote_url(uri).ok().and_then(|url| authority(&url)).as_deref() == Some(signer.host.as_str());
        let by_signer = ids_of(&object["attributedTo"]).contains(&signer.uri.as_str());
        if !on_host || !by_signer {
            return Ok((StatusCode::BAD_REQUEST, "not the signer's post"));
        }
        // Followers-only and direct posts are not public: nothing of them is
        // taken. One narrowed afterwards (its Update) goes as its Delete
        // would: out of the timelines, and as a reply or mention it no
        // longer counts.
        if !is_public(object) {
            if !edit {
                return Ok((StatusCode::ACCEPTED, "ignored"));
            }
            let mut tx = self.core.db.begin().await?;
            self.timeline().delete(&mut tx, &signer.uri, uri).await?;
            tx.commit().await?;
            self.post_withdrawn(signer, uri).await?;
            return Ok((StatusCode::ACCEPTED, "narrowed"));
        }
        // A reply to a note of ours, mentions of accounts here: told to
        // them; an edit of one is quoted as it reads now.
        if edit {
            let (text, warning) = self.quoted_text(signer, object);
            let post = Quoted { text: &text, warning: warning.as_deref(), edited_at: edited_at(object) };
            self.post_edited(signer, uri, post).await?;
        } else {
            self.replied_or_mentioned(signer, uri, object).await?;
        }
        // Replies are not shown in the timelines (a later step).
        if !object["inReplyTo"].is_null() {
            return Ok((StatusCode::ACCEPTED, "ignored"));
        }
        let followed: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM federation_following WHERE actor_uri = $1 AND state = 'accepted')",
        )
        .bind(&signer.uri)
        .fetch_one(&self.core.db)
        .await?;
        if !followed {
            return Ok((StatusCode::ACCEPTED, "nobody follows"));
        }
        let post = self.post_of(signer, uri, object);
        let mut tx = self.core.db.begin().await?;
        // Only what is really stored counts towards the account's cap: a
        // repeat (one delivery per inbox), or an edit of a post never taken, does not.
        if !self.timeline().store(&mut tx, &post, edit).await? {
            return Ok((StatusCode::ACCEPTED, "ignored"));
        }
        if let Some(cap) = self.over_post_cap(&signer.uri).await? {
            tx.rollback().await?;
            // Taken as delivered, so its server does not send it again.
            self.dropped(&signer.uri, cap);
            return Ok((StatusCode::ACCEPTED, "dropped"));
        }
        tx.commit().await?;
        Ok((StatusCode::ACCEPTED, "taken"))
    }

    /// The interactions a public post is: a reply to a note of ours (its
    /// author hears of it), mentions of accounts here (at most
    /// [`MAX_MENTIONS`], each once, the replied-to author not twice).
    async fn replied_or_mentioned(&self, signer: &RemoteActor, uri: &str, object: &Value) -> AppResult<()> {
        let (text, warning) = self.quoted_text(signer, object);
        let edited_at = edited_at(object);
        let url = self.original_url(signer, uri, object);
        let reply_to = id_of(&object["inReplyTo"]).and_then(|parent| self.our_note(parent));
        let mut told = Vec::new();
        if let Some(note_id) = reply_to {
            let incoming = Incoming {
                kind: Kind::Reply,
                activity_id: uri,
                note_id: Some(note_id),
                user_id: None,
                url: &url,
                text: &text,
                warning: warning.as_deref(),
                edited_at,
            };
            self.interacted(signer, incoming).await?;
            let author: Option<Uuid> = sqlx::query_scalar("SELECT author_id FROM federation_notes WHERE note_id = $1")
                .bind(note_id)
                .fetch_optional(&self.core.db)
                .await?;
            told.extend(author);
        }
        let mentioned: Vec<Uuid> = as2::values(&object["tag"])
            .into_iter()
            .filter(|tag| as2::has_type(tag, "Mention"))
            .filter_map(|tag| id_of(tag).and_then(|href| self.urls.actor_id(href)))
            // A post naming thousands of made-up accounts here costs a few lookups, not thousands.
            .take(MENTIONS_READ)
            .collect();
        let mut mentions = 0;
        for actor_id in mentioned {
            if mentions == MAX_MENTIONS {
                break;
            }
            let Some(user_id) = self.account_of_actor(actor_id).await? else { continue };
            if told.contains(&user_id) {
                continue;
            }
            told.push(user_id);
            mentions += 1;
            let incoming = Incoming {
                kind: Kind::Mention,
                activity_id: uri,
                note_id: None,
                user_id: Some(user_id),
                url: &url,
                text: &text,
                warning: warning.as_deref(),
                edited_at,
            };
            self.interacted(signer, incoming).await?;
        }
        Ok(())
    }

    /// A reply or mention's text, plain (what muted words are matched against
    /// and what notifications quote), and its content warning.
    fn quoted_text(&self, signer: &RemoteActor, object: &Value) -> (String, Option<String>) {
        let text = html::read_post(as2::text(object, "content").map_or("", |(text, _)| text), &signer.host).plain;
        (text, content_warning(object))
    }

    /// Records a post or interaction over an account's cap.
    pub(crate) fn dropped(&self, actor_uri: &str, cap: &'static str) {
        self.dropped_posts.add(1, &[opentelemetry::KeyValue::new("cap", cap)]);
        tracing::info!(actor = %actor_uri, cap, "federation: post over the account's cap dropped");
    }

    /// Which cap a post of `actor_uri` is over, if any: posts per minute or
    /// per day of that one account, apart from its server's inbox share.
    pub(crate) async fn over_post_cap(&self, actor_uri: &str) -> AppResult<Option<&'static str>> {
        for (cap, max, window) in [
            ("minute", self.cfg.posts_per_actor_per_minute, Duration::from_secs(60)),
            ("day", self.cfg.posts_per_actor_per_day, Duration::from_secs(24 * 3600)),
        ] {
            match self.core.cache.rate_limit(&format!("federation:posts:{cap}:{actor_uri}"), max, window).await {
                Ok(()) => {}
                Err(e) if e.reason == "RATE_LIMITED" => return Ok(Some(cap)),
                Err(e) => return Err(e),
            }
        }
        Ok(None)
    }

    /// Where a post can be read on its author's server: its `url` when that
    /// is there (a page elsewhere is not it), its ID otherwise.
    fn original_url(&self, signer: &RemoteActor, uri: &str, object: &Value) -> String {
        as2::urls(object)
            .into_iter()
            .filter_map(|url| self.check_remote_url(url).ok())
            .find(|url| authority(url).as_deref() == Some(signer.host.as_str()))
            .map(|url| url.to_string())
            .unwrap_or_else(|| uri.to_owned())
    }

    /// A post as the following timelines show it.
    fn post_of(&self, signer: &RemoteActor, uri: &str, object: &Value) -> RemotePost {
        let now = chrono::Utc::now();
        // Mastodon puts the content warning's line in `summary`.
        let content_warning = content_warning(object);
        // Its own custom emoji (its `tag`), drawn where the text names them.
        let emojis =
            remote::emojis_of(&object["tag"], |url| self.check_remote_url(url).ok().map(|url| url.to_string()));
        let text = html::emojify(
            html::read_post(as2::text(object, "content").map_or("", |(text, _)| text), &signer.host),
            &emojis,
        );
        let url = self.original_url(signer, uri, object);
        let language = as2::language(object, "content")
            .map(|language| language.split('-').next().unwrap_or_default().to_ascii_lowercase())
            .filter(|language| language.len() == 2 && language.chars().all(|c| c.is_ascii_lowercase()))
            .unwrap_or_default();
        let (images, has_media) =
            images_of(&object["attachment"], |url| self.check_remote_url(url).ok().map(|url| url.to_string()));
        RemotePost {
            author: signer.author(),
            uri: uri.to_owned(),
            url,
            paragraphs: text.paragraphs,
            text: text.plain,
            content_warning,
            language,
            has_media,
            images,
            // A server's clock is not ours: never in the future.
            published_at: time_of(&object["published"]).map_or(now, |time| time.min(now)),
            edited_at: edited_at(object),
        }
    }

    async fn followed(&self, inbox_of: Option<Uuid>, signer: &RemoteActor, activity: &Value) -> AppResult<Answer> {
        let follow_id = activity["id"].as_str().filter(|id| !id.is_empty() && id.len() <= 2048);
        let target = id_of(&activity["object"]).and_then(|object| self.urls.actor_id(object));
        let (Some(follow_id), Some(actor_id)) = (follow_id, target) else {
            return Ok((StatusCode::BAD_REQUEST, "not a follow of an account here"));
        };
        if inbox_of.is_some_and(|inbox| inbox != actor_id) {
            return Ok((StatusCode::BAD_REQUEST, "not this inbox's account"));
        }
        // An account that does not federate does not exist out there.
        let Some(account) = self.federating_actor(actor_id).await? else {
            return Ok((StatusCode::NOT_FOUND, "no such account"));
        };
        let user_id = account.id;
        // A limited server's accounts follow nobody new here.
        let limited = self.policy_of(&signer.host).await?.refuses_follows();
        let mut tx = self.core.db.begin().await?;
        // Follows of one account are counted and stored one at a time.
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('federation-followers:' || $1::text, 0))")
            .bind(user_id)
            .execute(&mut *tx)
            .await?;
        // Blocked either way: no follow.
        let blocked: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM federation_blocked_actors WHERE user_id = $1 AND actor_uri = $2)
                 OR EXISTS (SELECT 1 FROM federation_blocked_by WHERE user_id = $1 AND actor_uri = $2)",
        )
        .bind(user_id)
        .bind(&signer.uri)
        .fetch_one(&mut *tx)
        .await?;
        let (followers, already): (i64, bool) = sqlx::query_as(
            "SELECT count(*), bool_or(actor_uri = $2) IS TRUE FROM federation_followers WHERE user_id = $1",
        )
        .bind(user_id)
        .bind(&signer.uri)
        .fetch_one(&mut *tx)
        .await?;
        let accepted = !blocked && !limited && (already || followers < self.cfg.max_followers);
        if accepted {
            sqlx::query(
                "INSERT INTO federation_followers (user_id, actor_uri, follow_id) VALUES ($1, $2, $3)
                 ON CONFLICT (user_id, actor_uri) DO UPDATE SET follow_id = EXCLUDED.follow_id",
            )
            .bind(user_id)
            .bind(&signer.uri)
            .bind(follow_id)
            .execute(&mut *tx)
            .await?;
        }
        let kind = if accepted { "Accept" } else { "Reject" };
        let answer = documents::answer(&self.urls, kind, actor_id, follow_id, &signer.uri, new_id());
        let queued = delivery::queue(
            &mut tx,
            &Outgoing { user_id, kind: if accepted { "accept" } else { "reject" }, activity: &answer, note: None },
            std::slice::from_ref(&signer.inbox),
        )
        .await?;
        tx.commit().await?;
        self.dispatch(&queued).await;
        Ok((StatusCode::ACCEPTED, if accepted { "accepted" } else { "rejected" }))
    }

    async fn unfollowed(&self, signer: &RemoteActor, activity: &Value) -> AppResult<Answer> {
        let object = &activity["object"];
        let done = match object.as_str() {
            // Only the Follow's ID: it must be one this actor sent.
            Some(follow_id) => {
                sqlx::query("DELETE FROM federation_followers WHERE actor_uri = $1 AND follow_id = $2")
                    .bind(&signer.uri)
                    .bind(follow_id)
                    .execute(&self.core.db)
                    .await?
            }
            None => {
                if object["actor"].as_str().is_some_and(|actor| actor != signer.uri) {
                    return Ok((StatusCode::BAD_REQUEST, "someone else's follow"));
                }
                let actor_id = id_of(&object["object"]).and_then(|target| self.urls.actor_id(target));
                let Some(user_id) = (match actor_id {
                    Some(actor_id) => self.account_of_actor(actor_id).await?,
                    None => None,
                }) else {
                    return Ok((StatusCode::ACCEPTED, "ignored"));
                };
                sqlx::query("DELETE FROM federation_followers WHERE user_id = $1 AND actor_uri = $2")
                    .bind(user_id)
                    .bind(&signer.uri)
                    .execute(&self.core.db)
                    .await?
            }
        };
        Ok((StatusCode::ACCEPTED, if done.rows_affected() > 0 { "unfollowed" } else { "ignored" }))
    }

    /// Removes a follower (`block`: for good) and tells their server.
    pub(crate) async fn remove_follower(&self, user_id: Uuid, follower_id: Uuid, block: bool) -> AppResult<()> {
        let mut tx = self.core.db.begin().await?;
        let actor_id: Option<Uuid> = sqlx::query_scalar("SELECT actor_id FROM federation_accounts WHERE user_id = $1")
            .bind(user_id)
            .fetch_optional(&mut *tx)
            .await?;
        let removed: Option<(String, String)> = sqlx::query_as(
            "DELETE FROM federation_followers WHERE id = $1 AND user_id = $2 RETURNING actor_uri, follow_id",
        )
        .bind(follower_id)
        .bind(user_id)
        .fetch_optional(&mut *tx)
        .await?;
        let (actor_uri, follow_id) = removed.or_not_found("FOLLOWER_NOT_FOUND", "no such follower")?;
        // Followers exist only for accounts that have an actor.
        let actor_id = actor_id.or_not_found("FOLLOWER_NOT_FOUND", "no such follower")?;
        let mut queued = Vec::new();
        if block {
            sqlx::query(
                "INSERT INTO federation_blocked_actors (user_id, actor_uri) VALUES ($1, $2) ON CONFLICT DO NOTHING",
            )
            .bind(user_id)
            .bind(&actor_uri)
            .execute(&mut *tx)
            .await?;
            // A block goes both ways: following them ends too.
            queued.extend(self.end_follow(&mut tx, user_id, actor_id, &actor_uri).await?);
        }
        let inbox: Option<String> = sqlx::query_scalar("SELECT inbox FROM federation_remote_actors WHERE uri = $1")
            .bind(&actor_uri)
            .fetch_optional(&mut *tx)
            .await?;
        let reject = documents::answer(&self.urls, "Reject", actor_id, &follow_id, &actor_uri, new_id());
        queued.extend(
            delivery::queue(
                &mut tx,
                &Outgoing { user_id, kind: "reject", activity: &reject, note: None },
                &inbox.into_iter().collect::<Vec<_>>(),
            )
            .await?,
        );
        tx.commit().await?;
        self.dispatch(&queued).await;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn https(url: &str) -> Option<String> {
        url.starts_with("https://").then(|| url.to_owned())
    }

    #[test]
    fn pictures_are_taken_by_media_type_and_the_rest_stays_a_link() {
        let picture = |n: usize| json!({ "type": "Document", "mediaType": "image/webp", "url": format!("https://m.example/{n}.webp") });
        let (images, rest) = images_of(&json!([picture(1), picture(2), picture(3), picture(4)]), https);
        assert_eq!(images.len(), 4);
        assert!(!rest);
        let (images, rest) = images_of(&json!([picture(1), picture(2), picture(3), picture(4), picture(5)]), https);
        assert_eq!((images.len(), rest), (4, true), "a fifth picture is left to its server");

        let (images, rest) = images_of(
            &json!([
                { "type": "Document", "mediaType": "video/mp4", "url": "https://m.example/v.mp4" },
                { "type": "Audio", "url": "https://m.example/a.ogg" },
            ]),
            https,
        );
        assert!(images.is_empty() && rest);
    }

    #[test]
    fn picture_forms_of_other_servers_are_read() {
        // One object, a link object, a list of links, a type without a media type.
        let (images, _) = images_of(&json!({ "type": "Image", "url": { "href": "https://m.example/a.png" } }), https);
        assert_eq!(images[0].url, "https://m.example/a.png");
        let (images, _) = images_of(
            &json!([{ "mediaType": "image/png", "url": [{ "type": "Link", "href": "https://m.example/b.png" }] }]),
            https,
        );
        assert_eq!(images[0].url, "https://m.example/b.png");
        // A URL the check refuses is not a picture.
        let (images, rest) = images_of(&json!([{ "type": "Image", "url": "http://10.0.0.1/c.png" }]), https);
        assert!(images.is_empty() && rest);
        assert_eq!(images_of(&Value::Null, https), (Vec::new(), false));
        // An attachment by IRI alone stays on its server.
        assert_eq!(images_of(&json!("https://m.example/x"), https), (Vec::new(), true));
        // A description written as a language map reads the same.
        let (images, _) = images_of(
            &json!([{ "type": "Image", "url": "https://m.example/f.png", "nameMap": { "ja": "海" } }]),
            https,
        );
        assert_eq!(images[0].alt, "海");
    }

    #[test]
    fn descriptions_and_sizes_are_kept_safe() {
        let (images, _) = images_of(
            &json!([{
                "mediaType": "image/jpeg",
                "url": "https://m.example/d.jpg",
                "name": "海の\u{202E}写真\u{0007}\n  です",
                "width": 1600,
                "height": 99_999_999,
            }]),
            https,
        );
        assert_eq!(images[0].alt, "海の写真 です");
        assert_eq!((images[0].width, images[0].height), (1600, 0), "an impossible side is unknown");
        let long = "あ".repeat(MAX_ALT_CHARS + 10);
        let (images, _) =
            images_of(&json!([{ "type": "Image", "url": "https://m.example/e.png", "name": long }]), https);
        assert_eq!(images[0].alt.chars().count(), MAX_ALT_CHARS);
    }
}
