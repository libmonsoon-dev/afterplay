use anyhow::Result;
use async_trait::async_trait;
use diesel::prelude::*;
use diesel_async::RunQueryDsl;

use crate::database::repository::traits::LocalSettingsRepo;
use crate::database::sqlite::Sqlite;
use crate::settings_keys::LocalSettingsKey;

#[derive(Clone)]
pub struct LocalSettingsRepoImpl {
    db: std::sync::Arc<Sqlite>,
}

impl LocalSettingsRepoImpl {
    pub fn new(db: std::sync::Arc<Sqlite>) -> Self {
        Self { db }
    }
}

#[derive(QueryableByName)]
struct ValueRow {
    #[diesel(sql_type = diesel::sql_types::Text)]
    value: String,
}

#[async_trait]
impl LocalSettingsRepo for LocalSettingsRepoImpl {
    async fn get_string(&self, key: LocalSettingsKey) -> Result<Option<String>> {
        let mut conn = self.db.conn.lock().await;
        let result = diesel::sql_query("SELECT value FROM local_settings WHERE key = ?")
            .bind::<diesel::sql_types::Text, _>(key)
            .get_result::<ValueRow>(&mut *conn)
            .await;
        match result {
            Ok(r) => Ok(Some(r.value)),
            Err(diesel::result::Error::NotFound) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    async fn set_string(&self, key: LocalSettingsKey, value: String) -> Result<()> {
        let mut conn = self.db.conn.lock().await;
        diesel::sql_query(
            "INSERT INTO local_settings (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )
        .bind::<diesel::sql_types::Text, _>(key)
        .bind::<diesel::sql_types::Text, _>(value)
        .execute(&mut *conn)
        .await?;
        Ok(())
    }
}
