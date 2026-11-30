//! Federation: accounts and their public notes on the fediverse, over
//! ActivityPub (Misskey, Mastodon and the other servers that speak it).
//!
//! The server takes part only when its operator turns it on
//! (`TOKULY_FEDERATION_ENABLED`), and an account only when its owner does
//! (never a minor). An account that federates is an actor others can find
//! by WebFinger and follow; its notes that everyone may see go to its
//! followers' servers as signed deliveries, and nothing else leaves the
//! server. It can follow accounts on other servers too: their public posts
//! then reach its following timeline. `docs/federation.md` is the security model.
//!
//! # For other domains
//!
//! Nothing calls in. The notes it publishes come through [`PublicNotes`],
//! and the posts of accounts elsewhere that people here follow go out
//! through [`RemoteTimeline`]; the server bridges both to the notes domain.
//! It follows the `notes.note.*` events and `identity.user.deleted`.
//!
//! # Map of the crate
//!
//! | module | what lives there |
//! |---|---|
//! | [`keys`] | RSA keys: making, sealing, signing, verifying |
//! | [`signatures`] | HTTP Signatures on requests going out and coming in |
//! | [`documents`] | the URLs and the ActivityPub documents (actors, notes, activities, collections) |
//! | [`notes`] | the bridges to the notes domain |
//! | [`html`] | other servers' HTML as plain text and links |
//! | [`as2`] | ActivityStreams 2.0 as other servers send it: the checks (W3C test documents in CI) and the reading |
//! | `accounts` | who federates, their keys, the settings, turning it on and off |
//! | [`remote`] | other servers: fetching their documents through the egress guard, their actors |
//! | `inbox` | activities other servers post: follows, posts, blocks, deletions |
//! | `following` | following accounts on other servers: lookup, Follow, Undo, blocks |
//! | [`instances`] | other servers as a whole: staff policies (silence, limit, suspend), hiding a server |
//! | `interactions` | likes, boosts, replies and mentions from other servers: counts and notifications |
//! | `publishing` | notes events → Create, Update and Delete for the followers |
//! | `delivery` | the deliveries: signing, sending, retries |
//! | `http` | the plain HTTP endpoints (WebFinger, actors, outbox, inboxes, notes) |
//! | `service`, `admin_svc` | `FederationService` and the staff's `FederationAdminService`, thin handlers |
//! | `reports` | accounts elsewhere as reportable subjects; a moderator's removal suspends one |
//! | `nodeinfo` | NodeInfo 2.1 (`actpub-nodeinfo`): what this server says of itself |
//! | `cleanup`, `workers` | account deletion, the data export; background work |
use std::{ops::Deref, sync::Arc};

use parking_lot::RwLock;
use tokuly_core::{Core, egress};
use tokuly_identity::Identity;

mod accounts;
mod admin_svc;
pub mod as2;
mod cleanup;
pub mod config;
pub mod delivery;
pub mod documents;
pub mod events;
mod following;
pub mod html;
mod http;
mod inbox;
pub mod instances;
mod interactions;
pub mod keys;
mod nodeinfo;
pub mod notes;
mod publishing;
pub mod remote;
mod reports;
mod service;
pub mod signatures;
mod workers;

pub use config::FederationConfig;
pub use delivery::DELIVER_JOB;
pub use notes::{PublicNote, PublicNotes, RemoteAuthor, RemoteEmoji, RemoteImage, RemotePost, RemoteTimeline};

/// The columns this domain seals with the server secret (`tokuly rekey`).
pub const SEALED: &[tokuly_core::rekey::Sealed] = &[
    tokuly_core::rekey::Sealed::bytes("federation_accounts", "private_key", keys::ACCOUNT_KEY_LABEL),
    tokuly_core::rekey::Sealed::bytes("federation_instance_key", "private_key", keys::INSTANCE_KEY_LABEL),
];

pub struct FederationInner {
    pub core: Core,
    pub identity: Identity,
    pub cfg: FederationConfig,
    pub urls: documents::Urls,
    /// Every request to another server goes through it: the egress guard,
    /// no redirects, no proxy, a time limit.
    http: reqwest::Client,
    notes: RwLock<Arc<dyn PublicNotes>>,
    timeline: RwLock<Arc<dyn RemoteTimeline>>,
    /// The server's own key, once loaded (see `accounts`).
    instance_key: tokio::sync::OnceCell<Arc<keys::SigningKey>>,
    /// `tokuly.federation.posts_dropped`: posts over an account's cap (`inbox`).
    dropped_posts: opentelemetry::metrics::Counter<u64>,
    /// `tokuly.federation.deliveries.waiting` (`delivery`), measured by the retry sweep.
    waiting_deliveries: opentelemetry::metrics::Gauge<u64>,
}

/// The federation domain. Cheap to clone.
#[derive(Clone)]
pub struct Federation(Arc<FederationInner>);

impl Deref for Federation {
    type Target = FederationInner;

    fn deref(&self) -> &FederationInner {
        &self.0
    }
}

impl Federation {
    /// Builds the domain and registers its section of the personal data export.
    pub fn new(core: Core, identity: Identity, cfg: FederationConfig) -> anyhow::Result<Self> {
        cfg.validate(core.cfg.is_production())?;
        let http = egress::client_builder(Some(cfg.policy()), cfg.timeout())
            .user_agent(format!("Tokuly/{} (+{})", env!("CARGO_PKG_VERSION"), core.cfg.public_url()))
            .build()
            .map_err(|e| anyhow::anyhow!("federation http client: {e}"))?;
        let federation = Self(Arc::new(FederationInner {
            urls: documents::Urls::new(core.cfg.public_url()),
            http,
            notes: RwLock::new(Arc::new(notes::NoNotes)),
            timeline: RwLock::new(Arc::new(notes::NoTimeline)),
            instance_key: tokio::sync::OnceCell::new(),
            dropped_posts: opentelemetry::global::meter("tokuly")
                .u64_counter("tokuly.federation.posts_dropped")
                .with_description(
                    "Posts from other servers dropped over their account's cap (attribute `cap`: minute, day)",
                )
                .build(),
            waiting_deliveries: opentelemetry::global::meter("tokuly")
                .u64_gauge("tokuly.federation.deliveries.waiting")
                .with_description(
                    "Deliveries to other servers waiting to be sent (attribute `status`: pending, retrying)",
                )
                .build(),
            core,
            identity,
            cfg,
        }));
        federation.core.exporters.register(Arc::new(cleanup::FederationExporter(federation.clone())));
        reports::register(&federation);
        Ok(federation)
    }

    /// Connects the notes domain. Until this is called no note is published.
    pub fn set_public_notes(&self, notes: Arc<dyn PublicNotes>) {
        *self.notes.write() = notes;
    }

    pub(crate) fn notes(&self) -> Arc<dyn PublicNotes> {
        self.notes.read().clone()
    }

    /// Connects the following timelines. Until this is called no post from
    /// another server is taken.
    pub fn set_remote_timeline(&self, timeline: Arc<dyn RemoteTimeline>) {
        *self.timeline.write() = timeline;
    }

    pub(crate) fn timeline(&self) -> Arc<dyn RemoteTimeline> {
        self.timeline.read().clone()
    }

    /// Registers `FederationService` and `FederationAdminService` on the Connect router.
    pub fn register(&self, router: connectrpc::Router) -> connectrpc::Router {
        use tokuly_proto::federation::{FederationAdminServiceExt, FederationServiceExt};
        let router = FederationServiceExt::register(Arc::new(self.clone()), router);
        FederationAdminServiceExt::register(Arc::new(self.clone()), router)
    }

    /// The plain HTTP endpoints other servers call: WebFinger and
    /// everything under `/ap/`. Merge it into the API router (the edge
    /// forwards `/.well-known/webfinger` and `/ap/*` to the API unchanged).
    pub fn http_routes(&self) -> axum::Router {
        http::routes(self.clone())
    }
}
