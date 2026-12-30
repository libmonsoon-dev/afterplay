use anyhow::Result;
use async_trait::async_trait;
use diesel::prelude::*;
use diesel_async::RunQueryDsl;

use crate::database::repository::traits::{
    WatchQueueQuery, YoutubeChannel, YoutubeRepo, YoutubeVideo,
};
use crate::database::sqlite::Sqlite;
use crate::dto::{VideoType, WatchDurationStats, WatchFilters, WatchQueueRow, WatchSeenFilter};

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
                "INSERT INTO youtube_videos (video_id, channel_id, title, thumbnail_url, published_at, duration_seconds, video_type, fetched_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?) ON CONFLICT(video_id) DO UPDATE SET video_type = excluded.video_type WHERE excluded.video_type != 0",
            )
            .bind::<diesel::sql_types::Text, _>(&video.video_id)
            .bind::<diesel::sql_types::Text, _>(&video.channel_id)
            .bind::<diesel::sql_types::Text, _>(&video.title)
            .bind::<diesel::sql_types::Nullable<diesel::sql_types::Text>, _>(&video.thumbnail_url)
            .bind::<diesel::sql_types::Nullable<diesel::sql_types::BigInt>, _>(video.published_at)
            .bind::<diesel::sql_types::BigInt, _>(video.duration_seconds)
            .bind::<diesel::sql_types::BigInt, _>(video.video_type.code())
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
            "SELECT video_id, channel_id, title, thumbnail_url, published_at, duration_seconds, video_type, seen_at FROM youtube_videos ORDER BY COALESCE(published_at, fetched_at) DESC"
        } else {
            "SELECT video_id, channel_id, title, thumbnail_url, published_at, duration_seconds, video_type, seen_at FROM youtube_videos WHERE seen_at IS NULL ORDER BY COALESCE(published_at, fetched_at) DESC"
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
                duration_seconds: r.duration_seconds,
                video_type: VideoType::from_code(r.video_type),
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

    async fn get_liked_at(&self, video_id: &str) -> Result<Option<i64>> {
        let mut conn = self.db.conn.lock().await;
        let result = diesel::sql_query("SELECT liked_at FROM youtube_likes WHERE video_id = ?")
            .bind::<diesel::sql_types::Text, _>(video_id)
            .get_result::<LikedAtRow>(&mut *conn)
            .await;
        match result {
            Ok(row) => Ok(Some(row.liked_at)),
            Err(diesel::result::Error::NotFound) => Ok(None),
            Err(err) => Err(err.into()),
        }
    }

    async fn insert_like(&self, video_id: &str, liked_at: i64) -> Result<()> {
        let mut conn = self.db.conn.lock().await;
        diesel::sql_query("INSERT OR IGNORE INTO youtube_likes (video_id, liked_at) VALUES (?, ?)")
            .bind::<diesel::sql_types::Text, _>(video_id)
            .bind::<diesel::sql_types::BigInt, _>(liked_at)
            .execute(&mut *conn)
            .await?;
        Ok(())
    }

    async fn get_watch_video(&self, video_id: &str) -> Result<Option<YoutubeVideo>> {
        let mut conn = self.db.conn.lock().await;
        let result = diesel::sql_query(
            "SELECT video_id, channel_id, title, thumbnail_url, published_at, duration_seconds, video_type, seen_at FROM youtube_videos WHERE video_id = ?",
        )
        .bind::<diesel::sql_types::Text, _>(video_id)
        .get_result::<YoutubeVideoRow>(&mut *conn)
        .await;
        match result {
            Ok(row) => Ok(Some(YoutubeVideo {
                video_id: row.video_id,
                channel_id: row.channel_id,
                title: row.title,
                thumbnail_url: row.thumbnail_url,
                published_at: row.published_at,
                duration_seconds: row.duration_seconds,
                video_type: VideoType::from_code(row.video_type),
                seen_at: row.seen_at,
            })),
            Err(diesel::result::Error::NotFound) => Ok(None),
            Err(err) => Err(err.into()),
        }
    }

    async fn list_watch_queue(&self, query: &WatchQueueQuery) -> Result<Vec<WatchQueueRow>> {
        // Every dynamic token below comes from a fixed enum or is bound as a
        // parameter, so the SQL text cannot be influenced by user input.
        let seen_clause = match query.filters.seen {
            WatchSeenFilter::Unseen => " AND v.seen_at IS NULL",
            WatchSeenFilter::Seen => " AND v.seen_at IS NOT NULL",
            WatchSeenFilter::All => "",
        };
        let sql = format!(
            "SELECT v.video_id, v.channel_id, \
                    COALESCE(NULLIF(TRIM(c.title), ''), v.channel_id) AS channel_title, \
                    v.title, v.thumbnail_url, v.published_at, v.duration_seconds, v.video_type, v.seen_at \
             FROM youtube_videos v \
             LEFT JOIN youtube_channels c ON c.channel_id = v.channel_id \
             WHERE (? = '' OR v.channel_id = ?) \
               AND (? = '' OR v.video_id != ?) \
               AND (? = -1 OR v.video_type = ?){seen_clause} \
             ORDER BY {} {}, v.video_id ASC \
             LIMIT ?",
            query.filters.sort_by.column(),
            query.filters.sort_order.sql(),
        );
        let channel = query
            .filters
            .channel
            .as_deref()
            .map(str::trim)
            .unwrap_or_default()
            .to_string();
        let exclude = query.exclude_video_id.clone().unwrap_or_default();
        let video_type = query.filters.video_type.code();
        let mut conn = self.db.conn.lock().await;
        let results: Vec<WatchQueueRowDb> = diesel::sql_query(sql)
            .bind::<diesel::sql_types::Text, _>(&channel)
            .bind::<diesel::sql_types::Text, _>(&channel)
            .bind::<diesel::sql_types::Text, _>(&exclude)
            .bind::<diesel::sql_types::Text, _>(&exclude)
            .bind::<diesel::sql_types::BigInt, _>(video_type)
            .bind::<diesel::sql_types::BigInt, _>(video_type)
            .bind::<diesel::sql_types::BigInt, _>(query.limit)
            .load(&mut *conn)
            .await?;
        Ok(results
            .into_iter()
            .map(|row| WatchQueueRow {
                video_id: row.video_id,
                channel_id: row.channel_id,
                channel_title: row.channel_title,
                title: row.title,
                thumbnail_url: row.thumbnail_url,
                published_label: row.published_at.map(crate::dto::format_local_timestamp),
                published_at: row.published_at,
                duration_seconds: row.duration_seconds,
                video_type: VideoType::from_code(row.video_type),
                seen_at: row.seen_at,
            })
            .collect())
    }

    async fn watch_duration_stats(&self, filters: &WatchFilters) -> Result<WatchDurationStats> {
        let seen_clause = match filters.seen {
            WatchSeenFilter::Unseen => " AND seen_at IS NULL",
            WatchSeenFilter::Seen => " AND seen_at IS NOT NULL",
            WatchSeenFilter::All => "",
        };
        let channel = filters
            .channel
            .as_deref()
            .map(str::trim)
            .unwrap_or_default();
        let video_type = filters.video_type.code();
        let mut conn = self.db.conn.lock().await;
        let row = diesel::sql_query(format!(
            "SELECT COUNT(*) AS video_count, \
                    COALESCE(SUM(duration_seconds), 0) AS total_duration_seconds \
             FROM youtube_videos \
             WHERE (? = '' OR channel_id = ?) \
               AND (? = -1 OR video_type = ?){seen_clause}"
        ))
        .bind::<diesel::sql_types::Text, _>(channel)
        .bind::<diesel::sql_types::Text, _>(channel)
        .bind::<diesel::sql_types::BigInt, _>(video_type)
        .bind::<diesel::sql_types::BigInt, _>(video_type)
        .get_result::<WatchDurationStatsRow>(&mut *conn)
        .await?;
        Ok(WatchDurationStats {
            video_count: row.video_count,
            total_duration_seconds: row.total_duration_seconds,
        })
    }

    async fn list_channels_for_filter(&self) -> Result<Vec<YoutubeChannel>> {
        let mut conn = self.db.conn.lock().await;
        let results: Vec<YoutubeChannelRow> = diesel::sql_query(
            "SELECT c.channel_id, c.title, c.thumbnail_url, c.uploads_playlist_id \
             FROM youtube_channels c \
             WHERE c.channel_id IN (SELECT DISTINCT channel_id FROM youtube_videos) \
             ORDER BY COALESCE(NULLIF(TRIM(c.title), ''), c.channel_id), c.channel_id",
        )
        .load(&mut *conn)
        .await?;
        Ok(results
            .into_iter()
            .map(|row| YoutubeChannel {
                channel_id: row.channel_id,
                title: row.title,
                thumbnail_url: row.thumbnail_url,
                uploads_playlist_id: row.uploads_playlist_id,
            })
            .collect())
    }
}

#[derive(QueryableByName)]
struct LikedAtRow {
    #[diesel(sql_type = diesel::sql_types::BigInt)]
    liked_at: i64,
}

#[derive(QueryableByName)]
struct WatchQueueRowDb {
    #[diesel(sql_type = diesel::sql_types::Text)]
    video_id: String,
    #[diesel(sql_type = diesel::sql_types::Text)]
    channel_id: String,
    #[diesel(sql_type = diesel::sql_types::Text)]
    channel_title: String,
    #[diesel(sql_type = diesel::sql_types::Text)]
    title: String,
    #[diesel(sql_type = diesel::sql_types::Nullable<diesel::sql_types::Text>)]
    thumbnail_url: Option<String>,
    #[diesel(sql_type = diesel::sql_types::Nullable<diesel::sql_types::BigInt>)]
    published_at: Option<i64>,
    #[diesel(sql_type = diesel::sql_types::BigInt)]
    duration_seconds: i64,
    #[diesel(sql_type = diesel::sql_types::BigInt)]
    video_type: i64,
    #[diesel(sql_type = diesel::sql_types::Nullable<diesel::sql_types::BigInt>)]
    seen_at: Option<i64>,
}

#[derive(QueryableByName)]
struct WatchDurationStatsRow {
    #[diesel(sql_type = diesel::sql_types::BigInt)]
    video_count: i64,
    #[diesel(sql_type = diesel::sql_types::BigInt)]
    total_duration_seconds: i64,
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
    #[diesel(sql_type = diesel::sql_types::BigInt)]
    duration_seconds: i64,
    #[diesel(sql_type = diesel::sql_types::BigInt)]
    video_type: i64,
    #[diesel(sql_type = diesel::sql_types::Nullable<diesel::sql_types::BigInt>)]
    seen_at: Option<i64>,
}
