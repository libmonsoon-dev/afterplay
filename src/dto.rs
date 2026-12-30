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
        Self::new(format!("{err:#}"))
    }
}

/// Numeric video type stored in `youtube_videos.video_type`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "i64", into = "i64")]
#[repr(i64)]
pub enum VideoType {
    #[default]
    Video = 0,
    Short = 1,
    Live = 2,
}

impl VideoType {
    pub fn from_code(code: i64) -> Self {
        match code {
            1 => Self::Short,
            2 => Self::Live,
            _ => Self::Video,
        }
    }

    pub fn code(self) -> i64 {
        self as i64
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Video => "Video",
            Self::Short => "Short",
            Self::Live => "Live",
        }
    }
}

impl From<i64> for VideoType {
    fn from(code: i64) -> Self {
        Self::from_code(code)
    }
}

impl From<VideoType> for i64 {
    fn from(value: VideoType) -> Self {
        value.code()
    }
}

/// Type filter for the `/watch` queue, stored in URL query params.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WatchTypeFilter {
    #[default]
    All,
    Video,
    Short,
    Live,
}

impl WatchTypeFilter {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Video => "video",
            Self::Short => "short",
            Self::Live => "live",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw {
            "video" => Self::Video,
            "short" => Self::Short,
            "live" => Self::Live,
            _ => Self::All,
        }
    }

    /// SQL code for `video_type`, with -1 meaning no filter.
    pub fn code(self) -> i64 {
        match self {
            Self::All => -1,
            Self::Video => VideoType::Video.code(),
            Self::Short => VideoType::Short.code(),
            Self::Live => VideoType::Live.code(),
        }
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
    pub duration_seconds: i64,
    #[serde(default)]
    pub video_type: VideoType,
    /// Server-local time label rendered during SSR and initial hydration.
    pub published_label: Option<String>,
}

/// One row of the subscriptions staging table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StagedVideo {
    pub details: VideoDetails,
    pub checked: bool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WatchSeenFilter {
    /// Only videos with `seen_at IS NULL` (default).
    #[default]
    Unseen,
    Seen,
    All,
}

impl WatchSeenFilter {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unseen => "unseen",
            Self::Seen => "seen",
            Self::All => "all",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw {
            "seen" => Self::Seen,
            "all" => Self::All,
            _ => Self::Unseen,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WatchSortBy {
    #[default]
    PublishedAt,
}

impl WatchSortBy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PublishedAt => "published_at",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw {
            "published_at" => Self::PublishedAt,
            _ => Self::PublishedAt,
        }
    }

    pub fn column(self) -> &'static str {
        match self {
            Self::PublishedAt => "COALESCE(v.published_at, v.fetched_at)",
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WatchSortOrder {
    #[default]
    Desc,
    Asc,
}

impl WatchSortOrder {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Desc => "desc",
            Self::Asc => "asc",
        }
    }

    pub fn sql(self) -> &'static str {
        match self {
            Self::Desc => "DESC",
            Self::Asc => "ASC",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw {
            "asc" => Self::Asc,
            _ => Self::Desc,
        }
    }
}

/// Filters for the `/watch` queue, stored in URL query params.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchFilters {
    #[serde(default)]
    pub channel: Option<String>,
    #[serde(default)]
    pub seen: WatchSeenFilter,
    #[serde(default)]
    pub video_type: WatchTypeFilter,
    #[serde(default)]
    pub sort_by: WatchSortBy,
    #[serde(default)]
    pub sort_order: WatchSortOrder,
}

fn encode_query_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

impl WatchFilters {
    /// Non-default query suffix, e.g. `?seen=seen&channel=UC123&sort_order=asc`.
    pub fn query_suffix(&self) -> String {
        let mut params: Vec<(&str, String)> = Vec::new();
        if let Some(channel) = self.channel.as_deref()
            && !channel.trim().is_empty()
        {
            params.push(("channel", encode_query_value(channel)));
        }
        if self.seen != WatchSeenFilter::default() {
            params.push(("seen", self.seen.as_str().to_string()));
        }
        if self.video_type != WatchTypeFilter::default() {
            params.push(("type", self.video_type.as_str().to_string()));
        }
        if self.sort_by != WatchSortBy::default() {
            params.push(("sort_by", self.sort_by.as_str().to_string()));
        }
        if self.sort_order != WatchSortOrder::default() {
            params.push(("sort_order", self.sort_order.as_str().to_string()));
        }
        if params.is_empty() {
            String::new()
        } else {
            let joined = params
                .into_iter()
                .map(|(key, value)| format!("{key}={value}"))
                .collect::<Vec<_>>()
                .join("&");
            format!("?{joined}")
        }
    }

    pub fn watch_path(&self, video_id: &str) -> String {
        format!(
            "/watch/{}{}",
            encode_query_value(video_id),
            self.query_suffix()
        )
    }
}

/// One channel option for the watch page's channel filter dropdown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchChannelOption {
    pub channel_id: String,
    pub title: String,
}

/// One row of the watch page's upcoming-videos table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchQueueRow {
    pub video_id: String,
    pub channel_id: String,
    pub channel_title: String,
    pub title: String,
    pub thumbnail_url: Option<String>,
    pub published_at: Option<i64>,
    pub duration_seconds: i64,
    pub video_type: VideoType,
    /// Server-local time label rendered during SSR and initial hydration.
    pub published_label: Option<String>,
    pub seen_at: Option<i64>,
}

/// Currently playing video metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchVideo {
    pub video_id: String,
    pub channel_id: String,
    pub channel_title: String,
    pub title: String,
    pub thumbnail_url: Option<String>,
    pub published_at: Option<i64>,
    pub duration_seconds: i64,
    pub video_type: VideoType,
    pub seen_at: Option<i64>,
}

/// Total duration of all videos matching the current `/watch` filters.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchDurationStats {
    pub video_count: i64,
    pub total_duration_seconds: i64,
}

/// Everything the `/watch` page needs for one render.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchPageData {
    pub video: Option<WatchVideo>,
    pub liked: bool,
    pub queue: Vec<WatchQueueRow>,
    pub channels: Vec<WatchChannelOption>,
    pub filters: WatchFilters,
    pub stats: WatchDurationStats,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_filters_have_empty_query_suffix() {
        assert_eq!(WatchFilters::default().query_suffix(), "");
        assert_eq!(
            WatchFilters::default().watch_path("dQw4w9WgXcQ"),
            "/watch/dQw4w9WgXcQ"
        );
    }

    #[test]
    fn non_default_filters_serialize_to_query_params() {
        let filters = WatchFilters {
            channel: Some("UC123".to_string()),
            seen: WatchSeenFilter::Seen,
            video_type: WatchTypeFilter::Short,
            sort_by: WatchSortBy::PublishedAt,
            sort_order: WatchSortOrder::Asc,
        };
        assert_eq!(
            filters.query_suffix(),
            "?channel=UC123&seen=seen&type=short&sort_order=asc"
        );
        assert_eq!(
            filters.watch_path("dQw4w9WgXcQ"),
            "/watch/dQw4w9WgXcQ?channel=UC123&seen=seen&type=short&sort_order=asc"
        );
    }

    #[test]
    fn filter_parsers_fall_back_to_defaults() {
        assert_eq!(WatchSeenFilter::parse("bogus"), WatchSeenFilter::Unseen);
        assert_eq!(WatchSeenFilter::parse("all"), WatchSeenFilter::All);
        assert_eq!(WatchTypeFilter::parse("bogus"), WatchTypeFilter::All);
        assert_eq!(WatchTypeFilter::parse("short"), WatchTypeFilter::Short);
        assert_eq!(WatchTypeFilter::parse("live"), WatchTypeFilter::Live);
        assert_eq!(WatchTypeFilter::parse("video"), WatchTypeFilter::Video);
        assert_eq!(WatchSortBy::parse("bogus"), WatchSortBy::PublishedAt);
        assert_eq!(WatchSortOrder::parse("asc"), WatchSortOrder::Asc);
        assert_eq!(WatchSortOrder::parse("bogus"), WatchSortOrder::Desc);
    }

    #[test]
    fn video_type_serializes_as_integer_code() {
        assert_eq!(serde_json::to_string(&VideoType::Video).unwrap(), "0");
        assert_eq!(serde_json::to_string(&VideoType::Short).unwrap(), "1");
        assert_eq!(serde_json::to_string(&VideoType::Live).unwrap(), "2");
        assert_eq!(
            serde_json::from_str::<VideoType>("1").unwrap(),
            VideoType::Short
        );
        assert_eq!(VideoType::from_code(99), VideoType::Video);
        assert_eq!(WatchTypeFilter::Short.code(), 1);
        assert_eq!(WatchTypeFilter::All.code(), -1);
    }
}
