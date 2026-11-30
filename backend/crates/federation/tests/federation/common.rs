//! Shared fixtures: the app with the real notes domain behind the bridge,
//! and a fake server of the fediverse on a loopback port.
#![allow(dead_code)]

use std::{
    collections::HashMap,
    net::{Ipv4Addr, SocketAddr},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU16, Ordering},
    },
};

use async_trait::async_trait;
use axum::{
    Router,
    body::{Body, Bytes},
    extract::{Path, State},
    http::{HeaderMap, Method, Request, StatusCode},
    response::IntoResponse,
    routing::{get, post},
};
use http_body_util::BodyExt as _;
use serde_json::{Value, json};
use sqlx::PgConnection;
use tokuly_core::prelude::*;
use tokuly_federation::{
    Federation, FederationConfig, PublicNote, PublicNotes, RemoteAuthor, RemotePost, RemoteTimeline,
    html::Inline,
    keys::SigningKey,
    signatures::{self, SignedRequest},
};
use tokuly_notes::{Notes, NotesConfig};
use tokuly_notify::{Notify, NotifyConfig};
use tokuly_social::{Social, SocialConfig};
use tokuly_testkit::{TestApp, TestUser};
use tower::ServiceExt as _;

pub const MIGRATIONS: &[&str] = &["0001", "0100", "0200", "0400", "0500", "0700", "1200", "1400", "1700", "2600"];
/// Where the test app says it lives (`TestApp` sets this public URL).
pub const HERE: &str = "http://localhost:8080";

/// The bridge the server gives this domain, for the tests.
struct NotesBridge(Notes);

fn public(note: tokuly_notes::listed::ListedNote) -> PublicNote {
    PublicNote {
        id: note.id,
        author_id: note.author_id,
        text: note.text,
        content_warning: note.content_warning,
        language: note.language,
        reply_to_id: note.reply_to_id,
        created_at: note.created_at,
        edited_at: note.edited_at,
    }
}

#[async_trait]
impl PublicNotes for NotesBridge {
    async fn note(&self, note_id: Uuid) -> AppResult<Option<PublicNote>> {
        Ok(self.0.listed_note(note_id).await?.map(public))
    }

    async fn notes_by(&self, author_id: Uuid, before: Option<Uuid>, limit: i64) -> AppResult<Vec<PublicNote>> {
        Ok(self.0.listed_notes_by(author_id, before, limit).await?.into_iter().map(public).collect())
    }

    async fn count_by(&self, author_id: Uuid) -> AppResult<i64> {
        self.0.listed_note_count(author_id).await
    }
}

/// The other bridge the server gives this domain: posts from other servers.
struct TimelineBridge {
    core: Core,
}

fn author(author: &RemoteAuthor) -> tokuly_notes::remote::RemoteAuthor {
    tokuly_notes::remote::RemoteAuthor {
        actor_uri: author.actor_uri.clone(),
        address: author.address.clone(),
        display_name: author.display_name.clone(),
        profile_url: author.profile_url.clone(),
        avatar_url: author.avatar_url.clone(),
        emojis: author
            .emojis
            .iter()
            .map(|emoji| tokuly_notes::remote::RemoteEmoji { name: emoji.name.clone(), url: emoji.url.clone() })
            .collect(),
    }
}

fn remote_post(post: &RemotePost) -> tokuly_notes::remote::RemotePost {
    use tokuly_notes::remote::RemoteInline;
    tokuly_notes::remote::RemotePost {
        author: author(&post.author),
        uri: post.uri.clone(),
        url: post.url.clone(),
        paragraphs: post
            .paragraphs
            .iter()
            .map(|paragraph| {
                paragraph
                    .iter()
                    .map(|piece| match piece {
                        Inline::Text(text) => RemoteInline::Text(text.clone()),
                        Inline::Link { url, label } => RemoteInline::Link { url: url.clone(), label: label.clone() },
                        Inline::Emoji { name, url } => RemoteInline::Emoji { name: name.clone(), url: url.clone() },
                    })
                    .collect()
            })
            .collect(),
        text: post.text.clone(),
        content_warning: post.content_warning.clone(),
        language: post.language.clone(),
        has_media: post.has_media,
        images: post
            .images
            .iter()
            .map(|image| tokuly_notes::remote::RemoteImage {
                url: image.url.clone(),
                alt: image.alt.clone(),
                width: image.width,
                height: image.height,
            })
            .collect(),
        published_at: post.published_at,
        edited_at: post.edited_at,
    }
}

#[async_trait]
impl RemoteTimeline for TimelineBridge {
    async fn add_reader(&self, tx: &mut PgConnection, user_id: Uuid, remote: &RemoteAuthor) -> AppResult<()> {
        tokuly_notes::remote::add_reader(tx, user_id, &author(remote)).await
    }

    async fn remove_reader(&self, tx: &mut PgConnection, user_id: Uuid, actor_uri: Option<&str>) -> AppResult<()> {
        tokuly_notes::remote::remove_reader(tx, user_id, actor_uri).await
    }

    async fn store(&self, tx: &mut PgConnection, remote: &RemotePost, edit: bool) -> AppResult<bool> {
        tokuly_notes::remote::store(tx, &remote_post(remote), edit).await
    }

    async fn delete(&self, tx: &mut PgConnection, actor_uri: &str, uri: &str) -> AppResult<()> {
        tokuly_notes::remote::delete(tx, actor_uri, uri).await.map(|_| ())
    }

    async fn forget_author(&self, tx: &mut PgConnection, actor_uri: &str) -> AppResult<()> {
        tokuly_notes::remote::forget_author(tx, actor_uri).await
    }

    async fn set_counts(
        &self,
        tx: &mut PgConnection,
        note_id: Uuid,
        likes: i64,
        boosts: i64,
        replies: i64,
    ) -> AppResult<()> {
        tokuly_notes::remote::set_counts(tx, note_id, likes, boosts, replies).await
    }

    async fn mutes(&self, user_id: Uuid, text: &str) -> AppResult<bool> {
        tokuly_notes::remote::mutes_words(&self.core, user_id, text).await
    }
}

pub struct Ctx {
    pub app: TestApp,
    pub fed: Federation,
    pub notify: Notify,
    pub routes: Router,
    /// Whose following timeline `timeline_len` counts.
    reader: Mutex<Option<TestUser>>,
}

/// Federation on, loopback allowed (the fake server lives there).
pub fn config() -> FederationConfig {
    FederationConfig { enabled: true, allow_loopback: true, ..Default::default() }
}

pub async fn start() -> Ctx {
    start_with(config()).await
}

pub async fn start_with(cfg: FederationConfig) -> Ctx {
    let (mut domain, mut notifications) = (None, None);
    let app = TestApp::start(MIGRATIONS, |core, identity, router| {
        let social = Social::new(core.clone(), identity.clone(), SocialConfig::default()).expect("social");
        let notes = Notes::new(core.clone(), identity.clone(), NotesConfig::default()).expect("notes");
        let fed = Federation::new(core.clone(), identity.clone(), cfg).expect("federation");
        fed.set_public_notes(Arc::new(NotesBridge(notes.clone())));
        fed.set_remote_timeline(Arc::new(TimelineBridge { core: core.clone() }));
        let notify = Notify::new(core.clone(), identity.clone(), NotifyConfig::default()).expect("notify");
        let router = fed.register(notes.register(social.register(identity.register(notify.register(router)))));
        (domain, notifications) = (Some(fed), Some(notify));
        router
    })
    .await;
    let (fed, notify) = (domain.expect("register ran"), notifications.expect("register ran"));
    let routes = fed.http_routes();
    Ctx { app, fed, notify, routes, reader: Mutex::default() }
}

/// An HTTP answer of the federation endpoints.
pub struct Answer {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Value,
}

impl Ctx {
    /// `user`'s notifications as (kind, body), newest first, once the
    /// notification domain has handled every event emitted so far (again:
    /// it takes each event once).
    pub async fn inbox(&self, user: &TestUser) -> Vec<(String, String)> {
        for event in self.app.events("").await {
            if tokuly_notify::consumer::TOPICS.contains(&event.topic.as_str()) {
                self.notify.handle_event(event).await.expect("notify handles it");
            }
        }
        let inbox: Value = self
            .app
            .call("tokuly.notify.v1.InboxService/ListNotifications", Some(user), &json!({}))
            .await
            .expect("inbox");
        inbox["notifications"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|n| {
                (n["kind"].as_str().unwrap_or_default().to_owned(), n["body"].as_str().unwrap_or_default().to_owned())
            })
            .collect()
    }

    pub async fn rpc(&self, method: &str, user: Option<&TestUser>, request: Value) -> Result<Value, String> {
        self.app
            .call::<_, Value>(&format!("tokuly.federation.v1.FederationService/{method}"), user, &request)
            .await
            .map_err(|e| e.reason)
    }

    pub async fn admin(&self, method: &str, user: Option<&TestUser>, request: Value) -> Result<Value, String> {
        self.app
            .call::<_, Value>(&format!("tokuly.federation.v1.FederationAdminService/{method}"), user, &request)
            .await
            .map_err(|e| e.reason)
    }

    /// `user` mutes a word in their timelines (and notifications from elsewhere).
    pub async fn notes_mute(&self, user: &TestUser, word: &str) {
        let _: Value = self
            .app
            .call(
                "tokuly.notes.v1.NoteMuteService/UpdateMutedWords",
                Some(user),
                &json!({ "words": [{ "text": word }] }),
            )
            .await
            .unwrap();
    }

    pub async fn notes(&self, method: &str, user: &TestUser, request: Value) -> Value {
        self.app.call(&format!("tokuly.notes.v1.NoteService/{method}"), Some(user), &request).await.unwrap()
    }

    /// An adult who agreed to the note rules.
    pub async fn member(&self, name: &str) -> TestUser {
        let user = self.app.user(name).await;
        let rules = self.notes("GetNoteRules", &user, json!({})).await;
        self.notes("AgreeToNoteRules", &user, json!({ "version": rules["version"] })).await;
        user
    }

    /// A member who turned federation on.
    pub async fn federating(&self, name: &str) -> TestUser {
        let user = self.member(name).await;
        let settings = self.rpc("UpdateFederationSettings", Some(&user), json!({ "enabled": true })).await.unwrap();
        assert_eq!(settings["settings"]["enabled"], true);
        user
    }

    /// Posts a note with that audience; its ID.
    pub async fn post(&self, user: &TestUser, text: &str, visibility: &str) -> Uuid {
        let note = self.notes("CreateNote", user, json!({ "text": text, "visibility": visibility })).await;
        note["note"]["id"].as_str().unwrap().parse().unwrap()
    }

    pub async fn get(&self, path: &str) -> Answer {
        let request = Request::get(path).header("host", "localhost:8080").header("accept", "application/activity+json");
        self.send(request.body(Body::empty()).unwrap()).await
    }

    pub async fn send(&self, request: Request<Body>) -> Answer {
        let response = self.routes.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        Answer { status, headers, body: serde_json::from_slice(&bytes).unwrap_or(Value::Null) }
    }

    /// What other servers know the account by (it federates or did).
    pub async fn actor_id(&self, user: &TestUser) -> Uuid {
        sqlx::query_scalar("SELECT actor_id FROM federation_accounts WHERE user_id = $1")
            .bind(user.id)
            .fetch_one(&self.app.core.db)
            .await
            .unwrap()
    }

    pub async fn actor_path(&self, user: &TestUser) -> String {
        format!("/ap/users/{}", self.actor_id(user).await)
    }

    pub async fn actor_url(&self, user: &TestUser) -> String {
        format!("{HERE}{}", self.actor_path(user).await)
    }

    /// The deliveries of `user` not settled yet, oldest first: (id, kind, inbox).
    pub async fn pending(&self, user: &TestUser) -> Vec<(Uuid, String, String)> {
        sqlx::query_as(
            "SELECT id, kind, inbox FROM federation_deliveries WHERE user_id = $1 AND status IN ('pending', 'retrying') ORDER BY created_at, id",
        )
        .bind(user.id)
        .fetch_all(&self.app.core.db)
        .await
        .unwrap()
    }

    /// Makes every pending delivery of `user`; the kinds sent.
    pub async fn deliver_all(&self, user: &TestUser) -> Vec<String> {
        let mut kinds = Vec::new();
        for (id, kind, _) in self.pending(user).await {
            self.fed.deliver(id).await.unwrap();
            kinds.push(kind);
        }
        kinds
    }

    /// The notes of `user`'s following timeline, newest first.
    pub async fn timeline(&self, user: &TestUser) -> Vec<Value> {
        let page = self.notes("GetFollowingTimeline", user, json!({})).await;
        page["entries"].as_array().cloned().unwrap_or_default().into_iter().map(|entry| entry["note"].clone()).collect()
    }

    /// Makes `timeline_len` count `user`'s following timeline.
    pub fn set_reader(&self, user: &TestUser) {
        *self.reader.lock().unwrap() = Some(user.clone());
    }

    /// How many notes the reader's following timeline holds (first 100).
    pub async fn timeline_len(&self) -> usize {
        let reader = self.reader.lock().unwrap().clone().expect("set_reader first");
        let page = self.notes("GetFollowingTimeline", &reader, json!({ "page": { "limit": 100 } })).await;
        page["entries"].as_array().map_or(0, Vec::len)
    }

    /// `user` follows `name` of `remote`, and its server accepts.
    pub async fn follow_accepted(&self, user: &TestUser, remote: &Remote, name: &str) {
        let account =
            self.rpc("FollowRemoteAccount", Some(user), json!({ "actorUrl": remote.actor(name) })).await.unwrap();
        assert_eq!(account["account"]["followState"], "REMOTE_FOLLOW_STATE_PENDING");
        self.deliver_all(user).await;
        let follow = remote.last_of("Follow");
        assert_eq!(self.send(remote.signed(name, "/ap/inbox", &remote.accept(name, &follow))).await.status, 202);
    }

    pub async fn follower_count(&self, user: &TestUser) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM federation_followers WHERE user_id = $1")
            .bind(user.id)
            .fetch_one(&self.app.core.db)
            .await
            .unwrap()
    }
}

/// What the fake server received.
#[derive(Debug, Clone)]
pub struct Received {
    pub path: String,
    pub headers: HeaderMap,
    pub body: Bytes,
}

impl Received {
    pub fn activity(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap()
    }

    /// Whether the request carries a valid signature by `public_key_pem`.
    pub fn signed_by(&self, public_key_pem: &str) -> bool {
        let origin = format!("http://{}", self.headers["host"].to_str().unwrap());
        SignedRequest::read(
            &Method::POST,
            &origin,
            &self.path,
            None,
            &self.headers,
            Some(&self.body),
            chrono::Utc::now(),
        )
        .is_ok_and(|signed| signed.verify(public_key_pem).is_some())
    }
}

struct RemoteState {
    base: String,
    keys: Mutex<HashMap<String, Arc<SigningKey>>>,
    /// Accounts whose documents show a key other than the one they sign with.
    impostors: Mutex<Vec<String>>,
    /// Accounts whose documents show these (`preferredUsername`, `name`).
    names: Mutex<HashMap<String, (Value, Value)>>,
    received: Mutex<Vec<Received>>,
}

/// An address in 127.0.0.0/8 no other `Remote` of this run has. The tests
/// share one database, and the app keeps what it learns about a server by its
/// host: cached actors and keys, instance policies, counters. A port alone is
/// not enough: once a test's server is gone the kernel may hand its port to
/// the next one, which then has the same actor URLs with new keys, and its
/// signed deliveries are refused while the old key is cached (#801). Linux
/// routes the whole block to `lo`; elsewhere only 127.0.0.1 is there.
fn own_loopback_address() -> Ipv4Addr {
    static NEXT: AtomicU16 = AtomicU16::new(1);
    if !cfg!(target_os = "linux") {
        return Ipv4Addr::LOCALHOST;
    }
    let [high, low] = NEXT.fetch_add(1, Ordering::Relaxed).to_be_bytes();
    Ipv4Addr::new(127, 1, high, low)
}

/// A server of the fediverse on a loopback port: actors with keys, inboxes
/// that record what arrives.
#[derive(Clone)]
pub struct Remote {
    state: Arc<RemoteState>,
}

impl Remote {
    pub async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind((own_loopback_address(), 0)).await.unwrap();
        let address: SocketAddr = listener.local_addr().unwrap();
        let state = Arc::new(RemoteState {
            base: format!("http://{address}"),
            keys: Mutex::default(),
            impostors: Mutex::default(),
            names: Mutex::default(),
            received: Mutex::default(),
        });
        let router = Router::new()
            .route("/users/{name}", get(remote_actor))
            .route("/.well-known/webfinger", get(remote_webfinger))
            .route("/users/{name}/inbox", post(remote_inbox))
            .route("/inbox", post(remote_inbox_shared))
            .with_state(state.clone());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        Self { state }
    }

    pub fn host(&self) -> String {
        self.state.base.trim_start_matches("http://").to_owned()
    }

    pub fn actor(&self, name: &str) -> String {
        format!("{}/users/{name}", self.state.base)
    }

    pub fn key_id(&self, name: &str) -> String {
        format!("{}#main-key", self.actor(name))
    }

    pub fn key(&self, name: &str) -> Arc<SigningKey> {
        self.state
            .keys
            .lock()
            .unwrap()
            .entry(name.to_owned())
            .or_insert_with(|| Arc::new(SigningKey::generate().unwrap()))
            .clone()
    }

    /// From now on the actor's document shows someone else's key.
    pub fn impersonate(&self, name: &str) {
        self.state.impostors.lock().unwrap().push(name.to_owned());
    }

    /// From now on the actor's document shows this username and display name.
    pub fn rename(&self, name: &str, username: Value, display_name: Value) {
        self.state.names.lock().unwrap().insert(name.to_owned(), (username, display_name));
    }

    pub fn received(&self) -> Vec<Received> {
        self.state.received.lock().unwrap().clone()
    }

    pub fn activities(&self) -> Vec<Value> {
        self.received().iter().map(Received::activity).collect()
    }

    /// A signed POST of `activity` to an inbox of the app (`path`), as `name` sends it.
    pub fn signed(&self, name: &str, path: &str, activity: &Value) -> Request<Body> {
        self.signed_at(name, path, activity, chrono::Utc::now())
    }

    pub fn signed_at(
        &self,
        name: &str,
        path: &str,
        activity: &Value,
        at: chrono::DateTime<chrono::Utc>,
    ) -> Request<Body> {
        let body = activity.to_string().into_bytes();
        let url = url::Url::parse(&format!("{HERE}{path}")).unwrap();
        let headers = signatures::sign_request(
            &self.key(name),
            &self.key_id(name),
            &Method::POST,
            &url,
            Some(&body),
            "application/activity+json",
            at,
        )
        .unwrap();
        let mut request = Request::post(path).header("content-type", "application/activity+json");
        for (name, value) in headers {
            request = request.header(name, value);
        }
        request.body(Body::from(body)).unwrap()
    }

    /// The last activity of that type the server received.
    pub fn last_of(&self, kind: &str) -> Value {
        self.activities().into_iter().rev().find(|activity| activity["type"] == kind).expect("received")
    }

    /// `name` accepts a Follow it received.
    pub fn accept(&self, name: &str, follow: &Value) -> Value {
        json!({
            "@context": "https://www.w3.org/ns/activitystreams",
            "id": format!("{}/accepts/{}", self.actor(name), Uuid::now_v7()),
            "type": "Accept",
            "actor": self.actor(name),
            "object": follow,
        })
    }

    /// A public post of `name`'s (`content` is its HTML).
    pub fn note(&self, name: &str, content: &str) -> Value {
        json!({
            "id": format!("{}/statuses/{}", self.actor(name), Uuid::now_v7()),
            "type": "Note",
            "attributedTo": self.actor(name),
            "content": content,
            "published": "2026-11-28T10:00:00Z",
            "url": format!("{}/@{name}/1", self.state.base),
            "to": ["https://www.w3.org/ns/activitystreams#Public"],
            "cc": [format!("{}/followers", self.actor(name))],
        })
    }

    /// `kind` (`Create`, `Update`, `Delete`…) of `object` by `name`.
    pub fn activity(&self, name: &str, kind: &str, object: &Value) -> Value {
        json!({
            "@context": "https://www.w3.org/ns/activitystreams",
            "id": format!("{}/activities/{}", self.actor(name), Uuid::now_v7()),
            "type": kind,
            "actor": self.actor(name),
            "object": object,
        })
    }

    pub fn follow(&self, name: &str, target: &str) -> Value {
        json!({
            "@context": "https://www.w3.org/ns/activitystreams",
            "id": format!("{}/follows/{}", self.actor(name), Uuid::now_v7()),
            "type": "Follow",
            "actor": self.actor(name),
            "object": target,
        })
    }
}

async fn remote_actor(State(state): State<Arc<RemoteState>>, Path(name): Path<String>) -> impl IntoResponse {
    let remote = Remote { state: state.clone() };
    let key = if state.impostors.lock().unwrap().contains(&name) {
        SigningKey::generate().unwrap()
    } else {
        return actor_document(&remote, &name, &remote.key(&name)).into_response();
    };
    actor_document(&remote, &name, &key).into_response()
}

fn actor_document(remote: &Remote, name: &str, key: &SigningKey) -> impl IntoResponse + use<> {
    let actor = remote.actor(name);
    let (username, display_name) = remote
        .state
        .names
        .lock()
        .unwrap()
        .get(name)
        .cloned()
        .unwrap_or_else(|| (json!(name), json!(format!("{name} (remote)"))));
    (
        [("content-type", "application/activity+json")],
        json!({
            "@context": ["https://www.w3.org/ns/activitystreams", "https://w3id.org/security/v1"],
            "id": actor,
            "type": "Person",
            "preferredUsername": username,
            "name": display_name,
            "inbox": format!("{actor}/inbox"),
            "endpoints": { "sharedInbox": format!("{}/inbox", remote.state.base) },
            "url": format!("{}/@{name}", remote.state.base),
            "icon": { "type": "Image", "mediaType": "image/png", "url": format!("{}/avatars/{name}.png", remote.state.base) },
            "summary": "<p>Hello from <a href=\"https://example.org/\">elsewhere</a><script>alert(1)</script></p>",
            "image": { "type": "Image", "mediaType": "image/jpeg", "url": format!("{}/headers/{name}.jpg", remote.state.base) },
            "attachment": [
                { "type": "PropertyValue", "name": "好きなもの", "value": "<a href=\"https://example.org/cats\">猫</a> :wave:" },
                { "type": "PropertyValue", "name": "", "value": "名前のない項目" },
                { "type": "Note", "content": "not a field" },
            ],
            "tag": [
                { "type": "Emoji", "name": ":wave:", "icon": { "type": "Image", "url": format!("{}/emoji/wave.png", remote.state.base) } },
                { "type": "Emoji", "name": ":bad name:", "icon": { "type": "Image", "url": format!("{}/emoji/bad.png", remote.state.base) } },
            ],
            "publicKey": { "id": remote.key_id(name), "owner": actor, "publicKeyPem": key.public_key_pem().unwrap() },
        })
        .to_string(),
    )
}

#[derive(serde::Deserialize)]
struct Finger {
    resource: String,
}

async fn remote_webfinger(
    State(state): State<Arc<RemoteState>>,
    axum::extract::Query(finger): axum::extract::Query<Finger>,
) -> impl IntoResponse {
    let remote = Remote { state: state.clone() };
    let host = remote.host();
    let Some(name) = finger.resource.strip_prefix("acct:").and_then(|acct| acct.strip_suffix(&format!("@{host}")))
    else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if name == "nobody" {
        return StatusCode::NOT_FOUND.into_response();
    }
    (
        [("content-type", "application/jrd+json")],
        json!({
            "subject": finger.resource,
            "links": [{ "rel": "self", "type": "application/activity+json", "href": remote.actor(name) }],
        })
        .to_string(),
    )
        .into_response()
}

async fn remote_inbox(
    State(state): State<Arc<RemoteState>>,
    Path(name): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> StatusCode {
    state.received.lock().unwrap().push(Received { path: format!("/users/{name}/inbox"), headers, body });
    StatusCode::ACCEPTED
}

async fn remote_inbox_shared(State(state): State<Arc<RemoteState>>, headers: HeaderMap, body: Bytes) -> StatusCode {
    state.received.lock().unwrap().push(Received { path: "/inbox".into(), headers, body });
    StatusCode::ACCEPTED
}

/// The app tells servers apart by host, so no two fake servers of a run may share one (#801):
/// their addresses differ, not just their ports (a port is handed out again once freed).
#[cfg(target_os = "linux")]
#[tokio::test]
async fn every_remote_has_a_host_of_its_own() {
    let address = |remote: &Remote| remote.host().rsplit_once(':').unwrap().0.to_owned();
    let (first, second) = (Remote::start().await, Remote::start().await);
    assert_ne!(address(&first), address(&second));
}
