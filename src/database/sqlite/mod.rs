pub mod config;

mod changes;

pub use config::{Config, Location};

use diesel::Connection;
use diesel_async::sync_connection_wrapper::SyncConnectionWrapper;
use diesel_migrations::{EmbeddedMigrations, MigrationHarness, embed_migrations};
use std::sync::Arc;
use tokio::sync::Mutex;

pub struct Sqlite {
    conn: Arc<Mutex<SyncConnectionWrapper<diesel::SqliteConnection>>>,
}

impl Sqlite {
    pub async fn new(cfg: Config) -> anyhow::Result<Self> {
        const MIGRATIONS: EmbeddedMigrations = embed_migrations!("migrations");

        let url = match &cfg.location {
            Location::File { url } => {
                let path = std::path::Path::new(url);
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                url.as_str()
            }
            Location::Memory { url } => url.as_str(),
        };

        let url = url.to_string();
        let conn = tokio::task::spawn_blocking(move || {
            let mut conn = diesel::SqliteConnection::establish(&url)?;
            conn.run_pending_migrations(MIGRATIONS)
                .map_err(|err| anyhow::anyhow!("run migrations: {err}"))?;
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
