//! `tokuly rekey`: what was sealed under `TOKULY_SECRET_PREVIOUS` is sealed
//! again under `TOKULY_SECRET`, so that the previous secret can go.
//!
//! Every domain lists the columns it seals ([`Sealed`], a `SEALED` constant
//! of its crate); the server binary hands them all to [`rekey`]. A row is
//! rewritten only if it is still the row that was read, and read again if
//! not, so the command may run while the servers do: what they seal
//! meanwhile is under the new secret already.
//!
//! Keyed hashes of secrets that are not stored (API tokens, client
//! secrets) cannot be computed again: they are accepted under the previous
//! secret while it is set, and rewritten when used.
use sqlx::PgPool;

use crate::keys::{Keys, b64url, b64url_decode};

/// A column holding values made with [`Keys::seal`].
#[derive(Debug, Clone, Copy)]
pub struct Sealed {
    pub table: &'static str,
    pub column: &'static str,
    pub label: Label,
    /// `bytea`, or base64url in a `text` column.
    pub text: bool,
    /// A column with [`Keys::token_hash`] of the plaintext, written again too.
    pub hash: Option<&'static str>,
    /// Columns with [`Keys::token_hash`] of a credential inside the
    /// plaintext (a sealed record that carries it), written again too.
    pub hashes: &'static [Hashed],
}

/// A column of [`Keys::token_hash`] of a credential that the sealed
/// plaintext holds, so that `tokuly rekey` can compute it again.
#[derive(Debug, Clone, Copy)]
pub struct Hashed {
    pub column: &'static str,
    /// The credential, read out of the plaintext; `None` when it is not
    /// there (the row is then left as it is and counted as kept).
    pub credential: fn(&[u8]) -> Option<String>,
}

/// The label a column's values are sealed with.
#[derive(Debug, Clone, Copy)]
pub enum Label {
    Fixed(&'static str),
    /// An SQL expression over the row (one label per row).
    Sql(&'static str),
}

impl Sealed {
    /// A `bytea` column sealed with `label`.
    pub const fn bytes(table: &'static str, column: &'static str, label: &'static str) -> Self {
        Self { table, column, label: Label::Fixed(label), text: false, hash: None, hashes: &[] }
    }

    /// A `text` column of base64url sealed with `label`.
    pub const fn text(table: &'static str, column: &'static str, label: &'static str) -> Self {
        Self { text: true, ..Self::bytes(table, column, label) }
    }

    /// With a column of the plaintext's keyed hash, rewritten along.
    pub const fn hashed(self, hash: &'static str) -> Self {
        Self { hash: Some(hash), ..self }
    }

    /// With columns of the keyed hashes of credentials inside the plaintext,
    /// rewritten along.
    pub const fn hashed_by(self, hashes: &'static [Hashed]) -> Self {
        Self { hashes, ..self }
    }

    fn label_sql(&self) -> String {
        match self.label {
            Label::Fixed(label) => format!("'{}'", label.replace('\'', "''")),
            Label::Sql(sql) => sql.to_owned(),
        }
    }
}

/// What the core seals: console secrets (`settings::store`).
pub const SEALED: &[Sealed] = &[Sealed {
    table: "server_settings",
    column: "sealed",
    label: Label::Sql("'settings/' || section || '.' || key"),
    text: false,
    hash: None,
    hashes: &[],
}];

/// What [`rekey`] did to one column.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Rekeyed {
    /// Sealed again under the current secret.
    pub resealed: u64,
    /// Opens with neither secret (it was sealed under some other one): left as it is.
    pub unopened: u64,
    /// Opens with the previous secret but stays under it: a credential inside
    /// could not be read, or its keyed hash under the current secret is
    /// another row's already. Lost once `TOKULY_SECRET_PREVIOUS` goes.
    pub kept: u64,
}

/// Passes over a column before [`rekey`] gives up.
const PASSES: usize = 10;

/// Seals again under the current secret every value of `column` that only
/// the previous secret opens.
///
/// A pass reads the column in one statement, so it meets every row once
/// whatever the servers write meanwhile. A row that changed before its turn
/// is not written over: the next pass reads it again. It ends with the pass
/// that left nothing under the previous secret.
pub async fn rekey(db: &PgPool, keys: &Keys, column: &Sealed) -> anyhow::Result<Rekeyed> {
    anyhow::ensure!(keys.has_previous(), "TOKULY_SECRET_PREVIOUS is not set: there is nothing to seal again");
    let mut done = Rekeyed::default();
    for _ in 0..PASSES {
        let pass = pass(db, keys, column).await?;
        done.resealed += pass.resealed;
        done.unopened = pass.unopened;
        done.kept = pass.kept;
        if pass.left == 0 {
            return Ok(done);
        }
    }
    anyhow::bail!(
        "{}.{}: values are still sealed under the previous secret after {PASSES} passes: \
         is a server still running without the new TOKULY_SECRET?",
        column.table,
        column.column
    )
}

/// What one pass over a column found.
struct Pass {
    resealed: u64,
    unopened: u64,
    kept: u64,
    /// Under the previous secret still: the row changed before it was written.
    left: u64,
}

async fn pass(db: &PgPool, keys: &Keys, column: &Sealed) -> anyhow::Result<Pass> {
    use futures::TryStreamExt as _;
    let Sealed { table, column: name, text, hash, hashes, .. } = *column;
    let stored = if text { format!("{name}::text") } else { format!("encode({name}, 'base64')") };
    let select = format!(
        "SELECT ctid::text, {label}, {stored} FROM {table} WHERE {name} IS NOT NULL",
        label = column.label_sql()
    );
    // Values travel as text: base64url as stored, or base64 of the bytes.
    let (new, old) = if text { ("$1", "$2") } else { ("decode($1, 'base64')", "decode($2, 'base64')") };
    // The hash columns follow as $4, $5…: the plaintext's own, then the credentials'.
    let and_hash: String = hash
        .into_iter()
        .chain(hashes.iter().map(|hashed| hashed.column))
        .enumerate()
        .map(|(i, hash)| format!(", {hash} = ${}", i + 4))
        .collect();
    let update = format!("UPDATE {table} SET {name} = {new}{and_hash} WHERE ctid = $3::tid AND {name} = {old}");
    let mut pass = Pass { resealed: 0, unopened: 0, kept: 0, left: 0 };
    let mut rows = sqlx::query_as::<_, (String, String, String)>(sqlx::AssertSqlSafe(select)).fetch(db);
    while let Some((ctid, label, encoded)) = rows.try_next().await? {
        let sealed = if text { b64url_decode(&encoded) } else { base64_decode(&encoded) };
        let Some(sealed) = sealed else {
            pass.unopened += 1;
            continue;
        };
        let Some(plain) = keys.open_previous(&label, &sealed) else {
            pass.unopened += u64::from(keys.open(&label, &sealed).is_none());
            continue;
        };
        let Some(credentials) = hashes.iter().map(|hashed| (hashed.credential)(&plain)).collect::<Option<Vec<_>>>()
        else {
            pass.kept += 1;
            continue;
        };
        let resealed = keys.seal(&label, &plain);
        let resealed = if text { b64url(&resealed) } else { base64_encode(&resealed) };
        let mut query = sqlx::query(sqlx::AssertSqlSafe(update.clone())).bind(resealed).bind(encoded).bind(ctid);
        if hash.is_some() {
            query = query.bind(keys.token_hash(std::str::from_utf8(&plain)?));
        }
        for credential in &credentials {
            query = query.bind(keys.token_hash(credential));
        }
        match query.execute(db).await {
            Ok(done) if done.rows_affected() == 0 => pass.left += 1,
            Ok(done) => pass.resealed += done.rows_affected(),
            // A keyed hash under the current secret that another row holds
            // (two user codes that differ only in the secret they were hashed
            // with): this row stays as it was, the others are still moved.
            Err(sqlx::Error::Database(e)) if e.is_unique_violation() => pass.kept += 1,
            Err(e) => return Err(e.into()),
        }
    }
    Ok(pass)
}

fn base64_decode(encoded: &str) -> Option<Vec<u8>> {
    use base64::Engine as _;
    // PostgreSQL's `encode(…, 'base64')` breaks lines every 76 characters.
    let joined: String = encoded.split_whitespace().collect();
    base64::engine::general_purpose::STANDARD.decode(joined).ok()
}

fn base64_encode(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}
