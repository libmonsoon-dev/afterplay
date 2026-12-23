use anyhow::Result;
use async_trait::async_trait;
use diesel::prelude::*;
use diesel_async::RunQueryDsl;

use crate::database::repository::traits::SettingsRepo;
use crate::database::sqlite::Sqlite;
use crate::settings_keys::SettingsKey;

#[derive(Clone)]
pub struct SettingsRepoImpl {
    db: std::sync::Arc<Sqlite>,
}

impl SettingsRepoImpl {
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
impl SettingsRepo for SettingsRepoImpl {
    async fn get(&self, key: SettingsKey) -> Result<Option<serde_json::Value>> {
        let mut conn = self.db.conn.lock().await;
        let result = diesel::sql_query("SELECT value FROM settings WHERE key = ?")
            .bind::<diesel::sql_types::Text, _>(key)
            .get_result::<ValueRow>(&mut *conn)
            .await;
        match result {
            Ok(r) => Ok(Some(serde_json::from_str(&r.value)?)),
            Err(diesel::result::Error::NotFound) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    async fn set(&self, key: SettingsKey, value: serde_json::Value) -> Result<()> {
        let value_str = serde_json::to_string(&value)?;
        self.set_string(key, value_str).await
    }

    async fn get_string(&self, key: SettingsKey) -> Result<Option<String>> {
        let mut conn = self.db.conn.lock().await;
        let result = diesel::sql_query("SELECT value FROM settings WHERE key = ?")
            .bind::<diesel::sql_types::Text, _>(key)
            .get_result::<ValueRow>(&mut *conn)
            .await;
        match result {
            Ok(r) => Ok(Some(r.value)),
            Err(diesel::result::Error::NotFound) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    async fn set_string(&self, key: SettingsKey, value: String) -> Result<()> {
        let mut conn = self.db.conn.lock().await;
        diesel::sql_query(
            "INSERT INTO settings (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )
        .bind::<diesel::sql_types::Text, _>(key)
        .bind::<diesel::sql_types::Text, _>(value)
        .execute(&mut *conn)
        .await?;
        Ok(())
    }
}
