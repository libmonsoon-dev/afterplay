pub mod config;

mod changes;

pub use config::{Config, Location};

use anyhow::Context;
use diesel::{Connection, RunQueryDsl};
use diesel_async::sync_connection_wrapper::SyncConnectionWrapper;
use diesel_migrations::{EmbeddedMigrations, MigrationHarness, embed_migrations};
use std::sync::Arc;
use tokio::sync::Mutex;

pub struct Sqlite {
    pub(crate) conn: Arc<Mutex<SyncConnectionWrapper<diesel::SqliteConnection>>>,
}

impl Sqlite {
    pub async fn new(cfg: Config) -> anyhow::Result<Self> {
        const MIGRATIONS: EmbeddedMigrations = embed_migrations!("migrations");

        // `Location::File` stores a `sqlite://` URL for Diesel; use `file_path()`
        // to strip the scheme before creating parent directories on disk.
        let file_path = cfg.file_path();
        if let Some(parent) = file_path.as_deref().and_then(|path| path.parent()) {
            std::fs::create_dir_all(parent)?;
        }
        let url = match &cfg.location {
            Location::File { url } | Location::Memory { url } => url.clone(),
        };
        let location = file_path
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| url.clone());

        let conn = tokio::task::spawn_blocking(move || {
            let mut conn = diesel::SqliteConnection::establish(&url)
                .with_context(|| format!("open database at {location}"))?;
            if let Err(err) = conn.run_pending_migrations(MIGRATIONS) {
                // Without finalizing, dropping the connection panics with "database is
                // locked" and hides the migration error.
                if let Err(finalize_err) =
                    diesel::sql_query("SELECT crsql_finalize()").execute(&mut conn)
                {
                    tracing::warn!(
                        ?finalize_err,
                        "failed to finalize cr-sqlite after a migration error"
                    );
                }
                return Err(anyhow::anyhow!("run migrations: {err}"));
            }
            Ok::<_, anyhow::Error>(conn)
        })
        .await??;

        Ok(Self {
            conn: Arc::new(Mutex::new(SyncConnectionWrapper::new(conn))),
        })
    }

    pub async fn site_id(&self) -> anyhow::Result<Vec<u8>> {
        let mut conn = self.conn.lock().await;
        changes::site_id(&mut conn).await
    }

    pub async fn db_version(&self) -> anyhow::Result<i64> {
        let mut conn = self.conn.lock().await;
        changes::db_version(&mut conn).await
    }

    pub async fn changes_since(
        &self,
        since: i64,
        exclude_site: &[u8],
    ) -> anyhow::Result<Vec<crate::sync::protocol::Change>> {
        let mut conn = self.conn.lock().await;
        let exclude_site = exclude_site.to_vec();
        changes::changes_since(&mut conn, since, &exclude_site).await
    }

    pub async fn apply_changes(
        &self,
        changes: &[crate::sync::protocol::Change],
    ) -> anyhow::Result<usize> {
        let mut conn = self.conn.lock().await;
        let changes = changes.to_vec();
        changes::apply_changes(&mut conn, &changes).await
    }

    pub async fn finalize(&self) -> anyhow::Result<()> {
        let mut conn = self.conn.lock().await;
        changes::finalize(&mut conn).await
    }
}

impl Drop for Sqlite {
    fn drop(&mut self) {
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            tracing::warn!(
                "no tokio runtime available to finalize cr-sqlite before closing the connection"
            );
            return;
        };

        // cr-sqlite keeps prepared statements alive, so `sqlite3_close` returns `SQLITE_BUSY`
        // and diesel panics while dropping the connection. Drop is synchronous, so finalize
        // from a blocking thread and let the connection drop there.
        let conn = Arc::clone(&self.conn);
        let rt = handle.clone();
        handle.spawn_blocking(move || {
            let result = rt.block_on(async move {
                let mut conn = conn.lock().await;
                changes::finalize(&mut conn).await
            });
            if let Err(err) = result {
                tracing::warn!(?err, "failed to finalize cr-sqlite");
            }
        });
    }
}
