use std::net::SocketAddr;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ssr", derive(utoipa::ToSchema))]
pub struct DiscoveredPeer {
    pub id: Uuid,
    #[cfg_attr(feature = "ssr", schema(value_type = String))]
    pub addr: SocketAddr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ssr", derive(utoipa::ToSchema))]
pub enum PeerSyncStatus {
    Online,
    Unavailable,
    Syncing,
}

impl PeerSyncStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Online => "Online",
            Self::Unavailable => "Unavailable",
            Self::Syncing => "Syncing in progress",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ssr", derive(utoipa::ToSchema))]
pub struct PeerSyncRow {
    pub peer: DiscoveredPeer,
    pub status: PeerSyncStatus,
}

/// Formats a Unix timestamp in the server's local time for SSR output. The
/// client refines it with `Intl.DateTimeFormat` after hydration.
#[cfg(feature = "ssr")]
pub fn format_local_timestamp(seconds: i64) -> String {
    chrono::DateTime::from_timestamp(seconds, 0)
        .map(|dt| {
            dt.with_timezone(&chrono::Local)
                .format("%d.%m.%Y %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

/// One row of the backup status table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupInfo {
    /// Backup completion time as Unix seconds, from the file's modified time.
    pub modified_at: i64,
    /// Server-local time label rendered during SSR and initial hydration.
    pub time_label: String,
    pub size_bytes: u64,
    pub video_count: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppError {
    pub message: String,
}

impl AppError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl std::fmt::Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl From<anyhow::Error> for AppError {
    fn from(err: anyhow::Error) -> Self {
        tracing::error!(?err, "server function failed");
        Self::new(err.to_string())
    }
}

/// Video metadata staged on the subscriptions page before being saved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VideoDetails {
    pub video_id: String,
    pub channel_id: String,
    pub channel_title: String,
    pub channel_thumbnail_url: Option<String>,
    pub title: String,
    pub thumbnail_url: Option<String>,
    pub published_at: Option<i64>,
    /// Server-local time label rendered during SSR and initial hydration.
    pub published_label: Option<String>,
}

/// One row of the subscriptions staging table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StagedVideo {
    pub details: VideoDetails,
    pub checked: bool,
}
