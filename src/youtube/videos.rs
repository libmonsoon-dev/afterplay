use std::future::Future;

use anyhow::{Context, Result, anyhow};
use serde::Deserialize;

use crate::database::repository::LocalSettingsRepo;
use crate::database::repository::traits::{YoutubeChannel, YoutubeRepo};
use crate::dto::{VideoDetails, VideoType};
use crate::settings_keys::LocalSettingsKey;
use crate::youtube::token;

const VIDEOS_ENDPOINT: &str = "https://www.googleapis.com/youtube/v3/videos";
const RATE_ENDPOINT: &str = "https://www.googleapis.com/youtube/v3/videos/rate";
const CHANNELS_ENDPOINT: &str = "https://www.googleapis.com/youtube/v3/channels";
const VIDEO_ID_LEN: usize = 11;

fn is_valid_video_id(id: &str) -> bool {
    id.len() == VIDEO_ID_LEN
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Extracts an 11-character video ID from the usual YouTube video URL forms.
pub fn extract_video_id(input: &str) -> Option<String> {
    let url = url::Url::parse(input.trim()).ok()?;
    let host = url.host_str()?.to_ascii_lowercase();
    let id = match host.as_str() {
        "youtu.be" | "www.youtu.be" => url.path_segments()?.next()?.to_owned(),
        "youtube.com" | "www.youtube.com" | "m.youtube.com" | "music.youtube.com" => {
            let mut segments = url.path_segments()?;
            match segments.next()? {
                "watch" => url
                    .query_pairs()
                    .find(|(key, _)| key == "v")
                    .map(|(_, value)| value.into_owned())?,
                "shorts" | "embed" | "live" | "v" => segments.next()?.to_owned(),
                _ => return None,
            }
        }
        _ => return None,
    };

    if is_valid_video_id(&id) {
        Some(id)
    } else {
        None
    }
}

/// Extracts an exact video type hint from the URL path, when present.
pub fn video_type_from_url(input: &str) -> Option<VideoType> {
    let url = url::Url::parse(input.trim()).ok()?;
    let host = url.host_str()?.to_ascii_lowercase();
    if !matches!(
        host.as_str(),
        "youtube.com" | "www.youtube.com" | "m.youtube.com" | "music.youtube.com"
    ) {
        return None;
    }
    match url.path_segments()?.next()? {
        "shorts" => Some(VideoType::Short),
        "live" => Some(VideoType::Live),
        _ => None,
    }
}

/// Builds an HTTP client that respects the local `socks5_proxy` setting when set.
pub async fn http_client_for_settings<S: LocalSettingsRepo + Sync>(
    repo: &S,
) -> Result<reqwest::Client> {
    let proxy = repo.get_string(LocalSettingsKey::Socks5Proxy).await?;
    token::http_client_with_proxy(proxy.as_deref())
}

/// Fetches video metadata from the YouTube Data API v3 using an OAuth token.
pub async fn fetch_video(
    client: &reqwest::Client,
    access_token: &str,
    input: &str,
) -> Result<VideoDetails> {
    fetch_video_from(client, VIDEOS_ENDPOINT, access_token, input).await
}

async fn fetch_video_from(
    client: &reqwest::Client,
    endpoint: &str,
    access_token: &str,
    input: &str,
) -> Result<VideoDetails> {
    let video_id = extract_video_id(input).ok_or_else(|| {
        anyhow!("invalid YouTube video URL; expected a watch, youtu.be, shorts, embed or live link")
    })?;

    let body = get_api_response(
        client,
        endpoint,
        access_token,
        &[
            ("part", "snippet,contentDetails"),
            ("id", video_id.as_str()),
        ],
        "videos.list",
    )
    .await?;
    let parsed: VideoListResponse =
        serde_json::from_str(&body).context("parse videos.list response")?;
    map_video_list(&video_id, video_type_from_url(input), parsed)
}

/// Fetches channel title and avatar from `channels.list`.
pub async fn fetch_channel(
    client: &reqwest::Client,
    access_token: &str,
    channel_id: &str,
) -> Result<YoutubeChannel> {
    fetch_channel_from(client, CHANNELS_ENDPOINT, access_token, channel_id).await
}

async fn fetch_channel_from(
    client: &reqwest::Client,
    endpoint: &str,
    access_token: &str,
    channel_id: &str,
) -> Result<YoutubeChannel> {
    let body = get_api_response(
        client,
        endpoint,
        access_token,
        &[("part", "snippet"), ("id", channel_id)],
        "channels.list",
    )
    .await?;
    let parsed: ChannelListResponse =
        serde_json::from_str(&body).context("parse channels.list response")?;
    map_channel_list(channel_id, parsed)
}

/// Uses a cached `youtube_channels` row when its title and avatar are present;
/// otherwise fetches from the API and immediately stores the result in the DB.
pub async fn resolve_channel<R, F, Fut>(
    repo: &R,
    channel_id: &str,
    fetch: F,
) -> Result<YoutubeChannel>
where
    R: YoutubeRepo + Sync,
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<YoutubeChannel>>,
{
    if let Some(channel) = repo.get_channel(channel_id).await?
        && let (Some(title), Some(thumbnail_url)) =
            (channel.title.as_deref(), channel.thumbnail_url.as_deref())
        && !title.trim().is_empty()
        && !thumbnail_url.trim().is_empty()
    {
        return Ok(channel);
    }

    let channel = fetch().await?;
    repo.upsert_channels(std::slice::from_ref(&channel)).await?;
    Ok(channel)
}

async fn get_api_response(
    client: &reqwest::Client,
    endpoint: &str,
    access_token: &str,
    params: &[(&str, &str)],
    request_name: &str,
) -> Result<String> {
    let response = client
        .get(endpoint)
        .query(params)
        .bearer_auth(access_token)
        .send()
        .await
        .with_context(|| format!("send {request_name} request"))?;
    let status = response.status();
    let body = response
        .text()
        .await
        .with_context(|| format!("read {request_name} response"))?;
    if !status.is_success() {
        // Keep the entire raw response in the server console for diagnostics,
        // while the UI gets Google's readable error message without JSON noise.
        tracing::error!(%status, %body, "YouTube API request failed");
        if status == reqwest::StatusCode::UNAUTHORIZED {
            return Err(anyhow!(
                "YouTube API rejected the access token (401); sign in again"
            ));
        }
        let message = extract_api_error_message(&body);
        return Err(anyhow!("YouTube API returned {status}: {message}"));
    }
    Ok(body)
}

/// Sends a `like` rating for a video via YouTube Data API v3 `videos.rate`.
pub async fn like_video(
    client: &reqwest::Client,
    access_token: &str,
    video_id: &str,
) -> Result<()> {
    if !is_valid_video_id(video_id) {
        return Err(anyhow!("invalid YouTube video id"));
    }

    let response = client
        .post(RATE_ENDPOINT)
        .query(&[("id", video_id), ("rating", "like")])
        .bearer_auth(access_token)
        .header(reqwest::header::CONTENT_LENGTH, 0)
        .send()
        .await
        .context("send videos.rate request")?;
    let status = response.status();
    let body = response.text().await.context("read videos.rate response")?;
    if !status.is_success() {
        tracing::error!(%status, %body, "YouTube API request failed");
        if status == reqwest::StatusCode::UNAUTHORIZED {
            return Err(anyhow!(
                "YouTube API rejected the access token (401); sign in again"
            ));
        }
        if status == reqwest::StatusCode::FORBIDDEN {
            return Err(anyhow!(
                "YouTube API rejected the like (403); sign in again to grant write access: {}",
                extract_api_error_message(&body)
            ));
        }
        return Err(anyhow!(
            "YouTube API returned {status}: {}",
            extract_api_error_message(&body)
        ));
    }
    Ok(())
}

/// Pulls Google's human-readable `error.message` out of a failed API response,
/// falling back to the full raw body when it is not a structured Google error.
fn extract_api_error_message(body: &str) -> String {
    if let Ok(ApiErrorBody {
        error: Some(ApiErrorDetail {
            message: Some(message),
        }),
    }) = serde_json::from_str::<ApiErrorBody>(body)
        && !message.trim().is_empty()
    {
        return message.trim().to_string();
    }
    body.trim().to_string()
}

#[derive(Debug, Deserialize)]
struct ApiErrorBody {
    #[serde(default)]
    error: Option<ApiErrorDetail>,
}

#[derive(Debug, Deserialize)]
struct ApiErrorDetail {
    #[serde(default)]
    message: Option<String>,
}

fn map_video_list(
    video_id: &str,
    url_type: Option<VideoType>,
    response: VideoListResponse,
) -> Result<VideoDetails> {
    let item = response
        .items
        .into_iter()
        .next()
        .ok_or_else(|| anyhow!("video {video_id} was not found or is not accessible"))?;
    let snippet = item.snippet;

    let published_at = chrono::DateTime::parse_from_rfc3339(&snippet.published_at)
        .context("parse publishedAt")?
        .timestamp();
    let thumbnail_url = snippet
        .thumbnails
        .medium
        .or(snippet.thumbnails.default)
        .map(|thumbnail| thumbnail.url);
    let duration_seconds = item
        .content_details
        .as_ref()
        .map(|d| parse_duration_seconds(&d.duration))
        .unwrap_or(0);
    let video_type = url_type.unwrap_or(match snippet.live_broadcast_content.as_str() {
        "live" | "upcoming" => VideoType::Live,
        _ => VideoType::Video,
    });

    Ok(VideoDetails {
        video_id: video_id.to_owned(),
        channel_id: snippet.channel_id,
        channel_title: snippet.channel_title,
        channel_thumbnail_url: None,
        title: snippet.title,
        thumbnail_url,
        published_at: Some(published_at),
        duration_seconds,
        video_type,
        published_label: Some(crate::dto::format_local_timestamp(published_at)),
    })
}

fn parse_duration_seconds(iso: &str) -> i64 {
    // ISO 8601 duration like PT1H2M3S. Unsupported/malformed => 0.
    let Some(rest) = iso.strip_prefix("PT") else {
        return 0;
    };
    if rest.is_empty() {
        return 0;
    }
    let mut total: i64 = 0;
    let mut n: i64 = 0;
    let mut saw_digit = false;
    let mut saw_unit = false;
    for b in rest.bytes() {
        match b {
            b'0'..=b'9' => {
                n = n.saturating_mul(10).saturating_add((b - b'0') as i64);
                saw_digit = true;
            }
            b'H' => {
                total = total.saturating_add(n.saturating_mul(3600));
                n = 0;
                saw_unit = true;
            }
            b'M' => {
                total = total.saturating_add(n.saturating_mul(60));
                n = 0;
                saw_unit = true;
            }
            b'S' => {
                total = total.saturating_add(n);
                n = 0;
                saw_unit = true;
            }
            _ => return 0,
        }
    }
    if !saw_digit || !saw_unit || n != 0 {
        return 0;
    }
    total
}

fn map_channel_list(channel_id: &str, response: ChannelListResponse) -> Result<YoutubeChannel> {
    let item = response
        .items
        .into_iter()
        .next()
        .ok_or_else(|| anyhow!("channel {channel_id} was not found or is not accessible"))?;
    let snippet = item.snippet;
    let thumbnail_url = snippet
        .thumbnails
        .medium
        .or(snippet.thumbnails.default)
        .map(|thumbnail| thumbnail.url);

    Ok(YoutubeChannel {
        channel_id: channel_id.to_owned(),
        title: Some(snippet.title),
        thumbnail_url,
        uploads_playlist_id: None,
    })
}

#[derive(Debug, Deserialize)]
struct ChannelListResponse {
    #[serde(default)]
    items: Vec<ChannelItem>,
}

#[derive(Debug, Deserialize)]
struct ChannelItem {
    snippet: ChannelSnippet,
}

#[derive(Debug, Deserialize)]
struct ChannelSnippet {
    title: String,
    thumbnails: Thumbnails,
}

#[derive(Debug, Deserialize)]
struct VideoListResponse {
    #[serde(default)]
    items: Vec<VideoItem>,
}

#[derive(Debug, Deserialize)]
struct VideoItem {
    snippet: Snippet,
    #[serde(rename = "contentDetails")]
    content_details: Option<ContentDetails>,
}

#[derive(Debug, Deserialize)]
struct ContentDetails {
    #[serde(default)]
    duration: String,
}

#[derive(Debug, Deserialize)]
struct Snippet {
    #[serde(rename = "channelId")]
    channel_id: String,
    #[serde(rename = "channelTitle")]
    channel_title: String,
    title: String,
    thumbnails: Thumbnails,
    #[serde(rename = "publishedAt")]
    published_at: String,
    #[serde(default, rename = "liveBroadcastContent")]
    live_broadcast_content: String,
}

#[derive(Debug, Deserialize)]
struct Thumbnails {
    #[serde(default)]
    default: Option<Thumbnail>,
    #[serde(default)]
    medium: Option<Thumbnail>,
}

#[derive(Debug, Deserialize)]
struct Thumbnail {
    url: String,
}

#[cfg(test)]
mod tests {
    use async_trait::async_trait;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use crate::database::repository::traits::{
        WatchQueueQuery, YoutubeChannel, YoutubeRepo, YoutubeVideo,
    };
    use crate::dto::WatchQueueRow;

    use crate::dto::VideoType;

    use super::{
        ChannelListResponse, VideoListResponse, extract_api_error_message, extract_video_id,
        fetch_channel_from, fetch_video_from, map_channel_list, map_video_list,
        parse_duration_seconds, resolve_channel, video_type_from_url,
    };

    const ID: &str = "dQw4w9WgXcQ";
    const API_DISABLED_MESSAGE: &str = "YouTube Data API v3 has not been used in project 862369963986 before or it is disabled. Enable it by visiting https://console.developers.google.com/apis/api/youtube.googleapis.com/overview?project=862369963986 then retry. If you enabled this API recently, wait a few minutes for the action to propagate to our systems and retry.";

    #[test]
    fn extracts_ids_from_common_video_urls() {
        for url in [
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://youtube.com/watch?list=PL123&v=dQw4w9WgXcQ",
            "https://m.youtube.com/watch?v=dQw4w9WgXcQ&t=30s",
            "https://youtu.be/dQw4w9WgXcQ?si=abc",
            "https://www.youtube.com/shorts/dQw4w9WgXcQ",
            "https://www.youtube.com/embed/dQw4w9WgXcQ",
            "https://www.youtube.com/live/dQw4w9WgXcQ",
            "  https://music.youtube.com/watch?v=dQw4w9WgXcQ  ",
        ] {
            assert_eq!(extract_video_id(url).as_deref(), Some(ID), "url: {url}");
        }
    }

    #[test]
    fn rejects_non_video_links_and_bad_ids() {
        for url in [
            "",
            "not a url",
            "https://example.com/watch?v=dQw4w9WgXcQ",
            "https://www.youtube.com/watch?v=short",
            "https://www.youtube.com/watch?v=dQw4w9WgXcQextra",
            "https://www.youtube.com/watch?v=dQw4w9WgXc!",
            "https://www.youtube.com/@channel",
            "https://www.youtube.com/playlist?list=PL123",
            "https://youtu.be/",
        ] {
            assert_eq!(extract_video_id(url), None, "url: {url}");
        }
    }

    #[test]
    fn extracts_video_type_from_url() {
        assert_eq!(
            video_type_from_url("https://www.youtube.com/shorts/dQw4w9WgXcQ"),
            Some(VideoType::Short)
        );
        assert_eq!(
            video_type_from_url("https://www.youtube.com/live/dQw4w9WgXcQ"),
            Some(VideoType::Live)
        );
        assert_eq!(
            video_type_from_url("https://www.youtube.com/watch?v=dQw4w9WgXcQ"),
            None
        );
        assert_eq!(video_type_from_url("https://youtu.be/dQw4w9WgXcQ"), None);
    }

    #[test]
    fn maps_snippet_using_medium_thumbnail() {
        let json = r#"{
            "items": [{
                "snippet": {
                    "channelId": "UC123",
                    "channelTitle": "Example Channel",
                    "title": "Example Video",
                    "publishedAt": "2024-05-01T12:30:00Z",
                    "liveBroadcastContent": "none",
                    "thumbnails": {
                        "default": {"url": "https://i.ytimg.com/vi/dQw4w9WgXcQ/default.jpg"},
                        "medium": {"url": "https://i.ytimg.com/vi/dQw4w9WgXcQ/mqdefault.jpg"}
                    }
                },
                "contentDetails": { "duration": "PT5M33S" }
            }]
        }"#;
        let response: VideoListResponse = serde_json::from_str(json).expect("parse");
        let details = map_video_list(ID, None, response).expect("map");

        assert_eq!(details.video_id, ID);
        assert_eq!(details.video_type, VideoType::Video);
        assert_eq!(details.channel_id, "UC123");
        assert_eq!(details.title, "Example Video");
        assert_eq!(
            details.thumbnail_url.as_deref(),
            Some("https://i.ytimg.com/vi/dQw4w9WgXcQ/mqdefault.jpg")
        );
        assert_eq!(
            details.published_at,
            Some(
                chrono::DateTime::parse_from_rfc3339("2024-05-01T12:30:00Z")
                    .unwrap()
                    .timestamp()
            )
        );
        assert_eq!(details.duration_seconds, 333);
    }

    #[test]
    fn falls_back_to_default_thumbnail() {
        let json = r#"{
            "items": [{
                "snippet": {
                    "channelId": "UC123",
                    "channelTitle": "Example Channel",
                    "title": "Example Video",
                    "publishedAt": "2024-05-01T12:30:00Z",
                    "thumbnails": {
                        "default": {"url": "https://i.ytimg.com/vi/dQw4w9WgXcQ/default.jpg"}
                    }
                }
            }]
        }"#;
        let response: VideoListResponse = serde_json::from_str(json).expect("parse");
        let details = map_video_list(ID, None, response).expect("map");
        assert_eq!(
            details.thumbnail_url.as_deref(),
            Some("https://i.ytimg.com/vi/dQw4w9WgXcQ/default.jpg")
        );
        assert_eq!(details.duration_seconds, 0);
    }

    #[test]
    fn url_type_takes_precedence_over_live_broadcast_content() {
        let json = r#"{
            "items": [{
                "snippet": {
                    "channelId": "UC123",
                    "channelTitle": "Example Channel",
                    "title": "Example Short",
                    "publishedAt": "2024-05-01T12:30:00Z",
                    "liveBroadcastContent": "live",
                    "thumbnails": {}
                },
                "contentDetails": { "duration": "PT30S" }
            }]
        }"#;
        let response: VideoListResponse = serde_json::from_str(json).expect("parse");
        let details = map_video_list(ID, Some(VideoType::Short), response).expect("map");
        assert_eq!(details.video_type, VideoType::Short);
    }

    #[test]
    fn maps_live_and_upcoming_broadcasts_to_live() {
        for broadcast in ["live", "upcoming"] {
            let json = format!(
                r#"{{
                    "items": [{{
                        "snippet": {{
                            "channelId": "UC123",
                            "channelTitle": "Example Channel",
                            "title": "Example Stream",
                            "publishedAt": "2024-05-01T12:30:00Z",
                            "liveBroadcastContent": "{broadcast}",
                            "thumbnails": {{}}
                        }}
                    }}]
                }}"#
            );
            let response: VideoListResponse = serde_json::from_str(&json).expect("parse");
            let details = map_video_list(ID, None, response).expect("map");
            assert_eq!(
                details.video_type,
                VideoType::Live,
                "broadcast: {broadcast}"
            );
        }
    }

    #[test]
    fn parses_iso8601_duration() {
        assert_eq!(parse_duration_seconds("PT5M33S"), 333);
        assert_eq!(parse_duration_seconds("PT1H2M3S"), 3723);
        assert_eq!(parse_duration_seconds("PT45S"), 45);
        assert_eq!(parse_duration_seconds("PT0S"), 0);
        assert_eq!(parse_duration_seconds(""), 0);
        assert_eq!(parse_duration_seconds("P1DT2H"), 0);
    }

    #[test]
    fn errors_when_video_is_missing() {
        let response: VideoListResponse = serde_json::from_str(r#"{"items": []}"#).expect("parse");
        let err = map_video_list(ID, None, response).expect_err("empty items should fail");
        assert!(err.to_string().contains(ID));
    }

    #[test]
    fn extracts_full_google_error_message() {
        let body = serde_json::json!({
            "error": {
                "code": 403,
                "message": API_DISABLED_MESSAGE,
                "status": "PERMISSION_DENIED",
                "errors": [{"message": API_DISABLED_MESSAGE, "domain": "usageLimits", "reason": "accessNotConfigured"}]
            }
        })
        .to_string();

        assert_eq!(extract_api_error_message(&body), API_DISABLED_MESSAGE);
    }

    #[test]
    fn falls_back_to_full_body_for_unstructured_errors() {
        let body = "upstream gateway returned a very long plain-text error without json";
        assert_eq!(extract_api_error_message(body), body);
        assert_eq!(
            extract_api_error_message(r#"{"error": {}}"#),
            r#"{"error": {}}"#
        );
    }

    #[tokio::test]
    async fn fetch_video_reports_full_google_error_message() {
        let body = serde_json::json!({
            "error": {
                "code": 403,
                "message": API_DISABLED_MESSAGE,
                "status": "PERMISSION_DENIED"
            }
        })
        .to_string();
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("bind fake api");
        let addr = listener.local_addr().expect("local addr");
        let response_body = body.clone();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let mut buf = [0u8; 4096];
            let _ = socket.read(&mut buf).await.expect("read request");
            let response = format!(
                "HTTP/1.1 403 Forbidden\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                response_body.len(),
                response_body
            );
            socket
                .write_all(response.as_bytes())
                .await
                .expect("write response");
        });

        let client = super::token::http_client().expect("http client");
        let endpoint = format!("http://{addr}/youtube/v3/videos");
        let err = fetch_video_from(
            &client,
            &endpoint,
            "test-token",
            "https://youtu.be/dQw4w9WgXcQ",
        )
        .await
        .expect_err("403 should fail");
        server.await.expect("server joined");

        assert_eq!(
            err.to_string(),
            format!("YouTube API returned 403 Forbidden: {API_DISABLED_MESSAGE}")
        );
    }

    #[test]
    fn maps_channel_snippet_using_medium_avatar() {
        let json = r#"{
            "items": [{
                "snippet": {
                    "title": "Example Channel",
                    "thumbnails": {
                        "default": {"url": "https://yt3.ggpht.com/default.jpg"},
                        "medium": {"url": "https://yt3.ggpht.com/medium.jpg"}
                    }
                }
            }]
        }"#;
        let response: ChannelListResponse = serde_json::from_str(json).expect("parse");
        let channel = map_channel_list("UC123", response).expect("map");

        assert_eq!(channel.channel_id, "UC123");
        assert_eq!(channel.title.as_deref(), Some("Example Channel"));
        assert_eq!(
            channel.thumbnail_url.as_deref(),
            Some("https://yt3.ggpht.com/medium.jpg")
        );
        assert_eq!(channel.uploads_playlist_id, None);
    }

    #[test]
    fn channel_avatar_falls_back_to_default() {
        let json = r#"{
            "items": [{
                "snippet": {
                    "title": "Example Channel",
                    "thumbnails": {
                        "default": {"url": "https://yt3.ggpht.com/default.jpg"}
                    }
                }
            }]
        }"#;
        let response: ChannelListResponse = serde_json::from_str(json).expect("parse");
        let channel = map_channel_list("UC123", response).expect("map");
        assert_eq!(
            channel.thumbnail_url.as_deref(),
            Some("https://yt3.ggpht.com/default.jpg")
        );
    }

    #[test]
    fn errors_when_channel_is_missing() {
        let response: ChannelListResponse =
            serde_json::from_str(r#"{"items": []}"#).expect("parse");
        let err = map_channel_list("UC123", response).expect_err("empty items should fail");
        assert!(err.to_string().contains("UC123"));
    }

    #[derive(Default)]
    struct MockYoutubeRepo {
        cached: std::sync::Mutex<Option<YoutubeChannel>>,
        upserted: std::sync::Mutex<Vec<YoutubeChannel>>,
    }

    #[async_trait]
    impl YoutubeRepo for MockYoutubeRepo {
        async fn replace_subscriptions(&self, _channel_ids: &[String]) -> anyhow::Result<()> {
            unimplemented!()
        }
        async fn upsert_channels(&self, channels: &[YoutubeChannel]) -> anyhow::Result<()> {
            self.upserted.lock().unwrap().extend_from_slice(channels);
            Ok(())
        }
        async fn get_channel(&self, channel_id: &str) -> anyhow::Result<Option<YoutubeChannel>> {
            Ok(self
                .cached
                .lock()
                .unwrap()
                .as_ref()
                .filter(|channel| channel.channel_id == channel_id)
                .cloned())
        }
        async fn get_all_subscribed_channel_ids(&self) -> anyhow::Result<Vec<String>> {
            unimplemented!()
        }
        async fn insert_missing_videos(&self, _videos: &[YoutubeVideo]) -> anyhow::Result<usize> {
            unimplemented!()
        }
        async fn list_videos(&self, _include_seen: bool) -> anyhow::Result<Vec<YoutubeVideo>> {
            unimplemented!()
        }
        async fn mark_seen(&self, _video_id: &str) -> anyhow::Result<()> {
            unimplemented!()
        }
        async fn get_liked_at(&self, _video_id: &str) -> anyhow::Result<Option<i64>> {
            unimplemented!()
        }
        async fn insert_like(&self, _video_id: &str, _liked_at: i64) -> anyhow::Result<()> {
            unimplemented!()
        }
        async fn get_watch_video(&self, _video_id: &str) -> anyhow::Result<Option<YoutubeVideo>> {
            unimplemented!()
        }
        async fn list_watch_queue(
            &self,
            _query: &WatchQueueQuery,
        ) -> anyhow::Result<Vec<WatchQueueRow>> {
            unimplemented!()
        }
        async fn watch_duration_stats(
            &self,
            _filters: &crate::dto::WatchFilters,
        ) -> anyhow::Result<crate::dto::WatchDurationStats> {
            unimplemented!()
        }
        async fn list_channels_for_filter(&self) -> anyhow::Result<Vec<YoutubeChannel>> {
            unimplemented!()
        }
    }

    #[tokio::test]
    async fn resolve_channel_uses_complete_cached_row_without_api_call() {
        let cached = YoutubeChannel {
            channel_id: "UC123".to_owned(),
            title: Some("Cached Name".to_owned()),
            thumbnail_url: Some("https://yt3.ggpht.com/cached.jpg".to_owned()),
            uploads_playlist_id: None,
        };
        let repo = MockYoutubeRepo::default();
        *repo.cached.lock().unwrap() = Some(cached.clone());

        let channel = resolve_channel(&repo, "UC123", || async {
            panic!("API should not be called on a cache hit")
        })
        .await
        .expect("resolve");

        assert_eq!(channel.title, cached.title);
        assert_eq!(channel.thumbnail_url, cached.thumbnail_url);
        assert!(repo.upserted.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn resolve_channel_fetches_and_stores_incomplete_cached_row() {
        let repo = MockYoutubeRepo::default();
        *repo.cached.lock().unwrap() = Some(YoutubeChannel {
            channel_id: "UC123".to_owned(),
            title: Some("Cached Name".to_owned()),
            thumbnail_url: None,
            uploads_playlist_id: None,
        });
        let fetched = YoutubeChannel {
            channel_id: "UC123".to_owned(),
            title: Some("API Name".to_owned()),
            thumbnail_url: Some("https://yt3.ggpht.com/new.jpg".to_owned()),
            uploads_playlist_id: None,
        };
        let expected = fetched.clone();

        let channel = resolve_channel(&repo, "UC123", || async { Ok(fetched) })
            .await
            .expect("resolve");

        assert_eq!(channel.title, expected.title);
        assert_eq!(channel.thumbnail_url, expected.thumbnail_url);
        assert_eq!(repo.upserted.lock().unwrap().as_slice(), &[expected]);
    }

    #[tokio::test]
    async fn fetch_channel_from_requests_channels_list() {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("bind fake api");
        let addr = listener.local_addr().expect("local addr");
        let body = r#"{"items":[{"snippet":{"title":"Example Channel","thumbnails":{"medium":{"url":"https://yt3.ggpht.com/medium.jpg"}}}}]}"#;
        let response_body = body.to_owned();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let mut buf = [0u8; 4096];
            let n = socket.read(&mut buf).await.expect("read request");
            let request = String::from_utf8_lossy(&buf[..n]);
            assert!(request.starts_with("GET /youtube/v3/channels?part=snippet&id=UC123 "));
            assert!(
                request
                    .to_ascii_lowercase()
                    .contains("authorization: bearer test-token")
            );
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                response_body.len(),
                response_body
            );
            socket
                .write_all(response.as_bytes())
                .await
                .expect("write response");
        });

        let client = super::token::http_client().expect("http client");
        let endpoint = format!("http://{addr}/youtube/v3/channels");
        let channel = fetch_channel_from(&client, &endpoint, "test-token", "UC123")
            .await
            .expect("fetch channel");
        server.await.expect("server joined");

        assert_eq!(channel.channel_id, "UC123");
        assert_eq!(channel.title.as_deref(), Some("Example Channel"));
        assert_eq!(
            channel.thumbnail_url.as_deref(),
            Some("https://yt3.ggpht.com/medium.jpg")
        );
    }
}
