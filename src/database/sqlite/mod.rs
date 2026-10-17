pub mod config;

pub use config::{Config, Location};

use diesel::Connection as _;
use diesel_async::pooled_connection::AsyncDieselConnectionManager;
use diesel_async::pooled_connection::deadpool::Pool;
use diesel_async::sync_connection_wrapper::SyncConnectionWrapper;
use diesel_migrations::{EmbeddedMigrations, MigrationHarness, embed_migrations};

pub type Connection = SyncConnectionWrapper<diesel::SqliteConnection>;

pub struct Sqlite {
    pool: Pool<Connection>,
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

        let url_for_migrations = url.to_string();
        let applied: Vec<String> = tokio::task::spawn_blocking(move || {
            let mut conn = diesel::SqliteConnection::establish(&url_for_migrations)?;
            let applied = conn
                .run_pending_migrations(MIGRATIONS)
                .map_err(|err| anyhow::anyhow!("run migrations: {err}"))?
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>();
            Ok::<_, anyhow::Error>(applied)
        })
        .await??;

        if applied.is_empty() {
            tracing::debug!(url = %url, "database is up to date, no pending migrations");
        } else {
            tracing::info!(
                url = %url,
                count = applied.len(),
                migrations = ?applied,
                "applied database migrations"
            );
        }

        let manager = AsyncDieselConnectionManager::<Connection>::new(url);
        let pool = Pool::builder(manager).build()?;
        Ok(Self { pool })
    }
}
