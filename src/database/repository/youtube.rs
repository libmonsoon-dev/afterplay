use anyhow::Result;
use async_trait::async_trait;
use diesel::prelude::*;
use diesel_async::RunQueryDsl;

use crate::database::repository::traits::{YoutubeChannel, YoutubeRepo, YoutubeVideo};
use crate::database::sqlite::Sqlite;

#[derive(Clone)]
pub struct YoutubeRepoImpl {
    db: std::sync::Arc<Sqlite>,
}

impl YoutubeRepoImpl {
    pub fn new(db: std::sync::Arc<Sqlite>) -> Self {
        Self { db }
    }
}

#[async_trait]
impl YoutubeRepo for YoutubeRepoImpl {
    async fn replace_subscriptions(&self, channel_ids: &[String]) -> Result<()> {
        let mut conn = self.db.conn.lock().await;
        diesel::sql_query("DELETE FROM youtube_subscriptions")
            .execute(&mut *conn)
            .await?;
        for channel_id in channel_ids {
            diesel::sql_query(
                "INSERT OR IGNORE INTO youtube_subscriptions (channel_id) VALUES (?)",
            )
            .bind::<diesel::sql_types::Text, _>(channel_id)
            .execute(&mut *conn)
            .await?;
        }
        Ok(())
    }

    async fn upsert_channels(&self, channels: &[YoutubeChannel]) -> Result<()> {
        let mut conn = self.db.conn.lock().await;
        let now = chrono::Utc::now().timestamp();
        for channel in channels {
            diesel::sql_query(
                "INSERT INTO youtube_channels (channel_id, title, thumbnail_url, uploads_playlist_id, updated_at) VALUES (?, ?, ?, ?, ?) ON CONFLICT(channel_id) DO UPDATE SET title = excluded.title, thumbnail_url = excluded.thumbnail_url, uploads_playlist_id = COALESCE(excluded.uploads_playlist_id, youtube_channels.uploads_playlist_id), updated_at = excluded.updated_at",
            )
            .bind::<diesel::sql_types::Text, _>(&channel.channel_id)
            .bind::<diesel::sql_types::Nullable<diesel::sql_types::Text>, _>(&channel.title)
            .bind::<diesel::sql_types::Nullable<diesel::sql_types::Text>, _>(&channel.thumbnail_url)
            .bind::<diesel::sql_types::Nullable<diesel::sql_types::Text>, _>(&channel.uploads_playlist_id)
            .bind::<diesel::sql_types::BigInt, _>(now)
            .execute(&mut *conn)
            .await?;
        }
        Ok(())
    }

    async fn get_channel(&self, channel_id: &str) -> Result<Option<YoutubeChannel>> {
        let mut conn = self.db.conn.lock().await;
        let result = diesel::sql_query(
            "SELECT channel_id, title, thumbnail_url, uploads_playlist_id FROM youtube_channels WHERE channel_id = ?",
        )
        .bind::<diesel::sql_types::Text, _>(channel_id)
        .get_result::<YoutubeChannelRow>(&mut *conn)
        .await;
        match result {
            Ok(row) => Ok(Some(YoutubeChannel {
                channel_id: row.channel_id,
                title: row.title,
                thumbnail_url: row.thumbnail_url,
                uploads_playlist_id: row.uploads_playlist_id,
            })),
            Err(diesel::result::Error::NotFound) => Ok(None),
            Err(err) => Err(err.into()),
        }
    }

    async fn get_all_subscribed_channel_ids(&self) -> Result<Vec<String>> {
        let mut conn = self.db.conn.lock().await;
        let results: Vec<ChannelIdRow> = diesel::sql_query(
            "SELECT channel_id FROM youtube_subscriptions ORDER BY created_at, channel_id",
        )
        .load(&mut *conn)
        .await?;
        Ok(results.into_iter().map(|r| r.channel_id).collect())
    }

    async fn insert_missing_videos(&self, videos: &[YoutubeVideo]) -> Result<usize> {
        let mut conn = self.db.conn.lock().await;
        let mut inserted = 0;
        let now = chrono::Utc::now().timestamp();
        for video in videos {
            let result = diesel::sql_query(
                "INSERT OR IGNORE INTO youtube_videos (video_id, channel_id, title, thumbnail_url, published_at, fetched_at) VALUES (?, ?, ?, ?, ?, ?)",
            )
            .bind::<diesel::sql_types::Text, _>(&video.video_id)
            .bind::<diesel::sql_types::Text, _>(&video.channel_id)
            .bind::<diesel::sql_types::Text, _>(&video.title)
            .bind::<diesel::sql_types::Nullable<diesel::sql_types::Text>, _>(&video.thumbnail_url)
            .bind::<diesel::sql_types::Nullable<diesel::sql_types::BigInt>, _>(video.published_at)
            .bind::<diesel::sql_types::BigInt, _>(now)
            .execute(&mut *conn)
            .await?;
            inserted += result;
        }
        Ok(inserted)
    }

    async fn list_videos(&self, include_seen: bool) -> Result<Vec<YoutubeVideo>> {
        let mut conn = self.db.conn.lock().await;
        let query = if include_seen {
            "SELECT video_id, channel_id, title, thumbnail_url, published_at, seen_at FROM youtube_videos ORDER BY COALESCE(published_at, fetched_at) DESC"
        } else {
            "SELECT video_id, channel_id, title, thumbnail_url, published_at, seen_at FROM youtube_videos WHERE seen_at IS NULL ORDER BY COALESCE(published_at, fetched_at) DESC"
        };
        let results: Vec<YoutubeVideoRow> = diesel::sql_query(query).load(&mut *conn).await?;
        Ok(results
            .into_iter()
            .map(|r| YoutubeVideo {
                video_id: r.video_id,
                channel_id: r.channel_id,
                title: r.title,
                thumbnail_url: r.thumbnail_url,
                published_at: r.published_at,
                seen_at: r.seen_at,
            })
            .collect())
    }

    async fn mark_seen(&self, video_id: &str) -> Result<()> {
        let mut conn = self.db.conn.lock().await;
        let now = chrono::Utc::now().timestamp();
        diesel::sql_query("UPDATE youtube_videos SET seen_at = ? WHERE video_id = ?")
            .bind::<diesel::sql_types::BigInt, _>(now)
            .bind::<diesel::sql_types::Text, _>(video_id)
            .execute(&mut *conn)
            .await?;
        Ok(())
    }
}

#[derive(QueryableByName)]
struct YoutubeChannelRow {
    #[diesel(sql_type = diesel::sql_types::Text)]
    channel_id: String,
    #[diesel(sql_type = diesel::sql_types::Nullable<diesel::sql_types::Text>)]
    title: Option<String>,
    #[diesel(sql_type = diesel::sql_types::Nullable<diesel::sql_types::Text>)]
    thumbnail_url: Option<String>,
    #[diesel(sql_type = diesel::sql_types::Nullable<diesel::sql_types::Text>)]
    uploads_playlist_id: Option<String>,
}

#[derive(QueryableByName)]
struct ChannelIdRow {
    #[diesel(sql_type = diesel::sql_types::Text)]
    channel_id: String,
}

#[derive(QueryableByName)]
struct YoutubeVideoRow {
    #[diesel(sql_type = diesel::sql_types::Text)]
    video_id: String,
    #[diesel(sql_type = diesel::sql_types::Text)]
    channel_id: String,
    #[diesel(sql_type = diesel::sql_types::Text)]
    title: String,
    #[diesel(sql_type = diesel::sql_types::Nullable<diesel::sql_types::Text>)]
    thumbnail_url: Option<String>,
    #[diesel(sql_type = diesel::sql_types::Nullable<diesel::sql_types::BigInt>)]
    published_at: Option<i64>,
    #[diesel(sql_type = diesel::sql_types::Nullable<diesel::sql_types::BigInt>)]
    seen_at: Option<i64>,
}
