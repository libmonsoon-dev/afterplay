use std::path::{Path, PathBuf};

use anyhow::Context;
use diesel::connection::Connection as _;
use diesel_migrations::{EmbeddedMigrations, MigrationHarness, embed_migrations};

pub const MIGRATIONS: EmbeddedMigrations = embed_migrations!("migrations");

pub const DATABASE_PATH_ENV: &str = "AFTERPLAY_DATABASE_URL";

const DB_FILE_NAME: &str = "afterplay.sqlite";

pub type Connection =
    diesel_async::sync_connection_wrapper::SyncConnectionWrapper<diesel::SqliteConnection>;

pub type ConnectionManager =
    diesel_async::pooled_connection::AsyncDieselConnectionManager<Connection>;

pub type Pool = diesel_async::pooled_connection::deadpool::Pool<Connection>;

pub fn database_path() -> PathBuf {
    if let Ok(path) = std::env::var(DATABASE_PATH_ENV) {
        return PathBuf::from(path);
    }

    let base = dirs::data_dir().unwrap_or_else(std::env::temp_dir);
    base.join("afterplay").join(DB_FILE_NAME)
}

pub async fn connect(path: &Path) -> anyhow::Result<Pool> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .with_context(|| format!("create database directory {parent:?}"))?;
    }

    let manager = ConnectionManager::new(path.to_string_lossy().into_owned());
    let pool = Pool::builder(manager).build()?;
    Ok(pool)
}

pub async fn run_migrations(path: &Path) -> anyhow::Result<()> {
    let path = path.to_string_lossy().into_owned();
    let applied = tokio::task::spawn_blocking({
        let path = path.clone();
        move || {
            let mut conn = diesel::SqliteConnection::establish(&path)?;
            let applied = conn
                .run_pending_migrations(MIGRATIONS)
                .map_err(|err| anyhow::anyhow!("run migrations: {err}"))?
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>();
            Ok::<_, anyhow::Error>(applied)
        }
    })
    .await??;

    if applied.is_empty() {
        tracing::debug!(path, "database is up to date, no pending migrations");
    } else {
        tracing::info!(
            path,
            count = applied.len(),
            migrations = ?applied,
            "applied database migrations"
        );
    }
    Ok(())
}
