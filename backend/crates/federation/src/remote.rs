//! Other servers: fetching their documents and keeping what their actors
//! said (`federation_remote_actors`).
//!
//! Every URL here comes from another server, so every request goes through
//! the egress guard (`tokuly_core::egress`): `https` only, default ports,
//! never a redirect, never a proxy, and never an address outside the public
//! internet — checked on the URL, on what the name resolves to when the
//! connection is made, and on the peer that answered. Requests are signed
//! with the server's own key, answers are read up to [`MAX_DOCUMENT_BYTES`],
//! and one host is asked at most [`FETCHES_PER_HOST_PER_MINUTE`] times a
//! minute on behalf of one requester (the address whose request made the
//! fetch necessary, an IPv6 /64 counting as one): nobody can use up the
//! share of the host's own server. Over all requesters one host is asked
//! at most [`FETCHES_PER_HOST_TOTAL`] times a minute, so no sender with
//! many addresses can make this server hammer a third one.
use std::{net::IpAddr, time::Duration};

use axum::http::Method;
use icu_properties::{
    CodePointSetData,
    props::{DefaultIgnorableCodePoint, VariationSelector},
};
use serde_json::Value;
use tokuly_core::{egress, prelude::*, proxies};
use unicode_properties::{GeneralCategory, UnicodeEmoji, UnicodeGeneralCategory};
use unicode_segmentation::UnicodeSegmentation;

use axum::http::uri::PathAndQuery;
use webfinger_rs::{WebFingerRequest, WebFingerResponse};

use crate::{Federation, RemoteEmoji, as2, documents, html, keys, signatures};

/// The most read of another server's answer.
const MAX_DOCUMENT_BYTES: usize = 256 * 1024;
const FETCHES_PER_HOST_PER_MINUTE: u32 = 60;
const FETCHES_PER_HOST_TOTAL: u32 = 600;
/// Longest profile text kept from another server.
const MAX_SUMMARY_CHARS: usize = 500;
/// Profile fields kept of an actor, and the longest name and value.
const MAX_FIELDS: usize = 16;
const MAX_FIELD_NAME_CHARS: usize = 100;
const MAX_FIELD_VALUE_CHARS: usize = 500;
/// Custom emoji kept of one actor or post.
pub(crate) const MAX_EMOJIS: usize = 64;
/// The longest shortcode taken.
const MAX_SHORTCODE_CHARS: usize = 64;
/// What WebFinger requests ask for.
const JRD: &str = "application/jrd+json, application/json";
/// A cached actor is used for this long before it is fetched again.
const ACTOR_FRESH_FOR: chrono::Duration = chrono::Duration::days(1);
/// Longest username and display name kept from another server.
const MAX_USERNAME_CHARS: usize = 64;
const MAX_DISPLAY_NAME_CHARS: usize = 100;
const MAX_URL_BYTES: usize = 2048;

/// Why another server's document could not be had.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchError {
    /// The egress guard refused the URL or where it led.
    Refused(String),
    /// Too many fetches from that host just now.
    Limited,
    /// No usable answer (network, status, size, not JSON).
    Failed(String),
    /// An answer, but not the document it should be.
    Invalid(&'static str),
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused(why) => write!(f, "refused: {why}"),
            Self::Limited => write!(f, "too many requests to that host"),
            Self::Failed(why) => write!(f, "fetch failed: {why}"),
            Self::Invalid(why) => write!(f, "invalid document: {why}"),
        }
    }
}

/// An account on another server, as its actor document said.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct RemoteActor {
    /// What reports name it by (`federation_remote_actors.id`).
    pub id: Uuid,
    pub uri: String,
    pub host: String,
    pub inbox: String,
    pub shared_inbox: Option<String>,
    pub key_id: String,
    pub public_key_pem: String,
    pub username: String,
    pub display_name: String,
    pub profile_url: String,
    /// Its profile text, plain.
    pub summary: String,
    /// `Service` or `Application`: automated.
    pub bot: bool,
    /// Its avatar's address (any host, checked as every URL from outside);
    /// empty for none. Clients get it only through the image proxy.
    pub avatar_url: String,
    /// Its header image's address, the same way.
    pub header_url: String,
    /// Its profile fields (`PropertyValue`), plain.
    pub fields: sqlx::types::Json<Vec<ProfileField>>,
    /// The custom emoji its name, profile text and fields use.
    pub emojis: sqlx::types::Json<Vec<RemoteEmoji>>,
    pub fetched_at: Time,
}

/// One profile field of an account elsewhere (Mastodon's `PropertyValue`):
/// its name and value as plain text.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProfileField {
    pub name: String,
    pub value: String,
}

pub(crate) const ACTOR_COLUMNS: &str = "id, uri, host, inbox, shared_inbox, key_id, public_key_pem, username, display_name, \
     profile_url, summary, bot, avatar_url, header_url, fields, emojis, fetched_at";

/// [`ACTOR_COLUMNS`] of the table aliased `alias`.
pub(crate) fn prefixed_actor_columns(alias: &str) -> String {
    ACTOR_COLUMNS.split(',').map(|column| format!("{alias}.{}", column.trim())).collect::<Vec<_>>().join(", ")
}

impl RemoteActor {
    /// Where deliveries for this account go: its server's shared inbox if it has one.
    pub fn delivery_inbox(&self) -> &str {
        self.shared_inbox.as_deref().unwrap_or(&self.inbox)
    }

    /// `@name@host`.
    pub fn address(&self) -> String {
        format!("@{}@{}", self.username, self.host)
    }

    /// How its posts are shown.
    pub fn author(&self) -> crate::RemoteAuthor {
        crate::RemoteAuthor {
            actor_uri: self.uri.clone(),
            address: self.address(),
            display_name: self.display_name.clone(),
            profile_url: self.profile_url.clone(),
            avatar_url: self.avatar_url.clone(),
            emojis: self.emojis.0.clone(),
        }
    }
}

/// The custom emoji a `tag` names (`Emoji`, Mastodon's and Misskey's): a
/// shortcode of letters, digits, `_`, `+` and `-` and a picture at a URL
/// `checked` accepts; at most [`MAX_EMOJIS`], each name once.
pub(crate) fn emojis_of(tag: &Value, checked: impl Fn(&str) -> Option<String>) -> Vec<RemoteEmoji> {
    let mut emojis: Vec<RemoteEmoji> = Vec::new();
    for item in as2::values(tag).into_iter().filter(|item| as2::has_type(item, "Emoji")) {
        let Some((name, _)) = as2::text(item, "name") else { continue };
        let name = name.trim().trim_matches(':');
        let shortcode = !name.is_empty()
            && name.len() <= MAX_SHORTCODE_CHARS
            && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '-'));
        let icon = as2::values(&item["icon"]).into_iter().next();
        let url = icon.and_then(|icon| icon.as_str().or_else(|| as2::urls(icon).first().copied())).and_then(&checked);
        if let (true, Some(url)) = (shortcode, url)
            && !emojis.iter().any(|emoji| emoji.name == name)
        {
            emojis.push(RemoteEmoji { name: name.to_owned(), url });
            if emojis.len() == MAX_EMOJIS {
                break;
            }
        }
    }
    emojis
}

/// Who a fetch is counted against: an IPv4 address, or the /64 of an IPv6 one.
fn requester_key(requester: Option<&str>) -> String {
    match requester.and_then(|text| text.parse::<IpAddr>().ok()).map(proxies::subscriber_of) {
        Some(address @ IpAddr::V4(_)) => address.to_string(),
        Some(network) => format!("{network}/64"),
        None => requester.unwrap_or("-").to_owned(),
    }
}

/// An address as people write it (`@name@host`, the first `@` optional):
/// the name and the host, lowercase. `None` for anything else.
pub fn parse_address(address: &str) -> Option<(String, String)> {
    let (name, host) = address.trim().strip_prefix('@').unwrap_or(address.trim()).split_once('@')?;
    let name = clean_username(&Value::from(name))?;
    let host = host.to_ascii_lowercase();
    let valid_host = !host.is_empty()
        && host.len() <= 253
        && host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']'))
        && url::Url::parse(&format!("https://{host}/"))
            .is_ok_and(|url| authority(&url).as_deref() == Some(host.as_str()));
    valid_host.then_some((name, host))
}

/// The host of a URL, with its port when it has one (`host[:port]`).
pub fn authority(url: &url::Url) -> Option<String> {
    let host = url.host_str()?.to_ascii_lowercase();
    Some(match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host,
    })
}

/// A username as addresses show it (`@name@host`): ASCII letters, digits,
/// `_`, `.` and `-` only, at most [`MAX_USERNAME_CHARS`]. `None` for anything
/// else: no space, `@`, look-alike or direction mark can make an address
/// read as another one.
pub fn clean_username(value: &Value) -> Option<String> {
    let name = value.as_str()?;
    let fits = !name.is_empty()
        && name.chars().count() <= MAX_USERNAME_CHARS
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'));
    fits.then(|| name.to_owned())
}

/// Characters that change how the text around them reads without showing
/// themselves: format characters (direction overrides and isolates,
/// zero-width spaces, tags; the joiner emoji are made of stays), private
/// use and unassigned code points. Never kept from another server.
fn is_invisible(c: char) -> bool {
    // The joiner and the variation selectors are part of emoji.
    let emoji_glue = c == '\u{200D}' || CodePointSetData::new::<VariationSelector>().contains(c);
    let hidden = matches!(
        c.general_category(),
        GeneralCategory::Format | GeneralCategory::PrivateUse | GeneralCategory::Unassigned
    )
        // Shown as nothing whatever their category (the Hangul fillers are
        // letters, the combining grapheme joiner a mark).
        || CodePointSetData::new::<DefaultIgnorableCodePoint>().contains(c);
    hidden && !emoji_glue
}

/// Marks that sit on the character before them (General_Category Mn and Me,
/// in every script), of which a run longer than [`MAX_MARKS`] stacks into
/// text that covers its neighbours.
fn is_combining(c: char) -> bool {
    matches!(c.general_category(), GeneralCategory::NonspacingMark | GeneralCategory::EnclosingMark)
}
const MAX_MARKS: usize = 2;

/// What emoji sequences are made of: emoji and their components (the
/// joiner, variation selectors, skin tones, keycaps, flags).
fn is_emoji_part(c: char) -> bool {
    c.is_emoji_char_or_emoji_component()
}

/// The most characters one shown character (a grapheme) may be made of:
/// an emoji sequence (a family, a flag) more, anything else — a letter with
/// its marks, in any script — fewer, so no stack of marks covers the line.
const MAX_EMOJI_CHARS: usize = 10;
const MAX_GRAPHEME_CHARS: usize = 4;

/// The grapheme, cut to what one shown character may be made of.
fn capped(grapheme: &str) -> &str {
    let max = if grapheme.chars().all(is_emoji_part) { MAX_EMOJI_CHARS } else { MAX_GRAPHEME_CHARS };
    match grapheme.char_indices().nth(max) {
        Some((end, _)) => &grapheme[..end],
        None => grapheme,
    }
}

/// A display name safe to show next to ours (see [`clean_text`]), at most
/// [`MAX_DISPLAY_NAME_CHARS`].
pub fn clean_display_name(value: &Value) -> String {
    clean_text(value.as_str().unwrap_or_default(), MAX_DISPLAY_NAME_CHARS)
}

/// Another server's plain text as one line safe to show next to ours:
/// control and invisible characters (direction overrides included) dropped,
/// combining marks at most [`MAX_MARKS`] in a row and every shown character
/// made of a few characters at most (any script), every run of whitespace
/// one space, at most `max` characters. Text with nothing to see (only
/// joiners and marks) is empty.
pub fn clean_text(text: &str, max: usize) -> String {
    let mut out = String::new();
    let mut marks = 0;
    let mut space = false;
    for c in text.chars() {
        if c.is_whitespace() || matches!(c, '\u{2028}' | '\u{2029}') {
            space = !out.is_empty();
            continue;
        }
        if c.is_control() || is_invisible(c) {
            continue;
        }
        if is_combining(c) {
            marks += 1;
            if marks > MAX_MARKS {
                continue;
            }
        } else {
            marks = 0;
        }
        if space {
            out.push(' ');
            space = false;
        }
        out.push(c);
    }
    let out: String = out.graphemes(true).map(capped).collect::<String>().chars().take(max).collect();
    let visible = out.chars().any(|c| !c.is_whitespace() && c != '\u{200D}' && !is_combining(c));
    if visible { out } else { String::new() }
}

impl Federation {
    /// Checks a URL another server gave before anything is sent to it:
    /// well formed, `https` (or `http` to loopback in development), no
    /// credentials, an address the egress guard allows, and not this server.
    pub fn check_remote_url(&self, text: &str) -> Result<url::Url, FetchError> {
        if text.len() > MAX_URL_BYTES {
            return Err(FetchError::Invalid("URL too long"));
        }
        let mut url = url::Url::parse(text).map_err(|_| FetchError::Invalid("not a URL"))?;
        url.set_fragment(None);
        if url.scheme() != "https" && !(self.cfg.allow_loopback && url.scheme() == "http") {
            return Err(FetchError::Refused("only https URLs are used".into()));
        }
        egress::check_url(&url, self.cfg.policy()).map_err(|refusal| FetchError::Refused(refusal.to_string()))?;
        if authority(&url).as_deref() == Some(self.urls.host()) {
            return Err(FetchError::Refused("that is this server".into()));
        }
        Ok(url)
    }

    /// Refuses a URL of a suspended server: nothing is asked of it, and
    /// what is known of its accounts is not used.
    async fn not_suspended(&self, url: &url::Url) -> Result<(), FetchError> {
        let host = authority(url).ok_or(FetchError::Invalid("no host"))?;
        match self.policy_of(&host).await.map_err(|e| FetchError::Failed(e.to_string()))? {
            crate::instances::Policy::Suspend => Err(FetchError::Refused("the server is suspended".into())),
            _ => Ok(()),
        }
    }

    /// GETs an ActivityPub document of another server, signed with the
    /// server's key. `requester` is the address whose request needs it
    /// (`None`: this server).
    pub async fn fetch_document(&self, text: &str, requester: Option<&str>) -> Result<Value, FetchError> {
        self.fetch_json(text, documents::ACCEPT, requester).await
    }

    async fn fetch_json(&self, text: &str, accept: &'static str, requester: Option<&str>) -> Result<Value, FetchError> {
        let url = self.check_remote_url(text)?;
        let host = authority(&url).ok_or(FetchError::Invalid("no host"))?;
        self.not_suspended(&url).await?;
        for (key, limit) in [
            (format!("federation:fetch:{host}:{}", requester_key(requester)), FETCHES_PER_HOST_PER_MINUTE),
            (format!("federation:fetch:{host}"), FETCHES_PER_HOST_TOTAL),
        ] {
            self.core.cache.rate_limit(&key, limit, Duration::from_secs(60)).await.map_err(|_| FetchError::Limited)?;
        }
        let key = self.instance_key().await.map_err(|e| FetchError::Failed(e.to_string()))?;
        let headers = signatures::sign_request(
            &key,
            &self.urls.instance_key_id(),
            &Method::GET,
            &url,
            None,
            accept,
            chrono::Utc::now(),
        )
        .map_err(|e| FetchError::Failed(e.to_string()))?;
        let mut request = self.http.get(url.clone()).header("accept", accept);
        for (name, value) in headers.into_iter().filter(|(name, _)| *name != "host") {
            request = request.header(name, value);
        }
        let mut response = request.send().await.map_err(|e| match egress::refusal_of(&e) {
            Some(refusal) => FetchError::Refused(refusal.to_string()),
            None if e.is_timeout() => FetchError::Failed("timeout".into()),
            None => FetchError::Failed("request failed".into()),
        })?;
        egress::check_peer(&response, self.cfg.policy()).map_err(|refusal| FetchError::Refused(refusal.to_string()))?;
        if !response.status().is_success() {
            return Err(FetchError::Failed(format!("HTTP {}", response.status().as_u16())));
        }
        let body = egress::read_capped(&mut response, MAX_DOCUMENT_BYTES)
            .await
            .map_err(|_| FetchError::Failed("unreadable answer".into()))?;
        if body.len() >= MAX_DOCUMENT_BYTES {
            return Err(FetchError::Failed("answer too large".into()));
        }
        serde_json::from_slice(&body).map_err(|_| FetchError::Invalid("not JSON"))
    }

    /// The actor whose key `key_id` names: from the cache while it is
    /// fresh (unless `refresh`), fetched otherwise.
    pub async fn actor_for_key(
        &self,
        key_id: &str,
        refresh: bool,
        requester: Option<&str>,
    ) -> Result<RemoteActor, FetchError> {
        if !refresh {
            let cached: Option<RemoteActor> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
                "SELECT {ACTOR_COLUMNS} FROM federation_remote_actors WHERE key_id = $1 AND fetched_at > $2 ORDER BY fetched_at DESC LIMIT 1"
            )))
            .bind(key_id)
            .bind(chrono::Utc::now() - ACTOR_FRESH_FOR)
            .fetch_optional(&self.core.db)
            .await
            .map_err(|e| FetchError::Failed(e.to_string()))?;
            if let Some(actor) = cached {
                return Ok(actor);
            }
        }
        self.fetch_actor_by_key(key_id, requester).await
    }

    /// Fetches the actor that owns `key_id` and stores it. The key's URL
    /// leads to the actor itself (Mastodon, Misskey: `<actor>#main-key`) or
    /// to a key document naming its owner; either way the actor must list
    /// that key with itself as owner, live on the key's host, and each
    /// document must be the one its URL names.
    async fn fetch_actor_by_key(&self, key_id: &str, requester: Option<&str>) -> Result<RemoteActor, FetchError> {
        let key_url = self.check_remote_url(key_id)?;
        let host = authority(&key_url).ok_or(FetchError::Invalid("no host"))?;
        let document = self.fetch_document(key_url.as_str(), requester).await?;
        let same = |value: &Value, url: &str| value["id"].as_str().is_some_and(|id| id == url);
        let actor = if document.get("inbox").is_some() {
            if !same(&document, key_url.as_str()) {
                return Err(FetchError::Invalid("the actor is not the one its URL names"));
            }
            document
        } else {
            let owner = document["owner"].as_str().ok_or(FetchError::Invalid("the key names no owner"))?.to_owned();
            let owner_url = self.check_remote_url(&owner)?;
            if authority(&owner_url).as_deref() != Some(host.as_str()) {
                return Err(FetchError::Invalid("the key's owner lives elsewhere"));
            }
            let actor = self.fetch_document(owner_url.as_str(), requester).await?;
            if !same(&actor, &owner) {
                return Err(FetchError::Invalid("the actor is not the one its URL names"));
            }
            actor
        };
        let remote = self.actor_from_document(&actor, &host, Some(key_id))?;
        let id = self.store_actor(&remote).await.map_err(|e| FetchError::Failed(e.to_string()))?;
        Ok(RemoteActor { id, ..remote })
    }

    /// The account whose actor is `uri`: from the cache while it is fresh,
    /// fetched otherwise (the document must be the one its URL names).
    pub async fn actor_at(&self, uri: &str, requester: Option<&str>) -> Result<RemoteActor, FetchError> {
        let url = self.check_remote_url(uri)?;
        self.not_suspended(&url).await?;
        // An account a moderator suspended is neither looked up nor followed.
        if self.actor_suspended(url.as_str()).await.map_err(|e| FetchError::Failed(e.to_string()))? {
            return Err(FetchError::Refused("the account is suspended".into()));
        }
        let cached: Option<RemoteActor> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {ACTOR_COLUMNS} FROM federation_remote_actors WHERE uri = $1 AND fetched_at > $2"
        )))
        .bind(url.as_str())
        .bind(chrono::Utc::now() - ACTOR_FRESH_FOR)
        .fetch_optional(&self.core.db)
        .await
        .map_err(|e| FetchError::Failed(e.to_string()))?;
        if let Some(actor) = cached {
            return Ok(actor);
        }
        let host = authority(&url).ok_or(FetchError::Invalid("no host"))?;
        let document = self.fetch_document(url.as_str(), requester).await?;
        if document["id"].as_str() != Some(url.as_str()) {
            return Err(FetchError::Invalid("the actor is not the one its URL names"));
        }
        let remote = self.actor_from_document(&document, &host, None)?;
        let id = self.store_actor(&remote).await.map_err(|e| FetchError::Failed(e.to_string()))?;
        Ok(RemoteActor { id, ..remote })
    }

    /// The actor of the account `@name@host`, found through WebFinger on its
    /// host. The actor may live on another host than the address names
    /// (servers that serve WebFinger on their web domain).
    pub async fn actor_by_address(
        &self,
        name: &str,
        host: &str,
        requester: Option<&str>,
    ) -> Result<RemoteActor, FetchError> {
        // `http` only for loopback in development, as every URL here.
        let loopback = host.starts_with("127.") || host.starts_with("localhost") || host.starts_with("[::1]");
        let scheme = if self.cfg.allow_loopback && loopback { "http" } else { "https" };
        let query = WebFingerRequest::builder(format!("acct:{name}@{host}"))
            .map_err(|_| FetchError::Invalid("not an address"))?
            .host(host)
            .build();
        let path = PathAndQuery::try_from(&query).map_err(|_| FetchError::Invalid("not an address"))?;
        let finger = self.fetch_json(&format!("{scheme}://{host}{path}"), JRD, requester).await?;
        let finger = jrd(finger, query.resource.as_str()).ok_or(FetchError::Invalid("not a WebFinger answer"))?;
        let actor = finger
            .links
            .iter()
            .find(|link| {
                link.rel.as_ref() == "self"
                    && link.r#type.as_deref().is_some_and(|kind| {
                        kind.starts_with("application/activity+json") || kind.starts_with("application/ld+json")
                    })
            })
            .and_then(|link| link.href.as_ref())
            .ok_or(FetchError::Invalid("WebFinger names no actor"))?
            .to_string();
        self.actor_at(&actor, requester).await
    }

    /// What an actor document of `host` says, checked: a key (`key_id`, or
    /// its own), inboxes on its host, a username an address can hold.
    fn actor_from_document(&self, actor: &Value, host: &str, key_id: Option<&str>) -> Result<RemoteActor, FetchError> {
        as2::check(actor).map_err(|e| FetchError::Invalid(e.0))?;
        let uri = actor["id"].as_str().unwrap_or_default().to_owned();
        let keys: Vec<&Value> = match &actor["publicKey"] {
            Value::Array(keys) => keys.iter().collect(),
            key @ Value::Object(_) => vec![key],
            _ => Vec::new(),
        };
        let key = keys
            .into_iter()
            .find(|key| match key_id {
                Some(key_id) => key["id"].as_str() == Some(key_id),
                None => key["owner"].as_str().is_none_or(|owner| owner == uri) && key["id"].is_string(),
            })
            .ok_or(FetchError::Invalid("the actor does not list that key"))?;
        if key["owner"].as_str().is_some_and(|owner| owner != uri) {
            return Err(FetchError::Invalid("the key belongs to someone else"));
        }
        let key_id = key["id"].as_str().unwrap_or_default();
        let key_host = url::Url::parse(key_id).ok().and_then(|url| authority(&url));
        if key_host.as_deref() != Some(host) {
            return Err(FetchError::Invalid("the key lives elsewhere"));
        }
        let pem = key["publicKeyPem"].as_str().unwrap_or_default();
        if !keys::is_usable_public_key(pem) {
            return Err(FetchError::Invalid("the key is not a usable RSA key"));
        }
        let on_host = |field: &Value| -> Result<Option<String>, FetchError> {
            let Some(text) = field.as_str() else { return Ok(None) };
            let url = self.check_remote_url(text)?;
            if authority(&url).as_deref() != Some(host) {
                return Err(FetchError::Invalid("an inbox lives elsewhere"));
            }
            Ok(Some(url.to_string()))
        };
        let inbox = on_host(&actor["inbox"])?.ok_or(FetchError::Invalid("the actor has no inbox"))?;
        let shared_inbox = on_host(&actor["endpoints"]["sharedInbox"]).ok().flatten();
        let profile_url = as2::urls(actor)
            .into_iter()
            .find_map(|url| self.check_remote_url(url).ok())
            .map(|url| url.to_string())
            .unwrap_or_default();
        let name = Value::from(as2::text(actor, "name").map_or("", |(name, _)| name));
        // `icon` is an Image (its URLs as AS2 writes them), or its URL; the first one.
        let checked = |url: &str| self.check_remote_url(url).ok().map(|url| url.to_string());
        // `icon` and `image` are Images (their URLs as AS2 writes them), or URLs; the first one.
        let picture = |property: &str| {
            as2::values(&actor[property])
                .first()
                .and_then(|picture| picture.as_str().or_else(|| as2::urls(picture).first().copied()))
                .and_then(checked)
                .unwrap_or_default()
        };
        let (avatar_url, header_url) = (picture("icon"), picture("image"));
        let fields = as2::values(&actor["attachment"])
            .into_iter()
            .filter(|item| as2::has_type(item, "PropertyValue"))
            .filter_map(|item| {
                let name = clean_text(as2::text(item, "name")?.0, MAX_FIELD_NAME_CHARS);
                let value = html::plain(item["value"].as_str().unwrap_or_default(), MAX_FIELD_VALUE_CHARS);
                (!name.is_empty()).then_some(ProfileField { name, value })
            })
            .take(MAX_FIELDS)
            .collect();
        let emojis = emojis_of(&actor["tag"], checked);
        Ok(RemoteActor {
            id: Uuid::nil(),
            uri,
            host: host.to_owned(),
            inbox,
            shared_inbox,
            key_id: key_id.to_owned(),
            public_key_pem: pem.to_owned(),
            username: clean_username(&actor["preferredUsername"])
                .ok_or(FetchError::Invalid("the username is not one an address can hold"))?,
            display_name: clean_display_name(&name),
            profile_url,
            summary: html::plain(as2::text(actor, "summary").map_or("", |(summary, _)| summary), MAX_SUMMARY_CHARS),
            bot: as2::type_among(actor, &["Service", "Application"]).is_some(),
            avatar_url,
            header_url,
            fields: sqlx::types::Json(fields),
            emojis: sqlx::types::Json(emojis),
            fetched_at: chrono::Utc::now(),
        })
    }

    /// Keeps what an actor document said; its ID.
    async fn store_actor(&self, actor: &RemoteActor) -> AppResult<Uuid> {
        self.seen(&actor.host).await?;
        Ok(sqlx::query_scalar(
            "INSERT INTO federation_remote_actors (uri, host, inbox, shared_inbox, key_id, public_key_pem, username, display_name,
                                                   profile_url, summary, bot, fetched_at, avatar_url, header_url, fields, emojis)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16)
             ON CONFLICT (uri) DO UPDATE SET host = $2, inbox = $3, shared_inbox = $4, key_id = $5, public_key_pem = $6,
                 username = $7, display_name = $8, profile_url = $9, summary = $10, bot = $11, fetched_at = $12,
                 avatar_url = $13, header_url = $14, fields = $15, emojis = $16
             RETURNING id",
        )
        .bind(&actor.uri)
        .bind(&actor.host)
        .bind(&actor.inbox)
        .bind(&actor.shared_inbox)
        .bind(&actor.key_id)
        .bind(&actor.public_key_pem)
        .bind(&actor.username)
        .bind(&actor.display_name)
        .bind(&actor.profile_url)
        .bind(&actor.summary)
        .bind(actor.bot)
        .bind(actor.fetched_at)
        .bind(&actor.avatar_url)
        .bind(&actor.header_url)
        .bind(&actor.fields)
        .bind(&actor.emojis)
        .fetch_one(&self.core.db)
        .await?)
    }
}

/// A WebFinger answer as `webfinger-rs` reads it. Its `subject` is only a
/// SHOULD (RFC 7033 §4.4.1) though the library needs one: without it, the
/// answer is about the resource asked for.
fn jrd(mut answer: Value, resource: &str) -> Option<WebFingerResponse> {
    answer.as_object_mut()?.entry("subject").or_insert_with(|| Value::from(resource));
    serde_json::from_value(answer).ok()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn custom_emoji_are_read_by_their_rules() {
        let https = |url: &str| url.starts_with("https://").then(|| url.to_owned());
        let emoji =
            |name: &str, url: &str| json!({ "type": "Emoji", "name": name, "icon": { "type": "Image", "url": url } });
        let tag = json!([
            emoji(":blobcat:", "https://m.example/e/blobcat.png"),
            emoji("party_parrot", "https://m.example/e/parrot.gif"),
            emoji(":blobcat:", "https://m.example/e/again.png"),
            emoji(":two words:", "https://m.example/e/x.png"),
            emoji(":ok:", "http://10.0.0.1/e/ok.png"),
            { "type": "Mention", "name": "@a", "href": "https://m.example/users/a" },
            { "type": "Emoji", "name": ":misskey+1:", "icon": "https://m.example/e/plus.png" },
        ]);
        let found = emojis_of(&tag, https);
        let names: Vec<&str> = found.iter().map(|emoji| emoji.name.as_str()).collect();
        assert_eq!(names, ["blobcat", "party_parrot", "misskey+1"], "valid shortcodes once, URLs that pass");
        assert_eq!(found[0].url, "https://m.example/e/blobcat.png", "the first of a name stands");
        let many: Vec<Value> = (0..100).map(|n| emoji(&format!(":e{n}:"), "https://m.example/e.png")).collect();
        assert_eq!(emojis_of(&Value::Array(many), https).len(), MAX_EMOJIS);
    }

    #[test]
    fn a_webfinger_answer_needs_no_subject() {
        let links =
            json!([{ "rel": "self", "type": "application/activity+json", "href": "https://m.example/users/a" }]);
        let without = jrd(json!({ "links": links }), "acct:a@m.example").unwrap();
        assert_eq!(without.subject.to_string(), "acct:a@m.example");
        assert_eq!(without.links.len(), 1);
        let with = jrd(json!({ "subject": "acct:A@m.example", "links": links }), "acct:a@m.example").unwrap();
        assert_eq!(with.subject.to_string(), "acct:A@m.example", "the answer's own subject stands");
        assert!(jrd(json!("not an object"), "acct:a@m.example").is_none());
    }

    #[test]
    fn usernames_are_plain_ascii() {
        for good in ["alice", "Alice_01", "a.b-c"] {
            assert_eq!(clean_username(&json!(good)).as_deref(), Some(good));
        }
        for bad in [
            json!("al ice"),
            json!("al@ice"),
            json!("аlice"),
            json!("alice\u{202E}"),
            json!(""),
            json!("a".repeat(65)),
            json!(5),
        ] {
            assert_eq!(clean_username(&bad), None, "{bad}");
        }
    }

    #[test]
    fn display_names_lose_what_hides_or_misleads() {
        assert_eq!(clean_display_name(&json!("みか🌙")), "みか🌙");
        assert_eq!(clean_display_name(&json!("evil\u{202E}gnp.exe")), "evilgnp.exe");
        // The right-to-left and Arabic letter marks, and the Hangul filler, go;
        // emoji keep their joiner and variation selector.
        assert_eq!(clean_display_name(&json!("ali\u{200F}ce\u{061C}\u{3164}")), "alice");
        assert_eq!(clean_display_name(&json!("❤\u{FE0F}👩\u{200D}💻")), "❤\u{FE0F}👩\u{200D}💻");
        assert_eq!(clean_display_name(&json!("a\u{200B}b\u{FEFF}c\u{3164}")), "abc");
        assert_eq!(clean_display_name(&json!("  two \n\t  words \u{2028} ")), "two words");
        assert_eq!(clean_display_name(&json!("z\u{0301}\u{0301}\u{0301}\u{0301}")), "z\u{0301}\u{0301}");
        assert_eq!(clean_display_name(&json!("ok\u{E0041}\u{E000}")), "ok");
        assert_eq!(clean_display_name(&json!("あ".repeat(300))).chars().count(), MAX_DISPLAY_NAME_CHARS);
        assert_eq!(clean_display_name(&json!(null)), "");
        // Emoji keep their variation selectors and joiners.
        assert_eq!(clean_display_name(&json!("❤\u{FE0F}👩\u{200D}💻")), "❤\u{FE0F}👩\u{200D}💻");
        let family = "👨\u{200D}👩\u{200D}👧\u{200D}👦";
        assert_eq!(clean_display_name(&json!(family)), family);
        // Marks stack in no script: Thai and Arabic marks are marks too, at most two in a row.
        let thai = format!("ก{}", "\u{0E34}\u{0E48}".repeat(20));
        assert_eq!(clean_display_name(&json!(thai)).chars().count(), 1 + MAX_MARKS);
        assert_eq!(clean_display_name(&json!("กี่ไก่")), "กี่ไก่");
        let arabic = format!("ب{}", "\u{064B}".repeat(30));
        assert_eq!(clean_display_name(&json!(arabic)).chars().count(), 1 + MAX_MARKS);
        assert_eq!(clean_display_name(&json!("नमस्ते")), "नमस्ते");
        // Every category, not a list of blocks: format characters anywhere
        // (function application, Mongolian vowel separator, Arabic letter
        // mark), unassigned code points, marks of other blocks (Cyrillic
        // titlo, an enclosing circle).
        assert_eq!(clean_display_name(&json!("a\u{2061}b\u{180E}c\u{061C}d\u{0378}e")), "abcde");
        // Marks by their category that show nothing at all.
        assert_eq!(clean_display_name(&json!("a\u{034F}b\u{17B4}c\u{17B5}")), "abc");
        assert_eq!(clean_display_name(&json!(format!("x{}", "\u{0483}".repeat(9)))), "x\u{0483}\u{0483}");
        assert_eq!(clean_display_name(&json!(format!("o{}", "\u{20DD}".repeat(9)))), "o\u{20DD}\u{20DD}");
        // Keycaps and flags are emoji too.
        assert_eq!(clean_display_name(&json!("1\u{FE0F}\u{20E3}🇯🇵")), "1\u{FE0F}\u{20E3}🇯🇵");
        // Nothing to see is nothing.
        assert_eq!(clean_display_name(&json!("\u{200D}\u{200D}\u{FE0F}")), "");
        assert_eq!(clean_display_name(&json!("\u{0301}\u{0301}")), "");
    }

    #[test]
    fn fetches_count_an_ipv6_64_as_one_requester() {
        assert_eq!(requester_key(Some("2001:db8:1:2:aaaa::1")), requester_key(Some("2001:db8:1:2:bbbb::9")));
        assert_ne!(requester_key(Some("2001:db8:1:2::1")), requester_key(Some("2001:db8:1:3::1")));
        assert_eq!(requester_key(Some("2001:db8:1:2:aaaa::1")), "2001:db8:1:2::/64");
        assert_eq!(requester_key(Some("::ffff:192.0.2.7")), "192.0.2.7");
        assert_eq!(requester_key(Some("192.0.2.7")), "192.0.2.7");
        assert_eq!(requester_key(None), "-");
    }

    #[test]
    fn addresses_are_name_and_host() {
        assert_eq!(parse_address("@bob@m.example"), Some(("bob".into(), "m.example".into())));
        assert_eq!(parse_address(" Bob@M.Example:8443 "), Some(("Bob".into(), "m.example:8443".into())));
        for bad in ["bob", "@bob@", "@@m.example", "@b ob@m.example", "@bob@m.example/x", "@bob@m example", "@bob@x@y"]
        {
            assert_eq!(parse_address(bad), None, "{bad}");
        }
    }
}
