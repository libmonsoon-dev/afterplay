use anyhow::Result;
use async_trait::async_trait;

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
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YoutubeChannel {
    pub channel_id: String,
    pub title: Option<String>,
    pub thumbnail_url: Option<String>,
    pub uploads_playlist_id: Option<String>,
}
