pub mod repo;

use std::path::{Path, PathBuf};

use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};

/// Directory under `%LOCALAPPDATA%` holding all JobPilot local state.
pub fn app_data_dir() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA").expect("LOCALAPPDATA must be set on Windows");
    PathBuf::from(base).join("JobPilot")
}

pub fn db_path() -> PathBuf {
    app_data_dir().join("jobpilot.db")
}

/// Open (creating if needed) the SQLite database at `path`, enable WAL journaling and
/// foreign-key enforcement, and run any pending compile-time-embedded migrations.
pub async fn init_pool_at(path: &Path) -> Result<SqlitePool, sqlx::Error> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(sqlx::Error::Io)?;
    }

    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .foreign_keys(true);

    let pool = SqlitePoolOptions::new()
        .max_connections(5)
        .connect_with(options)
        .await?;

    sqlx::migrate!()
        .run(&pool)
        .await
        .map_err(|e| sqlx::Error::Migrate(Box::new(e)))?;

    Ok(pool)
}

/// Open the production database under `%LOCALAPPDATA%\JobPilot\jobpilot.db`.
pub async fn init_pool() -> Result<SqlitePool, sqlx::Error> {
    init_pool_at(&db_path()).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::Row;

    async fn temp_db_pool() -> (SqlitePool, tempfile::TempDir) {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("jobpilot_test.db");
        let pool = init_pool_at(&path).await.expect("pool should initialize");
        (pool, dir)
    }

    #[tokio::test]
    async fn fresh_database_migrates_successfully() {
        let (pool, _dir) = temp_db_pool().await;
        let row = sqlx::query(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'local_users'",
        )
        .fetch_optional(&pool)
        .await
        .expect("query should succeed");
        assert!(row.is_some());
    }

    #[tokio::test]
    async fn foreign_keys_pragma_is_active() {
        let (pool, _dir) = temp_db_pool().await;
        let row = sqlx::query("PRAGMA foreign_keys")
            .fetch_one(&pool)
            .await
            .expect("pragma query");
        let enabled: i64 = row.get(0);
        assert_eq!(enabled, 1);
    }

    #[tokio::test]
    async fn second_start_does_not_recreate_or_corrupt_schema() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("jobpilot_test.db");

        let pool_a = init_pool_at(&path).await.expect("first init");
        sqlx::query("INSERT INTO local_users (id, password_hash) VALUES ('u1', 'hash')")
            .execute(&pool_a)
            .await
            .expect("insert should succeed");
        pool_a.close().await;

        let pool_b = init_pool_at(&path)
            .await
            .expect("second init should not fail or wipe data");
        let row = sqlx::query("SELECT id FROM local_users WHERE id = 'u1'")
            .fetch_optional(&pool_b)
            .await
            .expect("query should succeed");
        assert!(row.is_some());
    }

    #[tokio::test]
    async fn job_deliveries_identity_key_unique_constraint_rejects_duplicates() {
        let (pool, _dir) = temp_db_pool().await;

        sqlx::query("INSERT INTO companies (id, name, ats_kind, canonical_careers_origin) VALUES ('c1', 'Acme', 'greenhouse', 'https://acme.com')")
            .execute(&pool)
            .await
            .expect("insert company");
        sqlx::query(
            "INSERT INTO jobs (id, company_id, source_ats, external_id, title, description, apply_url, source_url) \
             VALUES ('j1', 'c1', 'greenhouse', 'ext-1', 'Engineer', 'desc', 'https://acme.com/apply', 'https://acme.com/jobs/1')",
        )
        .execute(&pool)
        .await
        .expect("insert job");

        sqlx::query(
            "INSERT INTO job_deliveries (id, job_id, identity_key) VALUES ('d1', 'j1', 'dup-key')",
        )
        .execute(&pool)
        .await
        .expect("first delivery insert should succeed");

        let second = sqlx::query(
            "INSERT INTO job_deliveries (id, job_id, identity_key) VALUES ('d2', 'j1', 'dup-key')",
        )
        .execute(&pool)
        .await;

        assert!(
            second.is_err(),
            "duplicate identity_key must be rejected by the unique index"
        );
    }
}
