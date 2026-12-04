//! Bootstrap state stores from process configuration.

use std::path::PathBuf;

use super::sqlite_store::SqliteStore;
use super::store::StateStore;
use crate::utils::error::{IronCrewError, Result};

pub(super) async fn open_sqlite(db_path: PathBuf) -> Result<SqliteStore> {
    tokio::task::spawn_blocking(move || {
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
            }
        }
        SqliteStore::new(db_path)
    })
    .await
    .map_err(|error| {
        IronCrewError::Validation(format!(
            "SQLite store blocking task failed during initialization: {error}"
        ))
    })?
}

/// Create a StateStore based on environment configuration.
///
/// `IRONCREW_STORE=json` (local default) — JSON files in the given directory
/// `IRONCREW_STORE=sqlite` — SQLite database
/// `IRONCREW_STORE=postgres` — PostgreSQL 18+ (requires `postgres` feature)
/// `IRONCREW_STORE_PATH=<path>` — path for SQLite db (default: `<default_dir>/ironcrew.db`)
/// `DATABASE_URL=postgres://...` — PostgreSQL connection string
/// `IRONCREW_PG_TABLE_PREFIX=prefix_` — table prefix for shared databases
/// `IRONCREW_DB_POOL_SIZE=10` — max PostgreSQL connections in the pool
/// `IRONCREW_DB_CONNECT_RETRIES=10` — retries (after the first attempt) when the
///   database is unreachable at startup, with exponential backoff
/// `IRONCREW_DB_CONNECT_BACKOFF_MS=1000` — base backoff between connect retries
/// `IRONCREW_INSTANCE_ID=<unique runtime id>` — optional process/pod identity
/// `IRONCREW_RUN_LEASE_TTL_SECONDS=60` — stale-run ownership timeout
///
/// Returns an `Arc` so the same instance can be shared across the crew's
/// `run()`, `conversation()`, and `dialog()` call paths without re-opening
/// the underlying connection/pool.
pub async fn create_store(
    default_dir: std::path::PathBuf,
) -> Result<std::sync::Arc<dyn StateStore>> {
    let store_type = match std::env::var("IRONCREW_STORE") {
        Ok(value) => value,
        Err(std::env::VarError::NotPresent) => "json".into(),
        Err(std::env::VarError::NotUnicode(_)) => {
            return Err(crate::utils::error::IronCrewError::Validation(
                "IRONCREW_STORE must contain valid UTF-8".into(),
            ));
        }
    };

    match store_type.to_lowercase().as_str() {
        "json" => Ok(std::sync::Arc::new(
            super::run_history::JsonFileStore::open(default_dir).await?,
        )),
        "sqlite" => {
            let db_path = std::env::var("IRONCREW_STORE_PATH")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|_| default_dir.join("ironcrew.db"));
            let store = open_sqlite(db_path).await?;
            Ok(std::sync::Arc::new(store))
        }
        #[cfg(feature = "postgres")]
        "postgres" | "postgresql" => {
            let database_url = std::env::var("DATABASE_URL").map_err(|_| {
                crate::utils::error::IronCrewError::Validation(
                    "IRONCREW_STORE=postgres requires DATABASE_URL env var".into(),
                )
            })?;
            let table_prefix = std::env::var("IRONCREW_PG_TABLE_PREFIX").unwrap_or_default();
            let store =
                super::postgres_store::PostgresStore::new(&database_url, &table_prefix).await?;
            Ok(std::sync::Arc::new(store))
        }
        #[cfg(not(feature = "postgres"))]
        "postgres" | "postgresql" => Err(crate::utils::error::IronCrewError::Validation(
            "PostgreSQL backend requires building with --features postgres".into(),
        )),
        other => Err(crate::utils::error::IronCrewError::Validation(format!(
            "Unknown IRONCREW_STORE value '{other}'; expected json, sqlite, or postgres"
        ))),
    }
}
