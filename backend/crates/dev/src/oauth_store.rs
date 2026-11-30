//! The persistence of the OAuth authorization server: `oauth-as`'s
//! [`Storage`] over PostgreSQL (`migrations/2402_dev_oauth_store.sql`).
//!
//! The protocol is the library's; this file only keeps its records, to the
//! contract `oauth_as::store` states and `oauth_as::storage_conformance`
//! checks (`tests/oauth_store.rs`). Three rules carry the weight:
//!
//! - **No credential is stored readable.** A row is keyed by the keyed hash
//!   of its credential (`Keys::token_hash`, looked up under the previous
//!   secret too) and holds the whole record sealed (`Keys::seal`, listed in
//!   [`SEALED`] for `tokuly rekey`), because a record can carry other
//!   credentials as well: a spent code remembers the tokens it bought.
//! - **Single use is one statement.** Every `take_*` is a `DELETE …
//!   RETURNING`, so the database picks the one winner; every
//!   compare-and-swap reads the row `FOR UPDATE` and writes it in the same
//!   transaction.
//! - **A revocation cannot be undone by a write in flight.** Revocations
//!   record a barrier in the transaction that removes the records; every
//!   write a barrier could refuse checks for one in its own transaction.
//!   The two are serialized by advisory locks on the identities a barrier
//!   names: writers take them shared, revocations exclusive, always in the
//!   order client, family, consent (the scheme of the unpublished
//!   `oauth-as-postgres`, whose store keeps credentials in the clear and so
//!   is not used as such).
//!
//! Nothing here may panic: the library catches no unwind, and a panic
//! between a take and its write-back disarms replay and reuse detection.
use std::{
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use oauth_as::{
    Client, ClientId, DeviceGrant, DeviceGrantState,
    authorization::{AuthorizationCodeRecord, AuthorizationCodeState},
    consent::ConsentRecord,
    device::normalize_user_code,
    store::{RevocationWindow, Storage, StorageError, WriteOutcome},
    token::{IssuedToken, RefreshTokenRecord},
};
use serde::{Serialize, de::DeserializeOwned};
use sqlx::{PgConnection, PgPool, Postgres, Transaction};
use tokuly_core::{
    keys::Keys,
    rekey::{Hashed, Sealed},
};

/// The tables of sealed records, each with its seal label.
const DEVICE_GRANTS: (&str, &str) = ("dev_oauth_device_grants", "oauth/device-grant");
const CODES: (&str, &str) = ("dev_oauth_codes", "oauth/code");
const ACCESS_TOKENS: (&str, &str) = ("dev_oauth_access_tokens", "oauth/access-token");
const REFRESH_TOKENS: (&str, &str) = ("dev_oauth_refresh_tokens", "oauth/refresh-token");

/// The sealed columns of the store (`tokuly rekey`). The keys of the rows
/// are keyed hashes of the credentials the records hold, so `rekey` computes
/// them again from the records: once the previous secret is gone, a row it
/// did not touch could not be found.
pub(crate) const SEALED: [Sealed; 4] = [
    Sealed::bytes(DEVICE_GRANTS.0, "sealed", DEVICE_GRANTS.1).hashed_by(&[
        Hashed { column: "code_hash", credential: |record| member(record, "device_code") },
        Hashed {
            column: "user_code_hash",
            credential: |record| member(record, "user_code").map(|code| normalize_user_code(&code)),
        },
    ]),
    Sealed::bytes(CODES.0, "sealed", CODES.1)
        .hashed_by(&[Hashed { column: "code_hash", credential: |record| member(record, "code") }]),
    Sealed::bytes(ACCESS_TOKENS.0, "sealed", ACCESS_TOKENS.1)
        .hashed_by(&[Hashed { column: "token_hash", credential: |record| member(record, "access_token") }]),
    Sealed::bytes(REFRESH_TOKENS.0, "sealed", REFRESH_TOKENS.1)
        .hashed_by(&[Hashed { column: "token_hash", credential: |record| member(record, "refresh_token") }]),
];

/// A string member of a record as the store seals it (JSON).
fn member(record: &[u8], name: &str) -> Option<String> {
    let record: serde_json::Value = serde_json::from_slice(record).ok()?;
    record.get(name)?.as_str().map(str::to_owned)
}

/// Rows one sweep statement removes at a time, so that a large backlog never
/// holds one long lock.
const SWEEP_BATCH: i64 = 1000;
/// The index that holds one consent record per application and person (migration 2405).
const ONE_CONSENT_PER_PAIR: &str = "dev_oauth_consents_one_per_pair";

#[derive(Clone)]
pub struct OAuthStore {
    db: PgPool,
    keys: Keys,
}

impl OAuthStore {
    pub fn new(db: PgPool, keys: Keys) -> Self {
        Self { db, keys }
    }

    /// The keyed hashes a credential may be stored under: the current
    /// secret's first, then the previous one's.
    fn hashes(&self, secret: &str) -> Vec<String> {
        self.keys.token_hashes(secret)
    }

    fn seal<T: Serialize>(&self, (_, label): (&str, &str), record: &T) -> Result<Vec<u8>, StorageError> {
        let json = serde_json::to_vec(record).map_err(|_| StorageError::new(format!("{label}: cannot encode")))?;
        Ok(self.keys.seal(label, &json))
    }

    fn open<T: DeserializeOwned>(&self, (_, label): (&str, &str), sealed: &[u8]) -> Result<T, StorageError> {
        let json = self
            .keys
            .open(label, sealed)
            .ok_or_else(|| StorageError::new(format!("{label}: sealed under neither secret")))?;
        serde_json::from_slice(&json).map_err(|_| StorageError::new(format!("{label}: cannot decode")))
    }

    fn open_row<T: DeserializeOwned>(
        &self,
        table: (&str, &str),
        row: Option<Vec<u8>>,
    ) -> Result<Option<T>, StorageError> {
        row.map(|sealed| self.open(table, &sealed)).transpose()
    }

    async fn begin(&self) -> Result<Transaction<'static, Postgres>, StorageError> {
        self.db.begin().await.map_err(db)
    }

    /// Removes and returns the record a credential stands for, in one statement.
    async fn take<T: DeserializeOwned>(
        &self,
        table: (&str, &str),
        key: &str,
        secret: &str,
    ) -> Result<Option<T>, StorageError> {
        let sealed: Option<Vec<u8>> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {} WHERE {key} = ANY($1) RETURNING sealed",
            table.0
        )))
        .bind(self.hashes(secret))
        .fetch_optional(&self.db)
        .await
        .map_err(db)?;
        self.open_row(table, sealed)
    }

    async fn get<T: DeserializeOwned>(
        &self,
        table: (&str, &str),
        key: &str,
        secret: &str,
    ) -> Result<Option<T>, StorageError> {
        let sealed: Option<Vec<u8>> =
            sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT sealed FROM {} WHERE {key} = ANY($1)", table.0)))
                .bind(self.hashes(secret))
                .fetch_optional(&self.db)
                .await
                .map_err(db)?;
        self.open_row(table, sealed)
    }

    async fn write_token(&self, tx: &mut PgConnection, token: &IssuedToken) -> Result<(), StorageError> {
        let hashes = self.hashes(&token.access_token);
        sqlx::query("DELETE FROM dev_oauth_access_tokens WHERE token_hash = ANY($1)")
            .bind(&hashes)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        sqlx::query(
            "INSERT INTO dev_oauth_access_tokens (token_hash, client_id, subject, family_id, expires_at_ns, granted_at_ns, sealed)
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(&hashes[0])
        .bind(token.client_id.as_str())
        .bind(token.subject.as_deref())
        .bind(token.family_id.as_deref())
        .bind(nanos(token.expires_at))
        .bind(nanos(token.grant_established_at))
        .bind(self.seal(ACCESS_TOKENS, token)?)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
        Ok(())
    }

    async fn write_refresh(&self, tx: &mut PgConnection, record: &RefreshTokenRecord) -> Result<(), StorageError> {
        let hashes = self.hashes(&record.refresh_token);
        sqlx::query("DELETE FROM dev_oauth_refresh_tokens WHERE token_hash = ANY($1)")
            .bind(&hashes)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        sqlx::query(
            "INSERT INTO dev_oauth_refresh_tokens (token_hash, client_id, subject, family_id, expires_at_ns, granted_at_ns, sealed)
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(&hashes[0])
        .bind(record.client_id.as_str())
        .bind(record.subject.as_deref())
        .bind(&record.family_id)
        .bind(record.expires_at.map(nanos))
        .bind(nanos(record.grant_established_at))
        .bind(self.seal(REFRESH_TOKENS, record)?)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
        Ok(())
    }

    /// Writes a device grant under its current hash, replacing the row it had
    /// under any secret. A user code another grant holds fails the insert.
    async fn write_device_grant(&self, tx: &mut PgConnection, grant: &DeviceGrant) -> Result<(), StorageError> {
        let hashes = self.hashes(&grant.device_code);
        sqlx::query("DELETE FROM dev_oauth_device_grants WHERE code_hash = ANY($1)")
            .bind(&hashes)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        let approved_subject = match &grant.state {
            DeviceGrantState::Approved { subject } => Some(subject.as_str()),
            DeviceGrantState::Pending | DeviceGrantState::Denied => None,
        };
        sqlx::query(
            "INSERT INTO dev_oauth_device_grants (code_hash, user_code_hash, client_id, approved_subject, expires_at_ns, sealed)
             VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(&hashes[0])
        .bind(self.keys.token_hash(&normalize_user_code(&grant.user_code)))
        .bind(grant.client_id.as_str())
        .bind(approved_subject)
        .bind(nanos(grant.expires_at))
        .bind(self.seal(DEVICE_GRANTS, grant)?)
        .execute(&mut *tx)
        .await
        .map_err(|e| match &e {
            sqlx::Error::Database(d) if d.constraint() == Some("dev_oauth_device_grants_user_code_hash_key") => {
                StorageError::new("the user code is already held by another device grant")
            }
            _ => db(e),
        })?;
        Ok(())
    }

    async fn write_code(&self, tx: &mut PgConnection, record: &AuthorizationCodeRecord) -> Result<(), StorageError> {
        let hashes = self.hashes(&record.code);
        sqlx::query("DELETE FROM dev_oauth_codes WHERE code_hash = ANY($1)")
            .bind(&hashes)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        sqlx::query(
            "INSERT INTO dev_oauth_codes (code_hash, client_id, subject, expires_at_ns, sealed) VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(&hashes[0])
        .bind(record.client_id.as_str())
        .bind(&record.subject)
        .bind(nanos(record.expires_at))
        .bind(self.seal(CODES, record)?)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
        Ok(())
    }
}

/// What a revocation removed: how many records, and the keyed hashes of the
/// access tokens among them (what the API token verifier caches answers by).
#[derive(Debug, Default)]
pub struct Removed {
    pub records: u64,
    pub access_tokens: Vec<String>,
    /// For a client: whether its registration was there.
    pub existed: bool,
}

impl Removed {
    fn add(&mut self, other: Removed) {
        self.records += other.records;
        self.access_tokens.extend(other.access_tokens);
    }
}

/// Deletes `table`'s rows matching `condition` (over `$1`, `$2`) on `tx`.
async fn remove_where(
    tx: &mut PgConnection,
    table: &str,
    condition: &str,
    first: &str,
    second: Option<&str>,
) -> Result<Removed, StorageError> {
    let statement = format!("DELETE FROM {table} WHERE {condition} RETURNING {}", key_column(table));
    let mut query = sqlx::query_scalar::<_, String>(sqlx::AssertSqlSafe(statement)).bind(first);
    if let Some(second) = second {
        query = query.bind(second);
    }
    let keys = query.fetch_all(&mut *tx).await.map_err(db)?;
    let records = keys.len() as u64;
    let access_tokens = if table == ACCESS_TOKENS.0 { keys } else { Vec::new() };
    Ok(Removed { records, access_tokens, existed: false })
}

/// Under the pair's lock, the consent-scope barrier for a client and a
/// person, then their tokens, codes and approved device grants: what a
/// withdrawal removes (with or without a consent record).
async fn remove_pair(
    tx: &mut PgConnection,
    client_id: &str,
    subject: &str,
    window: RevocationWindow,
) -> Result<Removed, StorageError> {
    lock_exclusive(tx, &scope_key("consent", client_id, subject)).await?;
    record_barrier(tx, "consent", client_id, "", subject, window).await?;
    let mut removed = Removed::default();
    for (table, column) in [
        (ACCESS_TOKENS.0, "subject"),
        (REFRESH_TOKENS.0, "subject"),
        (CODES.0, "subject"),
        (DEVICE_GRANTS.0, "approved_subject"),
    ] {
        let condition = format!("client_id = $1 AND {column} = $2");
        removed.add(remove_where(tx, table, &condition, client_id, Some(subject)).await?);
    }
    Ok(removed)
}

fn key_column(table: &str) -> &'static str {
    if table == ACCESS_TOKENS.0 || table == REFRESH_TOKENS.0 { "token_hash" } else { "code_hash" }
}

impl OAuthStore {
    /// [`Storage::revoke_token_family`], telling which access tokens went.
    pub async fn revoke_family(&self, family_id: &str, window: RevocationWindow) -> Result<Removed, StorageError> {
        reject_empty("family_id", family_id)?;
        let mut tx = self.begin().await?;
        lock_exclusive(&mut tx, &scope_key("family", family_id, "")).await?;
        record_barrier(&mut tx, "family", "", family_id, "", window).await?;
        let mut removed = Removed::default();
        for table in [ACCESS_TOKENS.0, REFRESH_TOKENS.0] {
            removed.add(remove_where(&mut tx, table, "family_id = $1", family_id, None).await?);
        }
        tx.commit().await.map_err(db)?;
        Ok(removed)
    }

    /// [`Storage::delete_client`], telling which access tokens went.
    pub async fn remove_client(&self, client_id: &str, window: RevocationWindow) -> Result<Removed, StorageError> {
        reject_empty("client_id", client_id)?;
        let mut tx = self.begin().await?;
        lock_exclusive(&mut tx, &scope_key("client", client_id, "")).await?;
        // Recorded whether or not the client is still there: an issuance in
        // flight holds a `Client` it read before either deletion.
        record_barrier(&mut tx, "client", client_id, "", "", window).await?;
        let mut removed = Removed::default();
        for table in [ACCESS_TOKENS.0, REFRESH_TOKENS.0, CODES.0, DEVICE_GRANTS.0] {
            removed.add(remove_where(&mut tx, table, "client_id = $1", client_id, None).await?);
        }
        // Its consents too: a client provisioned again under the same ID asks again.
        sqlx::query("DELETE FROM dev_oauth_consents WHERE client_id = $1")
            .bind(client_id)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        removed.existed = sqlx::query("DELETE FROM dev_oauth_clients WHERE client_id = $1")
            .bind(client_id)
            .execute(&mut *tx)
            .await
            .map_err(db)?
            .rows_affected()
            > 0;
        tx.commit().await.map_err(db)?;
        Ok(removed)
    }

    /// [`Storage::revoke_consent`]: the consent record goes, with the
    /// consent-scope barrier, so that a grant made before `window.recorded_at`
    /// mints nothing more, and every token, code and approved device grant of
    /// its application for its person. `existed`: whether there was a record
    /// (a second withdrawal finds none and records nothing).
    pub async fn withdraw(&self, consent_id: &str, window: RevocationWindow) -> Result<Removed, StorageError> {
        let mut tx = self.begin().await?;
        let pair: Option<(String, String)> =
            sqlx::query_as("SELECT client_id, subject FROM dev_oauth_consents WHERE consent_id = $1 FOR UPDATE")
                .bind(consent_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(db)?;
        let Some((client_id, subject)) = pair else { return Ok(Removed::default()) };
        // Refused before anything goes: the barrier names the pair.
        reject_empty("client_id", &client_id)?;
        reject_empty("subject", &subject)?;
        sqlx::query("DELETE FROM dev_oauth_consents WHERE consent_id = $1")
            .bind(consent_id)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        let mut removed = remove_pair(&mut tx, &client_id, &subject, window).await?;
        removed.existed = true;
        tx.commit().await.map_err(db)?;
        Ok(removed)
    }

    /// Writes a consent record under its ID, keeping Tokuly's columns of a
    /// record that is widened. `false` when the pair holds another record
    /// (`dev_oauth_consents_one_per_pair`): nothing is written, and `tx` is
    /// done for.
    async fn write_consent(&self, tx: &mut PgConnection, record: &ConsentRecord) -> Result<bool, StorageError> {
        let json = serde_json::to_value(record).map_err(|_| StorageError::new("consent: cannot encode"))?;
        let written = sqlx::query(
            "INSERT INTO dev_oauth_consents (consent_id, client_id, subject, granted_at_ns, record) VALUES ($1, $2, $3, $4, $5)
             ON CONFLICT (consent_id) DO UPDATE SET
                 client_id = EXCLUDED.client_id, subject = EXCLUDED.subject,
                 granted_at_ns = EXCLUDED.granted_at_ns, record = EXCLUDED.record",
        )
        .bind(record.consent_id.as_ref())
        .bind(record.client_id.as_str())
        .bind(record.subject.as_ref())
        .bind(nanos(record.granted_at))
        .bind(json)
        .execute(&mut *tx)
        .await;
        match written {
            Ok(_) => Ok(true),
            Err(sqlx::Error::Database(e)) if e.constraint() == Some(ONE_CONSENT_PER_PAIR) => Ok(false),
            Err(e) => Err(db(e)),
        }
    }

    /// The live consent of a pair: the latest granted.
    async fn live_consent(
        &self,
        tx: &mut PgConnection,
        client_id: &str,
        subject: &str,
        lock: bool,
    ) -> Result<Option<ConsentRecord>, StorageError> {
        let statement = format!(
            "SELECT record FROM dev_oauth_consents WHERE client_id = $1 AND subject = $2
             ORDER BY granted_at_ns DESC, consent_id DESC LIMIT 1{}",
            if lock { " FOR UPDATE" } else { "" }
        );
        let record: Option<serde_json::Value> = sqlx::query_scalar(sqlx::AssertSqlSafe(statement))
            .bind(client_id)
            .bind(subject)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db)?;
        record.map(decode_consent).transpose()
    }

    /// Erases what is held for a deleted account. No barrier: whatever a
    /// write in flight brings back acts for an account that is gone, which
    /// the API token verifier refuses.
    pub async fn remove_subject(&self, subject: &str) -> Result<Removed, StorageError> {
        reject_empty("subject", subject)?;
        let mut tx = self.begin().await?;
        let mut removed = Removed::default();
        for (table, column) in [
            (ACCESS_TOKENS.0, "subject"),
            (REFRESH_TOKENS.0, "subject"),
            (CODES.0, "subject"),
            (DEVICE_GRANTS.0, "approved_subject"),
        ] {
            removed.add(remove_where(&mut tx, table, &format!("{column} = $1"), subject, None).await?);
        }
        sqlx::query("DELETE FROM dev_oauth_consents WHERE subject = $1")
            .bind(subject)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        tx.commit().await.map_err(db)?;
        Ok(removed)
    }

    /// What [`Self::withdraw`] does for a consent, for a client and person
    /// with none to name: a mini app's sign-ins, when the person withdraws
    /// the mini app. Under the pair's lock it records the consent-scope
    /// barrier, so a code or a refresh issued before `window.recorded_at`
    /// mints nothing more (a redemption in flight included), and removes the
    /// pair's tokens, codes and approved device grants.
    pub async fn revoke_client_subject(
        &self,
        client_id: &str,
        subject: &str,
        window: RevocationWindow,
    ) -> Result<Removed, StorageError> {
        reject_empty("client_id", client_id)?;
        reject_empty("subject", subject)?;
        let mut tx = self.begin().await?;
        let removed = remove_pair(&mut tx, client_id, subject, window).await?;
        tx.commit().await.map_err(db)?;
        Ok(removed)
    }

    /// Revokes every refresh family with a token granted at or before
    /// `granted_before` (`tokuly sessions revoke-all`), a few hundred
    /// families at a time.
    pub async fn revoke_granted_before(
        &self,
        granted_before: SystemTime,
        window: RevocationWindow,
    ) -> Result<Removed, StorageError> {
        let mut removed = Removed::default();
        loop {
            let families: Vec<String> = sqlx::query_scalar(
                "SELECT DISTINCT family_id FROM (
                     SELECT family_id FROM dev_oauth_refresh_tokens WHERE granted_at_ns <= $1
                     UNION SELECT family_id FROM dev_oauth_access_tokens WHERE family_id IS NOT NULL AND granted_at_ns <= $1
                 ) f LIMIT 500",
            )
            .bind(nanos(granted_before))
            .fetch_all(&self.db)
            .await
            .map_err(db)?;
            if families.is_empty() {
                return Ok(removed);
            }
            for family in families {
                removed.add(self.revoke_family(&family, window).await?);
            }
        }
    }

    /// The keyed hashes of the live access tokens of a client, of a person,
    /// or of a client for a person.
    pub async fn access_tokens_of(
        &self,
        client_id: Option<&str>,
        subject: Option<&str>,
    ) -> Result<Vec<String>, StorageError> {
        sqlx::query_scalar(
            "SELECT token_hash FROM dev_oauth_access_tokens
             WHERE ($1::text IS NULL OR client_id = $1) AND ($2::text IS NULL OR subject = $2) AND expires_at_ns > $3",
        )
        .bind(client_id)
        .bind(subject)
        .bind(nanos(SystemTime::now()))
        .fetch_all(&self.db)
        .await
        .map_err(db)
    }

    /// The grant behind a refresh token, without touching it: what the HTTP
    /// edge checks before the library redeems it.
    pub async fn refresh_subject(&self, refresh_token: &str) -> Result<Option<Holder>, StorageError> {
        Ok(self.get::<RefreshTokenRecord>(REFRESH_TOKENS, "token_hash", refresh_token).await?.map(|record| Holder {
            client_id: record.client_id.as_str().to_owned(),
            subject: record.subject,
            scope: record.scope,
        }))
    }

    /// The person and client behind an authorization code, without touching it.
    pub async fn code_subject(&self, code: &str) -> Result<Option<Holder>, StorageError> {
        Ok(self.get::<AuthorizationCodeRecord>(CODES, "code_hash", code).await?.map(|record| Holder {
            client_id: record.client_id.as_str().to_owned(),
            subject: Some(record.subject),
            scope: record.scope,
        }))
    }
}

/// Who holds a code or a refresh token, and for what: what the token
/// endpoint checks before the library spends it.
pub struct Holder {
    pub client_id: String,
    pub subject: Option<String>,
    pub scope: oauth_as::scope::ScopeSet,
}

// ───────────────────────────── revocation barriers ─────────────────────────────

/// The advisory-lock name of one identity a barrier can name. The lengths
/// keep `("a:b", "c")` and `("a", "b:c")` apart.
fn scope_key(scope: &str, first: &str, second: &str) -> String {
    format!("dev-oauth/{scope}:{}:{first}:{}:{second}", first.len(), second.len())
}

/// The identities a barrier could refuse a record by, client first: a writer
/// holding the family or consent lock while it waits for the client one
/// would close a cycle with `delete_client` and a consent withdrawal.
fn barrier_keys(client_id: &str, family_id: Option<&str>, subject: Option<&str>) -> Vec<String> {
    let mut keys = vec![scope_key("client", client_id, "")];
    keys.extend(family_id.map(|family| scope_key("family", family, "")));
    keys.extend(subject.map(|subject| scope_key("consent", client_id, subject)));
    keys
}

/// Held by a guarded write until its transaction ends; one statement per
/// key, so the order is the one [`barrier_keys`] gives.
async fn lock_shared(tx: &mut PgConnection, keys: &[String]) -> Result<(), StorageError> {
    for key in keys {
        sqlx::query("SELECT pg_advisory_xact_lock_shared(hashtextextended($1, 0))")
            .bind(key)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
    }
    Ok(())
}

/// Taken by a revocation before it records its barrier.
async fn lock_exclusive(tx: &mut PgConnection, key: &str) -> Result<(), StorageError> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(key)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    Ok(())
}

/// Records a barrier on the revocation's own transaction, so that it commits
/// with the removals. A second revocation of the same identity widens it.
async fn record_barrier(
    tx: &mut PgConnection,
    scope: &str,
    client_id: &str,
    family_id: &str,
    subject: &str,
    window: RevocationWindow,
) -> Result<(), StorageError> {
    sqlx::query(
        "INSERT INTO dev_oauth_revocation_barriers (scope, client_id, family_id, subject, recorded_at_ns, expires_at_ns)
         VALUES ($1, $2, $3, $4, $5, $6)
         ON CONFLICT (scope, client_id, family_id, subject) DO UPDATE SET
             recorded_at_ns = GREATEST(dev_oauth_revocation_barriers.recorded_at_ns, EXCLUDED.recorded_at_ns),
             expires_at_ns = GREATEST(dev_oauth_revocation_barriers.expires_at_ns, EXCLUDED.expires_at_ns)",
    )
    .bind(scope)
    .bind(client_id)
    .bind(family_id)
    .bind(subject)
    .bind(nanos(window.recorded_at))
    .bind(nanos(window.until))
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    Ok(())
}

/// Whether a barrier refuses a record of this client, family and subject
/// whose grant was established at `established`. A family barrier refuses
/// always (rotation writes into an existing family); a client or consent one
/// only grants made before it, so that a re-approval or a re-provisioned
/// client is served. A client barrier whose client is gone refuses always.
/// An expired barrier still refuses: its deadline is when it may be swept.
async fn barrier_covers(
    tx: &mut PgConnection,
    client_id: &str,
    family_id: Option<&str>,
    subject: Option<&str>,
    established: SystemTime,
) -> Result<bool, StorageError> {
    sqlx::query_scalar(
        "SELECT EXISTS (
             SELECT 1 FROM dev_oauth_revocation_barriers WHERE
                 (scope = 'client' AND client_id = $1 AND family_id = '' AND subject = ''
                     AND (recorded_at_ns >= $4 OR NOT EXISTS (SELECT 1 FROM dev_oauth_clients WHERE client_id = $1)))
              OR (scope = 'family' AND client_id = '' AND family_id = $2 AND subject = '')
              OR (scope = 'consent' AND client_id = $1 AND family_id = '' AND subject = $3 AND recorded_at_ns >= $4)
         )",
    )
    .bind(client_id)
    // '' never matches a stored barrier: every scope is non-empty.
    .bind(family_id.unwrap_or(""))
    .bind(subject.unwrap_or(""))
    .bind(nanos(established))
    .fetch_one(&mut *tx)
    .await
    .map_err(db)
}

/// Takes the shared locks for a record and tells whether a barrier refuses it.
async fn guard(
    tx: &mut PgConnection,
    client_id: &str,
    family_id: Option<&str>,
    subject: Option<&str>,
    established: SystemTime,
) -> Result<bool, StorageError> {
    lock_shared(tx, &barrier_keys(client_id, family_id, subject)).await?;
    barrier_covers(tx, client_id, family_id, subject, established).await
}

fn reject_empty(what: &str, value: &str) -> Result<(), StorageError> {
    if value.is_empty() {
        return Err(StorageError::new(format!("a revocation needs a non-empty {what}")));
    }
    Ok(())
}

// ───────────────────────────── the trait ─────────────────────────────

impl Storage for OAuthStore {
    async fn get_client(&self, client_id: &ClientId) -> Result<Option<Arc<Client>>, StorageError> {
        let record: Option<serde_json::Value> =
            sqlx::query_scalar("SELECT record FROM dev_oauth_clients WHERE client_id = $1")
                .bind(client_id.as_str())
                .fetch_optional(&self.db)
                .await
                .map_err(db)?;
        record.map(|record| decode_client(record).map(Arc::new)).transpose()
    }

    async fn put_client(&self, client: Client) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT INTO dev_oauth_clients (client_id, record) VALUES ($1, $2)
             ON CONFLICT (client_id) DO UPDATE SET record = EXCLUDED.record",
        )
        .bind(client.client_id.as_str())
        .bind(encode_client(&client)?)
        .execute(&self.db)
        .await
        .map_err(db)?;
        Ok(())
    }

    async fn compare_and_swap_client(&self, expected: &Client, updated: Client) -> Result<bool, StorageError> {
        // An UPDATE cannot create the row: a deleted client stays deleted.
        let done = sqlx::query("UPDATE dev_oauth_clients SET record = $3 WHERE client_id = $1 AND record = $2")
            .bind(updated.client_id.as_str())
            .bind(encode_client(expected)?)
            .bind(encode_client(&updated)?)
            .execute(&self.db)
            .await
            .map_err(db)?;
        Ok(done.rows_affected() == 1)
    }

    async fn delete_client(&self, client_id: &ClientId, window: RevocationWindow) -> Result<bool, StorageError> {
        Ok(self.remove_client(client_id.as_str(), window).await?.existed)
    }

    async fn put_device_grant(&self, grant: DeviceGrant) -> Result<(), StorageError> {
        let mut tx = self.begin().await?;
        self.write_device_grant(&mut tx, &grant).await?;
        tx.commit().await.map_err(db)
    }

    async fn get_device_grant(&self, device_code: &str) -> Result<Option<DeviceGrant>, StorageError> {
        self.get(DEVICE_GRANTS, "code_hash", device_code).await
    }

    async fn find_device_grant_by_user_code(
        &self,
        normalized_user_code: &str,
    ) -> Result<Option<DeviceGrant>, StorageError> {
        self.get(DEVICE_GRANTS, "user_code_hash", normalized_user_code).await
    }

    async fn take_device_grant(&self, device_code: &str) -> Result<Option<DeviceGrant>, StorageError> {
        // The user code goes with the row: it is a column of it.
        self.take(DEVICE_GRANTS, "code_hash", device_code).await
    }

    async fn compare_and_swap_device_grant(
        &self,
        expected: &DeviceGrantState,
        updated: DeviceGrant,
    ) -> Result<bool, StorageError> {
        let mut tx = self.begin().await?;
        let current: Option<Vec<u8>> =
            sqlx::query_scalar("SELECT sealed FROM dev_oauth_device_grants WHERE code_hash = ANY($1) FOR UPDATE")
                .bind(self.hashes(&updated.device_code))
                .fetch_optional(&mut *tx)
                .await
                .map_err(db)?;
        let current: Option<DeviceGrant> = self.open_row(DEVICE_GRANTS, current)?;
        if current.is_none_or(|current| current.state != *expected) {
            return Ok(false);
        }
        self.write_device_grant(&mut tx, &updated).await?;
        tx.commit().await.map_err(db)?;
        Ok(true)
    }

    async fn put_authorization_code(&self, record: AuthorizationCodeRecord) -> Result<(), StorageError> {
        let mut tx = self.begin().await?;
        self.write_code(&mut tx, &record).await?;
        tx.commit().await.map_err(db)
    }

    async fn compare_and_swap_authorization_code(
        &self,
        expected: &AuthorizationCodeState,
        updated: AuthorizationCodeRecord,
    ) -> Result<bool, StorageError> {
        let mut tx = self.begin().await?;
        let current: Option<Vec<u8>> =
            sqlx::query_scalar("SELECT sealed FROM dev_oauth_codes WHERE code_hash = ANY($1) FOR UPDATE")
                .bind(self.hashes(&updated.code))
                .fetch_optional(&mut *tx)
                .await
                .map_err(db)?;
        let current: Option<AuthorizationCodeRecord> = self.open_row(CODES, current)?;
        if current.is_none_or(|current| current.state != *expected) {
            return Ok(false);
        }
        self.write_code(&mut tx, &updated).await?;
        tx.commit().await.map_err(db)?;
        Ok(true)
    }

    async fn take_authorization_code(&self, code: &str) -> Result<Option<AuthorizationCodeRecord>, StorageError> {
        self.take(CODES, "code_hash", code).await
    }

    async fn put_token(&self, token: IssuedToken) -> Result<WriteOutcome, StorageError> {
        let mut tx = self.begin().await?;
        let (client, family, subject) =
            (token.client_id.as_str(), token.family_id.as_deref(), token.subject.as_deref());
        if guard(&mut tx, client, family, subject, token.grant_established_at).await? {
            return Ok(WriteOutcome::RefusedRevoked);
        }
        self.write_token(&mut tx, &token).await?;
        tx.commit().await.map_err(db)?;
        Ok(WriteOutcome::Applied)
    }

    async fn get_token(&self, access_token: &str) -> Result<Option<Arc<IssuedToken>>, StorageError> {
        Ok(self.get(ACCESS_TOKENS, "token_hash", access_token).await?.map(Arc::new))
    }

    async fn delete_token(&self, access_token: &str) -> Result<(), StorageError> {
        sqlx::query("DELETE FROM dev_oauth_access_tokens WHERE token_hash = ANY($1)")
            .bind(self.hashes(access_token))
            .execute(&self.db)
            .await
            .map_err(db)?;
        Ok(())
    }

    async fn put_refresh_token(&self, record: RefreshTokenRecord) -> Result<WriteOutcome, StorageError> {
        let mut tx = self.begin().await?;
        let (client, subject) = (record.client_id.as_str(), record.subject.as_deref());
        if guard(&mut tx, client, Some(&record.family_id), subject, record.grant_established_at).await? {
            return Ok(WriteOutcome::RefusedRevoked);
        }
        self.write_refresh(&mut tx, &record).await?;
        tx.commit().await.map_err(db)?;
        Ok(WriteOutcome::Applied)
    }

    async fn get_refresh_token(&self, refresh_token: &str) -> Result<Option<Arc<RefreshTokenRecord>>, StorageError> {
        Ok(self.get(REFRESH_TOKENS, "token_hash", refresh_token).await?.map(Arc::new))
    }

    async fn rotate_refresh_token(
        &self,
        expected: &RefreshTokenRecord,
        spent: &RefreshTokenRecord,
        access: &IssuedToken,
        next: Option<&RefreshTokenRecord>,
    ) -> Result<bool, StorageError> {
        let mut tx = self.begin().await?;
        let (client, subject) = (expected.client_id.as_str(), expected.subject.as_deref());
        if guard(&mut tx, client, Some(&expected.family_id), subject, expected.grant_established_at).await? {
            return Ok(false);
        }
        let current: Option<Vec<u8>> =
            sqlx::query_scalar("SELECT sealed FROM dev_oauth_refresh_tokens WHERE token_hash = ANY($1) FOR UPDATE")
                .bind(self.hashes(&expected.refresh_token))
                .fetch_optional(&mut *tx)
                .await
                .map_err(db)?;
        let current: Option<RefreshTokenRecord> = self.open_row(REFRESH_TOKENS, current)?;
        if current.as_ref() != Some(expected) {
            return Ok(false);
        }
        self.write_refresh(&mut tx, spent).await?;
        self.write_token(&mut tx, access).await?;
        if let Some(next) = next {
            self.write_refresh(&mut tx, next).await?;
        }
        tx.commit().await.map_err(db)?;
        Ok(true)
    }

    async fn take_refresh_token(&self, refresh_token: &str) -> Result<Option<RefreshTokenRecord>, StorageError> {
        self.take(REFRESH_TOKENS, "token_hash", refresh_token).await
    }

    async fn revoke_token_family(&self, family_id: &str, window: RevocationWindow) -> Result<u64, StorageError> {
        Ok(self.revoke_family(family_id, window).await?.records)
    }

    async fn put_consent(&self, record: ConsentRecord) -> Result<(), StorageError> {
        let mut tx = self.begin().await?;
        if !self.write_consent(&mut tx, &record).await? {
            return Err(StorageError::new("consent: the pair holds another record"));
        }
        tx.commit().await.map_err(db)
    }

    async fn compare_and_swap_consent(
        &self,
        expected: Option<&ConsentRecord>,
        updated: ConsentRecord,
    ) -> Result<bool, StorageError> {
        let mut tx = self.begin().await?;
        // One writer per pair at a time: the comparison is against the pair's
        // live record, which a creation (no row yet to lock) also changes.
        lock_exclusive(&mut tx, &scope_key("consent-write", updated.client_id.as_str(), &updated.subject)).await?;
        let live = self.live_consent(&mut tx, updated.client_id.as_str(), &updated.subject, true).await?;
        if live.as_ref() != expected {
            return Ok(false);
        }
        // Under the lock nobody else creates the pair's record; should a
        // writer that does not take it (`put_consent`) have done so since
        // the read, the comparison is lost like any other.
        if !self.write_consent(&mut tx, &updated).await? {
            return Ok(false);
        }
        tx.commit().await.map_err(db)?;
        Ok(true)
    }

    async fn get_consent(&self, consent_id: &str) -> Result<Option<Arc<ConsentRecord>>, StorageError> {
        let record: Option<serde_json::Value> =
            sqlx::query_scalar("SELECT record FROM dev_oauth_consents WHERE consent_id = $1")
                .bind(consent_id)
                .fetch_optional(&self.db)
                .await
                .map_err(db)?;
        Ok(record.map(decode_consent).transpose()?.map(Arc::new))
    }

    async fn find_consent(
        &self,
        client_id: &ClientId,
        subject: &str,
    ) -> Result<Option<Arc<ConsentRecord>>, StorageError> {
        let mut connection = self.db.acquire().await.map_err(db)?;
        Ok(self.live_consent(&mut connection, client_id.as_str(), subject, false).await?.map(Arc::new))
    }

    async fn consents_for_subject(&self, subject: &str) -> Result<Vec<Arc<ConsentRecord>>, StorageError> {
        let records: Vec<serde_json::Value> =
            sqlx::query_scalar("SELECT record FROM dev_oauth_consents WHERE subject = $1 ORDER BY listed_id")
                .bind(subject)
                .fetch_all(&self.db)
                .await
                .map_err(db)?;
        records.into_iter().map(|record| decode_consent(record).map(Arc::new)).collect()
    }

    async fn revoke_consent(&self, consent_id: &str, window: RevocationWindow) -> Result<u64, StorageError> {
        Ok(self.withdraw(consent_id, window).await?.records)
    }

    async fn sweep_expired(&self, now: SystemTime) -> Result<u64, StorageError> {
        let mut removed = 0;
        for table in [DEVICE_GRANTS.0, CODES.0, ACCESS_TOKENS.0, REFRESH_TOKENS.0, "dev_oauth_revocation_barriers"] {
            // A refresh chain without an absolute lifetime has NULL here and is never swept.
            let statement = format!(
                "DELETE FROM {table} WHERE ctid IN (
                     SELECT ctid FROM {table} WHERE expires_at_ns <= $1 LIMIT $2 FOR UPDATE SKIP LOCKED)"
            );
            loop {
                let batch = sqlx::query(sqlx::AssertSqlSafe(statement.clone()))
                    .bind(nanos(now))
                    .bind(SWEEP_BATCH)
                    .execute(&self.db)
                    .await
                    .map_err(db)?
                    .rows_affected();
                removed += batch;
                if batch < SWEEP_BATCH as u64 {
                    break;
                }
            }
        }
        Ok(removed)
    }
}

fn decode_consent(record: serde_json::Value) -> Result<ConsentRecord, StorageError> {
    serde_json::from_value(record).map_err(|_| StorageError::new("consent: cannot decode"))
}

fn encode_client(client: &Client) -> Result<serde_json::Value, StorageError> {
    serde_json::to_value(client).map_err(|_| StorageError::new("client: cannot encode"))
}

fn decode_client(record: serde_json::Value) -> Result<Client, StorageError> {
    serde_json::from_value(record).map_err(|_| StorageError::new("client: cannot decode"))
}

/// What the logs get of a database failure; never a bound value.
fn db(error: sqlx::Error) -> StorageError {
    StorageError::new(format!("dev oauth store: {error}"))
}

/// Nanoseconds since the epoch, saturating; before the epoch is negative.
fn nanos(at: SystemTime) -> i64 {
    match at.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_nanos()).unwrap_or(i64::MAX),
        Err(before) => i64::try_from(before.duration().as_nanos()).map_or(i64::MIN, |n| -n),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn the_client_lock_is_taken_first() {
        for (family, subject) in [(None, None), (Some("f"), None), (None, Some("s")), (Some("f"), Some("s"))] {
            assert_eq!(barrier_keys("c", family, subject)[0], scope_key("client", "c", ""));
        }
        assert_eq!(barrier_keys("c", Some("f"), Some("s")).len(), 3);
    }

    #[test]
    fn lock_names_do_not_collide_across_separators() {
        assert_ne!(scope_key("consent", "a:b", "c"), scope_key("consent", "a", "b:c"));
    }

    #[test]
    fn instants_keep_their_order() {
        let epoch = UNIX_EPOCH;
        assert_eq!(nanos(epoch), 0);
        assert_eq!(nanos(epoch + Duration::from_nanos(1)), 1);
        assert_eq!(nanos(epoch - Duration::from_secs(1)), -1_000_000_000);
        assert!(nanos(SystemTime::now()) < nanos(SystemTime::now() + Duration::from_nanos(1)));
    }
}
