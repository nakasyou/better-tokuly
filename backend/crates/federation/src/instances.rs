//! Other servers as a whole (`federation_instances`): what staff decided
//! about each, and the servers one person hides for themselves.
//!
//! A server is known from the first account of it this server stored. Its
//! policy, set by a moderator with a reason (every change is kept in
//! `federation_instance_actions`):
//!
//! - `silence`: its posts and interactions reach only people who follow its
//!   accounts (posts already do; likes, boosts, replies and mentions are
//!   announced only to those people);
//! - `limit`: that, and no new follows either way (its follows are rejected,
//!   ours of its accounts refused); follows that exist stay;
//! - `suspend`: nothing from it is taken (its activities are acknowledged and
//!   dropped before anything is fetched for them), nothing is fetched from or
//!   sent to it, and what there was of it goes: follows both ways, its posts
//!   in the timelines, its interactions with our notes.
//!
//! Hiding a server is one person's: its posts leave their timeline (they no
//! longer read its accounts, though they still follow them) and its
//! interactions are not announced to them.
//!
//! Both hold for the server and its subdomains, up to just below the ICANN
//! public suffix the Public Suffix List gives (through `psl`): a decision
//! about `evil.example` holds for `a.evil.example`, one about `b.co.jp`
//! never for the rest of `co.jp`. An ICANN suffix itself (`co.jp`, `jp`)
//! is not a server and cannot be decided about. The list's private entries
//! (`github.io`, `ngrok-free.app`) are services that hand out names: a
//! decision about the service covers every name it hands out, one about a
//! name it handed out (`alice.github.io`) never another (`bob.github.io`).
use std::time::Duration;

use tokuly_core::prelude::*;
use tokuly_proto::{
    common::PageInfo,
    federation::{Instance, InstanceAction, InstancePolicy},
};

use crate::Federation;

/// Longest reason kept with a decision.
const MAX_REASON_CHARS: usize = 500;
/// Servers one person may hide or show again per hour.
const HIDES_PER_HOUR: u32 = 60;
/// Servers one person may hide at most.
const MAX_HIDDEN: i64 = 1000;

/// What staff decided about a server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Policy {
    None,
    Silence,
    Limit,
    Suspend,
}

impl Policy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Silence => "silence",
            Self::Limit => "limit",
            Self::Suspend => "suspend",
        }
    }

    pub fn parse(text: &str) -> Self {
        match text {
            "silence" => Self::Silence,
            "limit" => Self::Limit,
            "suspend" => Self::Suspend,
            _ => Self::None,
        }
    }

    fn to_proto(self) -> InstancePolicy {
        match self {
            Self::None => InstancePolicy::INSTANCE_POLICY_UNSPECIFIED,
            Self::Silence => InstancePolicy::INSTANCE_POLICY_SILENCE,
            Self::Limit => InstancePolicy::INSTANCE_POLICY_LIMIT,
            Self::Suspend => InstancePolicy::INSTANCE_POLICY_SUSPEND,
        }
    }

    fn from_proto(policy: InstancePolicy) -> Self {
        match policy {
            InstancePolicy::INSTANCE_POLICY_SILENCE => Self::Silence,
            InstancePolicy::INSTANCE_POLICY_LIMIT => Self::Limit,
            InstancePolicy::INSTANCE_POLICY_SUSPEND => Self::Suspend,
            _ => Self::None,
        }
    }

    /// Its interactions reach only people who follow its accounts.
    pub fn reaches_followers_only(self) -> bool {
        self >= Self::Silence
    }

    /// No new follows either way.
    pub fn refuses_follows(self) -> bool {
        self >= Self::Limit
    }
}

#[derive(sqlx::FromRow)]
struct InstanceRow {
    host: String,
    policy: String,
    reason: String,
    first_seen_at: Time,
    last_seen_at: Time,
    policy_changed_at: Option<Time>,
    accounts: i64,
    followers: i64,
    following: i64,
    interactions: i64,
}

#[derive(sqlx::FromRow)]
struct ActionRow {
    id: Uuid,
    host: String,
    staff_id: Option<Uuid>,
    policy_before: String,
    policy_after: String,
    reason: String,
    created_at: Time,
}

/// `host[:port]`, as servers are named here (lowercase, an international
/// name in its `xn--` form, no trailing dot); `None` for anything else.
pub fn normalize_host(text: &str) -> Option<String> {
    let text = text.trim().to_ascii_lowercase();
    let text = text.strip_prefix("https://").or_else(|| text.strip_prefix("http://")).unwrap_or(&text);
    let text = text.strip_suffix('/').unwrap_or(text);
    if text.contains(['@', '/', '?', '#']) {
        return None;
    }
    let host = canonical(&url::Url::parse(&format!("https://{text}/")).ok()?)?;
    host.contains(['.', ':']).then_some(host)
}

/// The authority of `url` with a domain's trailing dots dropped
/// (`evil.example.` is `evil.example`).
fn canonical(url: &url::Url) -> Option<String> {
    let host = url.host_str()?.trim_end_matches('.');
    Some(match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    })
}

/// The names whose policy holds for `host`: the server itself and each
/// domain it is under down to just below its ICANN public suffix
/// (`a.evil.example`, `evil.example`; `a.b.co.jp`, `b.co.jp`, never `co.jp`;
/// `bob.github.io`, `github.io`) — a decision about a server is one about its
/// subdomains too, as on Mastodon and Misskey, so a suspended server cannot
/// come back under another name of its own, nor a service's user under
/// another name of the service.
pub fn covering_hosts(host: &str) -> Vec<String> {
    let Ok(url) = url::Url::parse(&format!("https://{host}/")) else { return vec![host.to_ascii_lowercase()] };
    let Some(url::Host::Domain(domain)) = url.host() else { return canonical(&url).into_iter().collect() };
    let mut hosts: Vec<String> = canonical(&url).filter(|_| url.port().is_some()).into_iter().collect();
    let mut rest = domain.trim_end_matches('.');
    // An ICANN suffix itself covers only itself.
    hosts.push(rest.to_owned());
    while let Some((_, parent)) = rest.split_once('.') {
        if is_icann_suffix(parent) {
            break;
        }
        hosts.push(parent.to_owned());
        rest = parent;
    }
    hosts
}

/// Whether `host` is an ICANN public suffix (`co.jp`, `jp`, `co.uk`): a name
/// under which unrelated people register domains of their own. A name the
/// list does not know is under the default rule (its last label alone).
/// The list's private entries (`github.io`) are services, not suffixes, here.
pub fn is_icann_suffix(host: &str) -> bool {
    let domain = host.trim_end_matches('.').to_ascii_lowercase();
    psl::suffix(domain.as_bytes())
        .is_some_and(|suffix| suffix.as_bytes() == domain.as_bytes() && suffix.typ() != Some(psl::Type::Private))
}

/// A host a staff decision or a person's hiding may name.
fn decidable_host(text: &str) -> AppResult<String> {
    let host =
        normalize_host(text).ok_or_else(|| AppError::invalid("INVALID_HOST", "a server is named by its host"))?;
    ensure!(
        !is_icann_suffix(&host),
        invalid,
        "PUBLIC_SUFFIX",
        "that name is shared by unrelated servers (a public suffix); name the server itself"
    );
    Ok(host)
}

impl Federation {
    /// What staff decided about `host`: the strictest decision about it or
    /// a domain it is under ([`covering_hosts`]).
    pub async fn policy_of(&self, host: &str) -> AppResult<Policy> {
        let policies: Vec<String> = sqlx::query_scalar("SELECT policy FROM federation_instances WHERE host = ANY($1)")
            .bind(covering_hosts(host))
            .fetch_all(&self.core.db)
            .await?;
        Ok(policies.iter().map(|policy| Policy::parse(policy)).max().unwrap_or(Policy::None))
    }

    /// The server of an account was heard from.
    pub(crate) async fn seen(&self, host: &str) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO federation_instances (host) VALUES ($1)
             ON CONFLICT (host) DO UPDATE SET last_seen_at = now()",
        )
        .bind(host)
        .execute(&self.core.db)
        .await?;
        Ok(())
    }

    /// `ListInstances`: servers with a policy (`policy`), or whose name
    /// starts with `query`, most recently heard from first.
    pub(crate) async fn list_instances(
        &self,
        policy: Option<Policy>,
        query: &str,
        page: &Page,
    ) -> AppResult<(Vec<Instance>, PageInfo)> {
        let before: Option<(Time, String)> = page.decode()?;
        let query = query.trim().to_ascii_lowercase();
        let mut rows: Vec<InstanceRow> = sqlx::query_as(
            "SELECT i.host, i.policy, i.reason, i.first_seen_at, i.last_seen_at, i.policy_changed_at,
                    (SELECT count(*) FROM federation_remote_actors a WHERE a.host = i.host) AS accounts,
                    (SELECT count(*) FROM federation_followers f JOIN federation_remote_actors a ON a.uri = f.actor_uri
                     WHERE a.host = i.host) AS followers,
                    (SELECT count(*) FROM federation_following f JOIN federation_remote_actors a ON a.uri = f.actor_uri
                     WHERE a.host = i.host) AS following,
                    (SELECT count(*) FROM federation_interactions x JOIN federation_remote_actors a ON a.uri = x.actor_uri
                     WHERE a.host = i.host) AS interactions
             FROM federation_instances i
             WHERE ($1::text IS NULL OR i.policy = $1)
               AND ($2 = '' OR i.host LIKE $2 || '%')
               AND ($3::timestamptz IS NULL OR (i.last_seen_at, i.host) < ($3, $4))
             ORDER BY i.last_seen_at DESC, i.host DESC LIMIT $5",
        )
        .bind(policy.map(Policy::as_str))
        // Taken literally, as every search: a `_` or `%` typed is that character.
        .bind(tokuly_core::db::like_literal(&query))
        .bind(before.as_ref().map(|(at, _)| *at))
        .bind(before.as_ref().map(|(_, host)| host.clone()))
        .bind(page.fetch())
        .fetch_all(&self.core.db)
        .await?;
        let info = page.finish(&mut rows, |row| (row.last_seen_at, row.host.clone()));
        let instances = rows
            .into_iter()
            .map(|row| Instance {
                host: row.host,
                policy: Policy::parse(&row.policy).to_proto().into(),
                reason: row.reason,
                first_seen_at: ts(row.first_seen_at),
                last_seen_at: ts(row.last_seen_at),
                policy_changed_at: opt_ts(row.policy_changed_at),
                account_count: row.accounts,
                follower_count: row.followers,
                following_count: row.following,
                interaction_count: row.interactions,
                ..Default::default()
            })
            .collect();
        Ok((instances, info))
    }

    /// `SetInstancePolicy`: a moderator's decision about a server, kept with
    /// its reason. Suspending takes what there was of the server away.
    pub(crate) async fn set_policy(
        &self,
        staff_id: Uuid,
        ip: &str,
        host: &str,
        policy: InstancePolicy,
        reason: &str,
    ) -> AppResult<()> {
        let host = decidable_host(host)?;
        ensure!(!self.urls.is_host(&host), invalid, "INVALID_HOST", "that is this server");
        let reason = reason.trim();
        ensure!(
            !reason.is_empty() && reason.chars().count() <= MAX_REASON_CHARS,
            invalid,
            "REASON_REQUIRED",
            "say why, in at most {MAX_REASON_CHARS} characters"
        );
        let policy = Policy::from_proto(policy);
        let mut tx = self.core.db.begin().await?;
        sqlx::query("INSERT INTO federation_instances (host) VALUES ($1) ON CONFLICT DO NOTHING")
            .bind(&host)
            .execute(&mut *tx)
            .await?;
        let before: String = sqlx::query_scalar("SELECT policy FROM federation_instances WHERE host = $1 FOR UPDATE")
            .bind(&host)
            .fetch_one(&mut *tx)
            .await?;
        sqlx::query(
            "UPDATE federation_instances SET policy = $2, reason = $3, policy_changed_at = now() WHERE host = $1",
        )
        .bind(&host)
        .bind(policy.as_str())
        .bind(reason)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO federation_instance_actions (host, staff_id, ip, policy_before, policy_after, reason)
             VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(&host)
        .bind(staff_id)
        .bind(ip)
        .bind(&before)
        .bind(policy.as_str())
        .bind(reason)
        .execute(&mut *tx)
        .await?;
        if policy == Policy::Suspend {
            self.cut_off(&mut tx, &host).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// A suspended server's place here goes: follows both ways (nothing is
    /// sent to it any more), its accounts' posts, its interactions with our
    /// notes (whose counts are put right). Its accounts' records stay, so
    /// their keys need not be fetched to drop what they send.
    async fn cut_off(&self, tx: &mut sqlx::PgConnection, host: &str) -> AppResult<()> {
        // Its accounts under every name of it: subdomains, a trailing dot.
        let mut hosts: Vec<String> =
            sqlx::query_scalar("SELECT DISTINCT host FROM federation_remote_actors WHERE strpos(host, $1) > 0")
                .bind(host)
                .fetch_all(&mut *tx)
                .await?;
        hosts.retain(|name| covering_hosts(name).iter().any(|covering| covering == host));
        hosts.push(host.to_owned());
        let actors: Vec<String> = sqlx::query_scalar("SELECT uri FROM federation_remote_actors WHERE host = ANY($1)")
            .bind(&hosts)
            .fetch_all(&mut *tx)
            .await?;
        let readers: Vec<(Uuid, String)> =
            sqlx::query_as("DELETE FROM federation_following WHERE actor_uri = ANY($1) RETURNING user_id, actor_uri")
                .bind(&actors)
                .fetch_all(&mut *tx)
                .await?;
        for (user_id, actor_uri) in &readers {
            self.timeline().remove_reader(tx, *user_id, Some(actor_uri)).await?;
        }
        sqlx::query("DELETE FROM federation_followers WHERE actor_uri = ANY($1)")
            .bind(&actors)
            .execute(&mut *tx)
            .await?;
        for actor_uri in &actors {
            self.timeline().forget_author(tx, actor_uri).await?;
        }
        self.forget_interactions(tx, &actors).await?;
        // What was waiting to go there does not.
        sqlx::query(
            "UPDATE federation_deliveries SET status = 'cancelled', last_error = 'the server is suspended',
                    next_attempt_at = NULL, completed_at = now()
             WHERE status IN ('pending', 'retrying') AND claimed_at IS NULL AND split_part(inbox, '/', 3) = ANY($1)",
        )
        .bind(&hosts)
        .execute(&mut *tx)
        .await?;
        Ok(())
    }

    /// `ListInstanceActions`: the decisions about servers (`host`: one), newest first.
    pub(crate) async fn instance_actions(&self, host: &str, page: &Page) -> AppResult<(Vec<InstanceAction>, PageInfo)> {
        let before: Option<Uuid> = page.decode()?;
        let host = host.trim().to_ascii_lowercase();
        let mut rows: Vec<ActionRow> = sqlx::query_as(
            "SELECT id, host, staff_id, policy_before, policy_after, reason, created_at FROM federation_instance_actions
             WHERE ($1 = '' OR host = $1) AND ($2::uuid IS NULL OR id < $2)
             ORDER BY id DESC LIMIT $3",
        )
        .bind(&host)
        .bind(before)
        .bind(page.fetch())
        .fetch_all(&self.core.db)
        .await?;
        let info = page.finish(&mut rows, |row| row.id);
        let staff: Vec<Uuid> = rows.iter().filter_map(|row| row.staff_id).collect();
        let people = tokuly_identity::summaries(&self.core, &staff).await?;
        let actions = rows
            .into_iter()
            .map(|row| InstanceAction {
                id: row.id.to_string(),
                host: row.host,
                policy_before: Policy::parse(&row.policy_before).to_proto().into(),
                policy_after: Policy::parse(&row.policy_after).to_proto().into(),
                reason: row.reason,
                staff: row.staff_id.and_then(|id| people.get(&id).cloned()).into(),
                created_at: ts(row.created_at),
                ..Default::default()
            })
            .collect();
        Ok((actions, info))
    }

    /// `HideRemoteServer` (`hidden`) and `UnhideRemoteServer`: the posts of
    /// the accounts of the server and its subdomains leave (or come back to)
    /// the person's timeline; their follows stay. Showing a server again
    /// lifts the hiding of every domain it is under too, and brings back
    /// only accounts nothing else hidden covers.
    pub(crate) async fn set_hidden(&self, user_id: Uuid, host: &str, hidden: bool) -> AppResult<()> {
        let host = decidable_host(host)?;
        self.core
            .cache
            .rate_limit(&format!("federation:hides:{user_id}"), HIDES_PER_HOUR, Duration::from_secs(3600))
            .await?;
        let mut tx = self.core.db.begin().await?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('federation-hidden:' || $1::text, 0))")
            .bind(user_id)
            .execute(&mut *tx)
            .await?;
        // At most `max_following` of them.
        let followed: Vec<crate::remote::RemoteActor> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {columns} FROM federation_following f JOIN federation_remote_actors a ON a.uri = f.actor_uri
             WHERE f.user_id = $1 AND f.state = 'accepted'",
            columns = crate::remote::prefixed_actor_columns("a"),
        )))
        .bind(user_id)
        .fetch_all(&mut *tx)
        .await?;
        let covered = |actor: &crate::remote::RemoteActor, hosts: &[String]| {
            covering_hosts(&actor.host).iter().any(|name| hosts.contains(name))
        };
        if hidden {
            let count: i64 = sqlx::query_scalar("SELECT count(*) FROM federation_hidden_hosts WHERE user_id = $1")
                .bind(user_id)
                .fetch_one(&mut *tx)
                .await?;
            ensure!(count < MAX_HIDDEN, precondition, "HIDDEN_LIMIT_REACHED", "you hide as many servers as you may");
            sqlx::query("INSERT INTO federation_hidden_hosts (user_id, host) VALUES ($1, $2) ON CONFLICT DO NOTHING")
                .bind(user_id)
                .bind(&host)
                .execute(&mut *tx)
                .await?;
            for actor in followed.iter().filter(|actor| covered(actor, std::slice::from_ref(&host))) {
                self.timeline().remove_reader(&mut tx, user_id, Some(&actor.uri)).await?;
            }
        } else {
            let shown: Vec<String> = sqlx::query_scalar(
                "DELETE FROM federation_hidden_hosts WHERE user_id = $1 AND host = ANY($2) RETURNING host",
            )
            .bind(user_id)
            .bind(covering_hosts(&host))
            .fetch_all(&mut *tx)
            .await?;
            let still: Vec<String> = sqlx::query_scalar("SELECT host FROM federation_hidden_hosts WHERE user_id = $1")
                .bind(user_id)
                .fetch_all(&mut *tx)
                .await?;
            for actor in followed.iter().filter(|actor| covered(actor, &shown) && !covered(actor, &still)) {
                self.timeline().add_reader(&mut tx, user_id, &actor.author()).await?;
            }
        }
        tx.commit().await?;
        Ok(())
    }

    /// Whether the owner of `user_id` hides `host` (or a domain it is under).
    pub(crate) async fn hides(&self, conn: &mut sqlx::PgConnection, user_id: Uuid, host: &str) -> AppResult<bool> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM federation_hidden_hosts WHERE user_id = $1 AND host = ANY($2))",
        )
        .bind(user_id)
        .bind(covering_hosts(host))
        .fetch_one(conn)
        .await?)
    }

    /// `ListHiddenRemoteServers`, most recently hidden first.
    pub(crate) async fn hidden_hosts(&self, user_id: Uuid, page: &Page) -> AppResult<(Vec<String>, PageInfo)> {
        let before: Option<(Time, String)> = page.decode()?;
        let mut rows: Vec<(String, Time)> = sqlx::query_as(
            "SELECT host, created_at FROM federation_hidden_hosts WHERE user_id = $1
               AND ($2::timestamptz IS NULL OR (created_at, host) < ($2, $3))
             ORDER BY created_at DESC, host DESC LIMIT $4",
        )
        .bind(user_id)
        .bind(before.as_ref().map(|(at, _)| *at))
        .bind(before.as_ref().map(|(_, host)| host.clone()))
        .bind(page.fetch())
        .fetch_all(&self.core.db)
        .await?;
        let info = page.finish(&mut rows, |(host, at)| (*at, host.clone()));
        Ok((rows.into_iter().map(|(host, _)| host).collect(), info))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn servers_are_named_by_their_host() {
        assert_eq!(normalize_host(" M.Example ").as_deref(), Some("m.example"));
        assert_eq!(normalize_host("https://m.example/").as_deref(), Some("m.example"));
        assert_eq!(normalize_host("127.0.0.1:8080").as_deref(), Some("127.0.0.1:8080"));
        assert_eq!(normalize_host("m.example.").as_deref(), Some("m.example"));
        assert_eq!(normalize_host("m.example:443").as_deref(), Some("m.example"));
        assert_eq!(normalize_host("Bücher.example").as_deref(), Some("xn--bcher-kva.example"));
        for bad in ["", "m example", "m.example/path", "localhost", "@m.example", "u@m.example", "m.example?x"] {
            assert_eq!(normalize_host(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_decision_holds_for_every_name_of_a_server() {
        assert_eq!(covering_hosts("a.evil.example"), ["a.evil.example", "evil.example"]);
        assert_eq!(covering_hosts("A.Evil.Example."), ["a.evil.example", "evil.example"]);
        assert_eq!(covering_hosts("evil.example:8443"), ["evil.example:8443", "evil.example"]);
        assert_eq!(covering_hosts("xn--bcher-kva.example"), ["xn--bcher-kva.example"]);
        // Down to just below the ICANN suffix (the Public Suffix List).
        assert_eq!(covering_hosts("a.b.co.jp"), ["a.b.co.jp", "b.co.jp"]);
        // A private entry is a service: its own name covers its users'.
        assert_eq!(covering_hosts("bob.github.io"), ["bob.github.io", "github.io"]);
        assert_eq!(covering_hosts("x2.ngrok-free.app"), ["x2.ngrok-free.app", "ngrok-free.app"]);
        assert_eq!(
            covering_hosts("m.misskey.example.co.uk"),
            ["m.misskey.example.co.uk", "misskey.example.co.uk", "example.co.uk"]
        );
        assert_eq!(covering_hosts("co.jp"), ["co.jp"]);
        assert_eq!(covering_hosts("127.0.0.1:8080"), ["127.0.0.1:8080"]);
        assert_eq!(covering_hosts("[::1]:8080"), ["[::1]:8080"]);
    }

    #[test]
    fn icann_suffixes_are_no_servers() {
        for suffix in ["co.jp", "jp", "co.uk", "Co.Jp.", "example"] {
            assert!(is_icann_suffix(suffix), "{suffix}");
        }
        for suffix in ["co.jp", "co.uk", "Co.Jp."] {
            assert!(decidable_host(suffix).is_err(), "{suffix}");
        }
        // Private entries are services one may decide about, as their users.
        for server in ["mstdn.jp", "misskey.io", "github.io", "ngrok-free.app", "alice.github.io", "evil.example"] {
            assert!(!is_icann_suffix(server), "{server}");
            assert_eq!(decidable_host(server).unwrap(), server);
        }
    }

    #[test]
    fn policies_grow_stricter() {
        assert!(!Policy::None.reaches_followers_only());
        assert!(Policy::Silence.reaches_followers_only() && !Policy::Silence.refuses_follows());
        assert!(Policy::Limit.refuses_follows() && Policy::Suspend.refuses_follows());
    }
}
