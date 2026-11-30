//! PostgreSQL pool and migrations.
use std::time::Duration;

use sqlx::{PgPool, postgres::PgPoolOptions};

pub async fn connect(url: &str, max_connections: u32) -> anyhow::Result<PgPool> {
    PgPoolOptions::new()
        .max_connections(max_connections)
        .min_connections(1)
        .acquire_timeout(Duration::from_secs(10))
        .idle_timeout(Duration::from_secs(300))
        .connect(url)
        .await
        .map_err(|e| anyhow::anyhow!("cannot connect to PostgreSQL: {e}"))
}

/// Applies pending migrations from `migrator` (embedded by the server binary). Safe to run from several processes at once
/// (sqlx takes an advisory lock).
pub async fn migrate(pool: &PgPool, migrator: &sqlx::migrate::Migrator) -> anyhow::Result<()> {
    migrator.run(pool).await.map_err(|e| anyhow::anyhow!("database migration failed: {e}"))?;
    Ok(())
}

/// Cheap liveness check for readiness probes.
pub async fn ping(pool: &PgPool) -> bool {
    sqlx::query_scalar::<_, i32>("SELECT 1").fetch_one(pool).await.is_ok()
}

/// `text` matched literally inside a `LIKE` / `ILIKE` pattern: the
/// wildcards `%` and `_` and the escape character `\` (PostgreSQL's default
/// `ESCAPE`) are escaped.
pub fn like_literal(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\\' | '%' | '_') {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}

/// A `LIKE` pattern matching values that contain `text`.
pub fn like_contains(text: &str) -> String {
    format!("%{}%", like_literal(text))
}

/// A `LIKE` pattern matching values that start with `text`.
pub fn like_prefix(text: &str) -> String {
    format!("{}%", like_literal(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn like_wildcards_and_the_escape_are_literal() {
        assert_eq!(like_literal("50%"), "50\\%");
        assert_eq!(like_literal("a_b"), "a\\_b");
        assert_eq!(like_literal("C:\\"), "C:\\\\");
        assert_eq!(like_literal("\\%_"), "\\\\\\%\\_");
        assert_eq!(like_literal("夜に駆ける"), "夜に駆ける");
        assert_eq!(like_contains("100%_達成\\"), "%100\\%\\_達成\\\\%");
        assert_eq!(like_prefix("a_"), "a\\_%");
        assert_eq!(like_contains(""), "%%");
    }
}
