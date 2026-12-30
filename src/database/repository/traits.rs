use anyhow::Result;
use async_trait::async_trait;

use crate::dto::{VideoType, WatchDurationStats, WatchFilters, WatchQueueRow};
use crate::settings_keys::{LocalSettingsKey, SettingsKey};

#[async_trait]
pub trait SettingsRepo {
    async fn get(&self, key: SettingsKey) -> Result<Option<serde_json::Value>>;
    async fn set(&self, key: SettingsKey, value: serde_json::Value) -> Result<()>;
    async fn get_string(&self, key: SettingsKey) -> Result<Option<String>>;
    async fn set_string(&self, key: SettingsKey, value: String) -> Result<()>;
}

#[async_trait]
pub trait LocalSettingsRepo {
    async fn get_string(&self, key: LocalSettingsKey) -> Result<Option<String>>;
    async fn set_string(&self, key: LocalSettingsKey, value: String) -> Result<()>;
}

#[derive(Debug, Clone)]
pub struct YoutubeVideo {
    pub video_id: String,
    pub channel_id: String,
    pub title: String,
    pub thumbnail_url: Option<String>,
    pub published_at: Option<i64>,
    pub duration_seconds: i64,
    pub video_type: VideoType,
    pub seen_at: Option<i64>,
}

#[async_trait]
pub trait YoutubeRepo {
    async fn replace_subscriptions(&self, channel_ids: &[String]) -> Result<()>;
    async fn upsert_channels(&self, channels: &[YoutubeChannel]) -> Result<()>;
    async fn get_channel(&self, channel_id: &str) -> Result<Option<YoutubeChannel>>;
    async fn get_all_subscribed_channel_ids(&self) -> Result<Vec<String>>;
    async fn insert_missing_videos(&self, videos: &[YoutubeVideo]) -> Result<usize>;
    async fn list_videos(&self, include_seen: bool) -> Result<Vec<YoutubeVideo>>;
    async fn mark_seen(&self, video_id: &str) -> Result<()>;
    async fn get_liked_at(&self, video_id: &str) -> Result<Option<i64>>;
    async fn insert_like(&self, video_id: &str, liked_at: i64) -> Result<()>;
    async fn get_watch_video(&self, video_id: &str) -> Result<Option<YoutubeVideo>>;
    async fn list_watch_queue(&self, query: &WatchQueueQuery) -> Result<Vec<WatchQueueRow>>;
    async fn watch_duration_stats(&self, filters: &WatchFilters) -> Result<WatchDurationStats>;
    async fn list_channels_for_filter(&self) -> Result<Vec<YoutubeChannel>>;
}

/// Parameters of the `/watch` upcoming-videos query.
#[derive(Debug, Clone)]
pub struct WatchQueueQuery {
    pub filters: WatchFilters,
    pub exclude_video_id: Option<String>,
    pub limit: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YoutubeChannel {
    pub channel_id: String,
    pub title: Option<String>,
    pub thumbnail_url: Option<String>,
    pub uploads_playlist_id: Option<String>,
}
