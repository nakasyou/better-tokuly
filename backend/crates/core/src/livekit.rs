//! LiveKit: access tokens, the room service and webhook verification,
//! through LiveKit's own server SDK (`livekit-api`).
//!
//! - **Access tokens** ([`LiveKit::token`]): the SDK's [`AccessToken`],
//!   signed with this deployment's key pair. What a token grants is the
//!   domain's to decide ([`VideoGrants`]); LiveKit grants what a token leaves
//!   out, so a domain spells out every `false`.
//! - **The room service** (`create_room`, `list_participants`,
//!   `update_participant`…): the SDK's [`RoomClient`], each call signed with a
//!   short-lived token carrying the grant it needs.
//! - **Webhooks** ([`LiveKit::verify_webhook`]): the SDK's
//!   [`WebhookReceiver`] checks the signed token and the body's hash.
//!
//! What stays here is our configuration and how failures are told.
//! [`Core::livekit`](crate::CoreInner::livekit) always exists. Without the
//! four `TOKULY_LIVEKIT_*` settings it is *not configured*: every method
//! fails with `unavailable` / [`NOT_CONFIGURED`], so a domain can keep its
//! other features working and say clearly that audio is off
//! ([`LiveKit::is_configured`] tells in advance).
//!
//! Failures of a configured deployment are `unavailable` too:
//! [`UNAVAILABLE`] when LiveKit cannot be reached or fails on its side,
//! [`REJECTED`] when it refuses the request (a wrong API secret, a malformed
//! request). "Not there" is not a failure: methods that address a room or a
//! participant say so in their return value.
use std::{borrow::Cow, sync::Arc, time::Duration};

use connectrpc::ErrorCode;
use livekit_api::{
    access_token::TokenVerifier,
    services::{ServiceError, TwirpError, TwirpErrorCode, room::RoomClient},
    webhooks::{WebhookError, WebhookReceiver},
};
pub use livekit_api::{
    access_token::{AccessToken, Claims, VideoGrants},
    services::room::{CreateRoomOptions, UpdateParticipantOptions},
};
/// LiveKit's protocol types (rooms, participants, tracks, permissions,
/// webhook events), as the SDK speaks them.
pub use livekit_protocol as proto;

use crate::{
    config::Config,
    error::{AppError, AppResult},
};

/// Reason of every error while LiveKit is not configured.
pub const NOT_CONFIGURED: &str = "LIVEKIT_NOT_CONFIGURED";
/// Reason when LiveKit cannot be reached or fails on its side.
pub const UNAVAILABLE: &str = "LIVEKIT_UNAVAILABLE";
/// Reason when LiveKit refuses a request.
pub const REJECTED: &str = "LIVEKIT_REJECTED";
/// Reason when a webhook is not signed by this deployment's key pair.
pub const WEBHOOK_UNAUTHENTICATED: &str = "LIVEKIT_WEBHOOK_UNAUTHENTICATED";
/// Reason when a signed webhook carries a body that is not a webhook event.
pub const WEBHOOK_INVALID: &str = "LIVEKIT_WEBHOOK_INVALID";

/// How long a join token can be used to connect when nothing else is asked
/// for. Once connected, LiveKit keeps the session alive by itself.
pub const DEFAULT_TOKEN_TTL: Duration = Duration::from_secs(600);
/// A room-service call that takes longer than this has failed.
const API_TIMEOUT: Duration = Duration::from_secs(5);

/// The grant name of a track source (`microphone`, `screen_share`), as a
/// token's `canPublishSources` lists it.
pub fn source_grant(source: proto::TrackSource) -> String {
    source.as_str_name().to_ascii_lowercase()
}

struct Deployment {
    rooms: RoomClient,
    /// For asking LiveKit's root whether it is there ([`LiveKit::explain`]).
    http: reqwest::Client,
    api_url: String,
    verifier: TokenVerifier,
    webhooks: WebhookReceiver,
    public_url: String,
    api_key: String,
    api_secret: String,
}

/// The LiveKit deployment of this server, or the lack of one. Cheap to clone.
#[derive(Clone, Default)]
pub struct LiveKit {
    deployment: Option<Arc<Deployment>>,
}

fn unavailable(reason: &'static str, message: String, cause: String) -> AppError {
    AppError {
        code: ErrorCode::Unavailable,
        reason: Cow::Borrowed(reason),
        message: Cow::Owned(message),
        source: Some(anyhow::anyhow!(cause)),
    }
}

fn not_configured() -> AppError {
    AppError::unavailable(NOT_CONFIGURED, "voice and video are not configured on this server")
}

fn webhook_unauthenticated(why: &'static str) -> AppError {
    AppError::unauthenticated(WEBHOOK_UNAUTHENTICATED, why)
}

/// How a room-service call went wrong.
enum CallError {
    /// LiveKit knows no such room or participant.
    NotFound,
    Failed(AppError),
    /// An error answer that is not a Twirp error, whose status the SDK does
    /// not keep: LiveKit refusing the token before Twirp is reached (a plain
    /// `401`), or something in front of it failing (a proxy's `502`).
    Unexplained(String),
}

impl CallError {
    fn of(method: &str, error: ServiceError) -> Self {
        let error = match error {
            ServiceError::Twirp(TwirpError::Twirp(answer)) if answer.code == TwirpErrorCode::NOT_FOUND => {
                return Self::NotFound;
            }
            ServiceError::Twirp(TwirpError::Twirp(answer)) => {
                let cause = format!("{}: {}", answer.code, answer.msg);
                let refused = !matches!(
                    answer.code.as_str(),
                    TwirpErrorCode::INTERNAL
                        | TwirpErrorCode::UNAVAILABLE
                        | TwirpErrorCode::UNKNOWN
                        | TwirpErrorCode::DEADLINE_EXCEEDED
                        | TwirpErrorCode::DATA_LOSS
                        | TwirpErrorCode::CANCELED
                        | TwirpErrorCode::ABORTED
                        | TwirpErrorCode::RESOURCE_EXHAUSTED
                );
                if matches!(answer.code.as_str(), TwirpErrorCode::UNAUTHENTICATED | TwirpErrorCode::PERMISSION_DENIED) {
                    tracing::error!(method, %cause, "LiveKit rejected the server's token; check TOKULY_LIVEKIT_API_KEY / _SECRET");
                }
                let reason = if refused { REJECTED } else { UNAVAILABLE };
                unavailable(reason, format!("LiveKit {method} failed"), cause)
            }
            ServiceError::Twirp(TwirpError::Request(error)) if error.is_decode() => {
                return Self::Unexplained(error.to_string());
            }
            other => unavailable(UNAVAILABLE, format!("LiveKit {method} failed"), other.to_string()),
        };
        Self::Failed(error)
    }
}

impl LiveKit {
    /// A deployment reached at `api_url` by the server and at `public_url`
    /// (`ws://` / `wss://`) by clients.
    pub fn new(api_url: &str, public_url: &str, api_key: &str, api_secret: &str) -> anyhow::Result<Self> {
        anyhow::ensure!(
            api_url.starts_with("http://") || api_url.starts_with("https://"),
            "TOKULY_LIVEKIT_URL must be an http(s) URL"
        );
        anyhow::ensure!(
            !public_url.is_empty() && !api_key.is_empty() && !api_secret.is_empty(),
            "a LiveKit deployment needs a public URL, an API key and an API secret"
        );
        let rooms = RoomClient::with_api_key(api_url.trim_end_matches('/'), api_key, api_secret)
            // Region failover is for LiveKit Cloud; a call either answers or has failed.
            .with_failover(false)
            .with_request_timeout(API_TIMEOUT);
        let verifier = TokenVerifier::with_api_key(api_key, api_secret);
        let http = reqwest::Client::builder()
            .user_agent("Tokuly/1.0")
            .timeout(API_TIMEOUT)
            .build()
            .map_err(|e| anyhow::anyhow!("LiveKit http client: {e}"))?;
        Ok(Self {
            deployment: Some(Arc::new(Deployment {
                rooms,
                http,
                api_url: format!("{}/", api_url.trim_end_matches('/')),
                webhooks: WebhookReceiver::new(verifier.clone()),
                verifier,
                public_url: public_url.to_owned(),
                api_key: api_key.to_owned(),
                api_secret: api_secret.to_owned(),
            })),
        })
    }

    /// No LiveKit: every method fails with [`NOT_CONFIGURED`].
    pub fn disabled() -> Self {
        Self { deployment: None }
    }

    /// From the `TOKULY_LIVEKIT_*` settings: all four make a deployment,
    /// none of them [`Self::disabled`]. Some but not all is a mistake.
    pub fn from_config(cfg: &Config) -> anyhow::Result<Self> {
        let settings = [&cfg.livekit_url, &cfg.livekit_public_url, &cfg.livekit_api_key, &cfg.livekit_api_secret];
        let set = settings.iter().filter(|value| !value.is_empty()).count();
        if set == 0 {
            return Ok(Self::disabled());
        }
        anyhow::ensure!(
            set == settings.len(),
            "LiveKit needs all of TOKULY_LIVEKIT_URL, TOKULY_LIVEKIT_PUBLIC_URL, TOKULY_LIVEKIT_API_KEY and TOKULY_LIVEKIT_API_SECRET (or none, to run without voice and video)"
        );
        Self::new(&cfg.livekit_url, &cfg.livekit_public_url, &cfg.livekit_api_key, &cfg.livekit_api_secret)
    }

    /// Whether this server has a LiveKit deployment.
    pub fn is_configured(&self) -> bool {
        self.deployment.is_some()
    }

    fn deployment(&self) -> AppResult<&Deployment> {
        self.deployment.as_deref().ok_or_else(not_configured)
    }

    /// The URL clients connect to.
    pub fn public_url(&self) -> AppResult<&str> {
        Ok(&self.deployment()?.public_url)
    }

    // ───────────────────────────── tokens ─────────────────────────────

    /// Mints an access token: `build` sets who it is for and what it
    /// grants on the SDK's [`AccessToken`], which comes signed with this
    /// deployment's key pair and valid for [`DEFAULT_TOKEN_TTL`].
    pub fn token(&self, build: impl FnOnce(AccessToken) -> AccessToken) -> AppResult<String> {
        let deployment = self.deployment()?;
        let token = AccessToken::with_api_key(&deployment.api_key, &deployment.api_secret).with_ttl(DEFAULT_TOKEN_TTL);
        build(token).to_jwt().map_err(|e| AppError::internal(anyhow::anyhow!("LiveKit token: {e}")))
    }

    /// Checks that `token` was signed by this deployment's key pair and is
    /// valid now, and returns its claims. For tests and tools.
    pub fn decode_token(&self, token: &str) -> AppResult<Claims> {
        self.deployment()?
            .verifier
            .verify(token)
            .map_err(|_| AppError::unauthenticated("LIVEKIT_TOKEN_INVALID", "not a valid LiveKit token of this server"))
    }

    // ───────────────────────────── webhooks ─────────────────────────────

    /// Verifies a webhook request (the SDK's [`WebhookReceiver`]: a token
    /// signed with this deployment's key pair whose `sha256` claim is the
    /// hash of the raw `body`) and returns its event. `authorization` is the
    /// `Authorization` header.
    ///
    /// Fails with `unauthenticated` / [`WEBHOOK_UNAUTHENTICATED`] when the
    /// request is not LiveKit's, and `invalid_argument` /
    /// [`WEBHOOK_INVALID`] when the signed body is not an event.
    pub fn verify_webhook(&self, authorization: &str, body: &[u8]) -> AppResult<proto::WebhookEvent> {
        let deployment = self.deployment()?;
        let token = authorization.trim();
        let token = token.strip_prefix("Bearer ").unwrap_or(token);
        if token.is_empty() {
            return Err(webhook_unauthenticated("the webhook carries no signature"));
        }
        // Events are JSON: a body that is not text is none, whoever signed it.
        let Ok(text) = std::str::from_utf8(body) else {
            return Err(AppError::invalid(WEBHOOK_INVALID, "not a webhook event: the body is not UTF-8"));
        };
        match deployment.webhooks.receive(text, token) {
            Ok(event) => Ok(event),
            Err(WebhookError::InvalidAuth(_)) => Err(webhook_unauthenticated("the webhook signature is not valid")),
            Err(WebhookError::InvalidSignature | WebhookError::InvalidBase64(_)) => {
                Err(webhook_unauthenticated("the webhook body does not match its signature"))
            }
            Err(WebhookError::InvalidData(e)) => {
                Err(AppError::invalid(WEBHOOK_INVALID, format!("not a webhook event: {e}")))
            }
        }
    }

    /// The `Authorization` header LiveKit would send with `body`. For tests
    /// and tools that replay webhooks.
    pub fn sign_webhook(&self, body: &[u8]) -> AppResult<String> {
        use base64::Engine as _;
        use sha2::Digest as _;
        let sha256 = base64::engine::general_purpose::STANDARD.encode(sha2::Sha256::digest(body));
        self.token(|token| token.with_ttl(Duration::from_secs(300)).with_sha256(&sha256))
    }

    // ───────────────────────────── room service ─────────────────────────────

    fn rooms(&self) -> AppResult<&RoomClient> {
        Ok(&self.deployment()?.rooms)
    }

    /// `Ok(None)` for "no such room or participant".
    async fn found<T>(&self, method: &str, result: Result<T, ServiceError>) -> AppResult<Option<T>> {
        match result.map_err(|error| CallError::of(method, error)) {
            Ok(value) => Ok(Some(value)),
            Err(CallError::NotFound) => Ok(None),
            Err(CallError::Failed(error)) => Err(error),
            Err(CallError::Unexplained(cause)) => Err(self.explain(method, cause).await),
        }
    }

    /// The answer, with "not found" a failure too.
    async fn answered<T>(&self, method: &str, result: Result<T, ServiceError>) -> AppResult<T> {
        self.found(method, result).await?.ok_or_else(|| {
            unavailable(REJECTED, format!("LiveKit refused {method}"), TwirpErrorCode::NOT_FOUND.to_owned())
        })
    }

    /// Tells an error answer that is not a Twirp error apart by asking
    /// LiveKit's root, which answers `200` to anyone: when LiveKit is there,
    /// it is LiveKit that refused the call, so the key pair is wrong
    /// ([`REJECTED`]); otherwise what stands in front of it failed
    /// ([`UNAVAILABLE`]).
    async fn explain(&self, method: &str, cause: String) -> AppError {
        let Ok(deployment) = self.deployment() else { return not_configured() };
        let answered = deployment.http.get(&deployment.api_url).send().await;
        if answered.is_ok_and(|answer| answer.status().is_success()) {
            tracing::error!(method, %cause, "LiveKit refused the server's token; check TOKULY_LIVEKIT_API_KEY / _SECRET");
            unavailable(REJECTED, format!("LiveKit refused {method}"), cause)
        } else {
            unavailable(UNAVAILABLE, format!("LiveKit {method} failed"), cause)
        }
    }

    /// Creates a room, or returns the room of that name if it exists (its
    /// settings are then left as they are).
    pub async fn create_room(&self, name: &str, options: CreateRoomOptions) -> AppResult<proto::Room> {
        self.answered("CreateRoom", self.rooms()?.create_room(name, options).await).await
    }

    /// Closes a room, disconnecting everyone in it. `false` when there was
    /// no such room.
    pub async fn delete_room(&self, room: &str) -> AppResult<bool> {
        Ok(self.found("DeleteRoom", self.rooms()?.delete_room(room).await).await?.is_some())
    }

    /// The rooms that exist among `names`, or every room when `names` is
    /// empty.
    pub async fn list_rooms(&self, names: &[String]) -> AppResult<Vec<proto::Room>> {
        self.answered("ListRooms", self.rooms()?.list_rooms(names.to_vec()).await).await
    }

    /// Everyone connected to a room. Empty when nobody is, which is also
    /// what a room that does not exist looks like.
    pub async fn list_participants(&self, room: &str) -> AppResult<Vec<proto::ParticipantInfo>> {
        Ok(self.found("ListParticipants", self.rooms()?.list_participants(room).await).await?.unwrap_or_default())
    }

    /// One participant; `None` when they are not connected to the room.
    pub async fn get_participant(&self, room: &str, identity: &str) -> AppResult<Option<proto::ParticipantInfo>> {
        self.found("GetParticipant", self.rooms()?.get_participant(room, identity).await).await
    }

    /// Disconnects a participant. `false` when they were not connected.
    ///
    /// Their token stays valid until it expires: a participant who must
    /// stay out has to be refused on the way in as well (a webhook, or a
    /// comparison of `list_participants` with who is allowed).
    pub async fn remove_participant(&self, room: &str, identity: &str) -> AppResult<bool> {
        Ok(self.found("RemoveParticipant", self.rooms()?.remove_participant(room, identity).await).await?.is_some())
    }

    /// Changes a connected participant's permission, metadata or name; the
    /// participant and everyone else in the room learn of it at once.
    /// `None` when they are not connected.
    pub async fn update_participant(
        &self,
        room: &str,
        identity: &str,
        update: UpdateParticipantOptions,
    ) -> AppResult<Option<proto::ParticipantInfo>> {
        self.found("UpdateParticipant", self.rooms()?.update_participant(room, identity, update).await).await
    }

    /// Mutes (or unmutes) one published track from the server. `None` when
    /// the participant publishes no such track.
    ///
    /// LiveKit refuses to unmute remotely unless the server is started with
    /// `room.enable_remote_unmute`. Muting a participant who is not
    /// connected fails with [`UNAVAILABLE`]: nothing answers for them.
    pub async fn mute_track(
        &self,
        room: &str,
        identity: &str,
        track_sid: &str,
        muted: bool,
    ) -> AppResult<Option<proto::TrackInfo>> {
        self.found("MutePublishedTrack", self.rooms()?.mute_published_track(room, identity, track_sid, muted).await)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "a-secret-of-at-least-thirty-two-characters";

    fn livekit() -> LiveKit {
        // Nothing listens there: the tests below never leave the process.
        LiveKit::new("http://127.0.0.1:9/", "ws://voice.example", "devkey", SECRET).unwrap()
    }

    fn config(url: &str, public_url: &str, key: &str, secret: &str) -> Config {
        use clap::Parser;
        #[derive(Parser)]
        struct Cli {
            #[command(flatten)]
            cfg: Config,
        }
        let mut cfg = Cli::parse_from(["test", "--secret", "0123456789abcdef0123456789abcdef"]).cfg;
        cfg.livekit_url = url.to_owned();
        cfg.livekit_public_url = public_url.to_owned();
        cfg.livekit_api_key = key.to_owned();
        cfg.livekit_api_secret = secret.to_owned();
        cfg
    }

    /// The claims exactly as LiveKit reads them.
    fn raw_claims(token: &str) -> serde_json::Value {
        jsonwebtoken::dangerous::insecure_decode::<serde_json::Value>(token).unwrap().claims
    }

    fn now() -> u64 {
        jsonwebtoken::get_current_timestamp()
    }

    #[test]
    fn configuration_is_all_or_nothing() {
        assert!(!LiveKit::from_config(&config("", "", "", "")).unwrap().is_configured());
        let configured =
            LiveKit::from_config(&config("http://livekit:7880/", "wss://voice.example", "key", SECRET)).unwrap();
        assert!(configured.is_configured());
        assert_eq!(configured.public_url().unwrap(), "wss://voice.example");
        assert!(LiveKit::from_config(&config("http://livekit:7880", "", "key", SECRET)).is_err(), "partial");
        assert!(LiveKit::from_config(&config("livekit:7880", "ws://x", "key", SECRET)).is_err(), "not a URL");
    }

    #[test]
    fn a_token_says_what_it_grants_and_what_it_refuses() {
        let livekit = livekit();
        let grants = VideoGrants {
            room: "room-1".into(),
            room_join: true,
            can_publish: Some(false),
            can_subscribe: Some(true),
            can_publish_data: Some(false),
            can_publish_sources: vec![source_grant(proto::TrackSource::Microphone)],
            ..Default::default()
        };
        let token = livekit
            .token(|token| {
                token
                    .with_identity("user-1")
                    .with_name("たろう")
                    .with_metadata(r#"{"role":"listener"}"#)
                    .with_grants(grants.clone())
                    .with_ttl(Duration::from_secs(120))
            })
            .unwrap();
        assert_eq!(jsonwebtoken::decode_header(&token).unwrap().alg, jsonwebtoken::Algorithm::HS256);
        let claims = livekit.decode_token(&token).unwrap();
        assert_eq!((claims.iss.as_str(), claims.sub.as_str(), claims.name.as_str()), ("devkey", "user-1", "たろう"));
        assert_eq!(claims.metadata, r#"{"role":"listener"}"#);
        assert_eq!(claims.video, grants);
        // LiveKit grants what a token leaves out, so `false` is spelled out.
        assert_eq!(
            raw_claims(&token)["video"],
            serde_json::json!({
                "room": "room-1",
                "roomJoin": true,
                "canPublish": false,
                "canSubscribe": true,
                "canPublishData": false,
                "canPublishSources": ["microphone"],
            })
        );
        let lifetime = claims.exp as u64 - now();
        assert!((115..=120).contains(&lifetime), "{lifetime}");
        // Without a ttl: ten minutes.
        let token = livekit.token(|token| token.with_identity("u").with_grants(grants)).unwrap();
        let lifetime = livekit.decode_token(&token).unwrap().exp as u64 - now();
        assert!((595..=600).contains(&lifetime), "{lifetime}");
        // A join grant needs an identity: the SDK refuses to sign it otherwise.
        let joinless = VideoGrants { room: "r".into(), room_join: true, ..Default::default() };
        assert!(livekit.token(|token| token.with_grants(joinless)).is_err());
    }

    #[test]
    fn tokens_of_another_key_pair_are_refused() {
        let livekit = livekit();
        let token = livekit.token(|token| token.with_identity("user-1")).unwrap();
        let other_secret =
            LiveKit::new("http://127.0.0.1:9", "ws://x", "devkey", "another-secret-of-thirty-two-characters").unwrap();
        let other_key = LiveKit::new("http://127.0.0.1:9", "ws://x", "otherkey", SECRET).unwrap();
        for stranger in [other_secret, other_key] {
            let error = stranger.decode_token(&token).unwrap_err();
            assert_eq!((error.code, error.reason.as_ref()), (ErrorCode::Unauthenticated, "LIVEKIT_TOKEN_INVALID"));
        }
        assert!(livekit.decode_token("not-a-token").is_err());
    }

    #[tokio::test]
    async fn everything_is_unavailable_without_configuration() {
        let livekit = LiveKit::disabled();
        assert!(!livekit.is_configured() && !LiveKit::default().is_configured());
        let refused = |error: AppError| {
            assert_eq!((error.code, error.reason.as_ref()), (ErrorCode::Unavailable, NOT_CONFIGURED), "{error}");
        };
        refused(livekit.public_url().unwrap_err());
        refused(livekit.token(|token| token.with_identity("u")).unwrap_err());
        refused(livekit.decode_token("x").unwrap_err());
        refused(livekit.verify_webhook("x", b"{}").unwrap_err());
        refused(livekit.sign_webhook(b"{}").unwrap_err());
        refused(livekit.create_room("r", CreateRoomOptions::default()).await.unwrap_err());
        refused(livekit.delete_room("r").await.unwrap_err());
        refused(livekit.list_rooms(&[]).await.unwrap_err());
        refused(livekit.list_participants("r").await.unwrap_err());
        refused(livekit.get_participant("r", "u").await.unwrap_err());
        refused(livekit.remove_participant("r", "u").await.unwrap_err());
        refused(livekit.update_participant("r", "u", UpdateParticipantOptions::default()).await.unwrap_err());
        refused(livekit.mute_track("r", "u", "TR_x", true).await.unwrap_err());
    }

    #[tokio::test]
    async fn an_unreachable_server_is_unavailable() {
        let error = livekit().list_rooms(&[]).await.unwrap_err();
        assert_eq!((error.code, error.reason.as_ref()), (ErrorCode::Unavailable, UNAVAILABLE), "{error}");
    }

    /// A server at a random port that answers the room service with
    /// `twirp` and its root with `root`.
    async fn stub(twirp: (u16, &'static str), root: (u16, &'static str)) -> LiveKit {
        use axum::{
            Router,
            http::StatusCode,
            routing::{any, get},
        };
        let status = |(code, body): (u16, &'static str)| (StatusCode::from_u16(code).unwrap(), body);
        let router = Router::new()
            .route("/", get(move || async move { status(root) }))
            .route("/twirp/{*method}", any(move || async move { status(twirp) }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        LiveKit::new(&format!("http://{address}"), "ws://x", "devkey", SECRET).unwrap()
    }

    #[tokio::test]
    async fn a_failing_proxy_is_not_a_wrong_key() {
        // A proxy in front of LiveKit failing: its error page, its root failing too.
        let proxy = stub((502, "<html>Bad Gateway</html>"), (502, "<html>Bad Gateway</html>")).await;
        let error = proxy.list_rooms(&[]).await.unwrap_err();
        assert_eq!((error.code, error.reason.as_ref()), (ErrorCode::Unavailable, UNAVAILABLE), "{error}");
        // LiveKit itself refusing the key pair: a plain 401, while its root answers.
        let refusing = stub((401, "invalid authorization token"), (200, "OK")).await;
        let error = refusing.list_rooms(&[]).await.unwrap_err();
        assert_eq!((error.code, error.reason.as_ref()), (ErrorCode::Unavailable, REJECTED), "{error}");
    }

    #[test]
    fn webhooks_are_verified_against_signature_and_body() {
        let livekit = livekit();
        // What LiveKit posts: protobuf JSON with camelCase names and 64-bit numbers as text.
        let body = br#"{"event":"participant_joined","room":{"sid":"RM_1","name":"room-1","numParticipants":1,"creationTime":"1795281565"},"participant":{"sid":"PA_1","identity":"user-1","state":"ACTIVE","joinedAt":"1795281570","permission":{"canSubscribe":true,"canPublish":true,"canPublishSources":["MICROPHONE"]},"isPublisher":true},"id":"EV_1","createdAt":"1795281571"}"#;
        let authorization = livekit.sign_webhook(body).unwrap();
        assert_eq!(raw_claims(&authorization)["sha256"].as_str().unwrap().len(), 44, "base64 of 32 bytes");

        let event = livekit.verify_webhook(&authorization, body).unwrap();
        assert_eq!(
            (event.event.as_str(), event.id.as_str(), event.created_at),
            ("participant_joined", "EV_1", 1795281571)
        );
        let room = event.room.unwrap();
        assert_eq!((room.name.as_str(), room.num_participants, room.creation_time), ("room-1", 1, 1795281565));
        let participant = event.participant.unwrap();
        assert_eq!(participant.identity, "user-1");
        assert_eq!(participant.state, proto::participant_info::State::Active as i32);
        assert_eq!(participant.joined_at, 1795281570);
        assert!(participant.is_publisher);
        let permission = participant.permission.unwrap();
        assert!(permission.can_subscribe && permission.can_publish && !permission.can_publish_data);
        assert_eq!(permission.can_publish_sources, vec![proto::TrackSource::Microphone as i32]);
        assert!(event.track.is_none());
        // Some senders prefix the scheme.
        assert!(livekit.verify_webhook(&format!("Bearer {authorization}"), body).is_ok());

        let rejected = |authorization: &str, body: &[u8]| {
            let error = livekit.verify_webhook(authorization, body).unwrap_err();
            assert_eq!(
                (error.code, error.reason.as_ref()),
                (ErrorCode::Unauthenticated, WEBHOOK_UNAUTHENTICATED),
                "{error}"
            );
        };
        rejected(&authorization, br#"{"event":"room_finished"}"#);
        rejected("", body);
        rejected("garbage", body);
        // A join token is signed by the right key but says nothing about the body.
        rejected(&livekit.token(|token| token.with_identity("user-1")).unwrap(), body);
        let stranger =
            LiveKit::new("http://127.0.0.1:9", "ws://x", "devkey", "another-secret-of-thirty-two-characters").unwrap();
        rejected(&stranger.sign_webhook(body).unwrap(), body);

        let invalid = |body: &[u8]| {
            let error = livekit.verify_webhook(&livekit.sign_webhook(body).unwrap(), body).unwrap_err();
            assert_eq!((error.code, error.reason.as_ref()), (ErrorCode::InvalidArgument, WEBHOOK_INVALID));
        };
        invalid(b"[1, 2]");
        invalid(&[0xff, 0xfe]);
    }

    #[test]
    fn track_sources_are_granted_by_name() {
        assert_eq!(source_grant(proto::TrackSource::Microphone), "microphone");
        assert_eq!(source_grant(proto::TrackSource::ScreenShareAudio), "screen_share_audio");
    }
}
