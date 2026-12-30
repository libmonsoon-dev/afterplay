use reqwest::StatusCode;
use reqwest::redirect::Policy;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

use crate::common::TestApp;

async fn save_shared(app: &TestApp, key: &str, value: &str) {
    let resp = app
        .client
        .post(app.url("/api/save_shared_setting"))
        .form(&[("key", key), ("value", value)])
        .send()
        .await
        .expect("save shared setting");
    assert_eq!(resp.status(), StatusCode::OK);
}

async fn save_local(app: &TestApp, key: &str, value: &str) {
    let resp = app
        .client
        .post(app.url("/api/save_local_setting"))
        .form(&[("key", key), ("value", value)])
        .send()
        .await
        .expect("save local setting");
    assert_eq!(resp.status(), StatusCode::OK);
}

fn no_redirects() -> reqwest::Client {
    reqwest::Client::builder()
        .redirect(Policy::none())
        .build()
        .expect("client")
}

/// A minimal SOCKS5 server that reports the CONNECT target and refuses the
/// tunnel. HTTPS over SOCKS5 starts with a CONNECT handshake, so this proves
/// the YouTube API request was routed through the configured proxy.
async fn spawn_fake_socks5() -> (String, oneshot::Receiver<String>) {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("bind fake socks5");
    let addr = listener.local_addr().expect("local addr");
    let (tx, rx) = oneshot::channel();

    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept proxy client");

        let mut header = [0u8; 2];
        socket.read_exact(&mut header).await.expect("read greeting");
        assert_eq!(header[0], 0x05);
        let mut methods = vec![0u8; header[1] as usize];
        socket.read_exact(&mut methods).await.expect("read methods");
        socket
            .write_all(&[0x05, 0x00])
            .await
            .expect("write socks greeting");

        let mut request_header = [0u8; 4];
        socket
            .read_exact(&mut request_header)
            .await
            .expect("read connect header");
        assert_eq!(&request_header[..3], &[0x05, 0x01, 0x00]);
        let target = match request_header[3] {
            0x01 => {
                let mut addr_port = [0u8; 6];
                socket.read_exact(&mut addr_port).await.expect("read ipv4");
                format!(
                    "{}.{}.{}.{}",
                    addr_port[0], addr_port[1], addr_port[2], addr_port[3]
                )
            }
            0x03 => {
                let mut len = [0u8; 1];
                socket.read_exact(&mut len).await.expect("read domain len");
                let mut addr_port = vec![0u8; len[0] as usize + 2];
                socket
                    .read_exact(&mut addr_port)
                    .await
                    .expect("read domain and port");
                String::from_utf8_lossy(&addr_port[..len[0] as usize]).into_owned()
            }
            0x04 => {
                let mut addr_port = [0u8; 18];
                socket.read_exact(&mut addr_port).await.expect("read ipv6");
                "ipv6".to_owned()
            }
            atyp => panic!("unexpected socks address type {atyp}"),
        };
        socket
            .write_all(&[0x05, 0x05, 0x00, 0x01, 127, 0, 0, 1, 0, 0])
            .await
            .expect("write socks failure reply");
        let _ = tx.send(target);
    });

    (format!("socks5h://{addr}"), rx)
}

#[tokio::test]
async fn subscriptions_page_renders_when_signed_in() {
    let app = TestApp::new().await.expect("app");
    save_shared(&app, "refresh_token", "1//refresh").await;

    let resp = app
        .client
        .get(app.url("/subscriptions"))
        .send()
        .await
        .expect("request");
    assert_eq!(resp.status(), StatusCode::OK);

    let body = resp.text().await.expect("body");
    for expected in [
        "Subscriptions",
        "Add",
        "Save",
        "No videos added yet",
        "Channel image",
        "Channel name",
        "Title",
        "Thumbnail",
        "Published",
    ] {
        assert!(body.contains(expected), "missing {expected}: {body}");
    }
    assert!(!body.contains("Video ID"), "Video ID column still rendered");
    app.shutdown().await;
}

#[tokio::test]
async fn signed_out_subscriptions_redirects_to_login() {
    let app = TestApp::new().await.expect("app");

    let resp = no_redirects()
        .get(app.url("/subscriptions"))
        .send()
        .await
        .expect("request");
    assert_eq!(resp.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        resp.headers()
            .get(reqwest::header::LOCATION)
            .expect("location header"),
        "/login"
    );
    app.shutdown().await;
}

#[tokio::test]
async fn invalid_video_url_reports_an_error() {
    let app = TestApp::new().await.expect("app");
    save_shared(&app, "refresh_token", "1//refresh").await;
    save_shared(&app, "access_token", "test-access-token").await;

    let resp = app
        .client
        .post(app.url("/api/fetch_video_details"))
        .json(&serde_json::json!({ "url": "https://example.com/watch?v=dQw4w9WgXcQ" }))
        .send()
        .await
        .expect("request");

    let body = resp.text().await.expect("body");
    assert!(
        body.contains("invalid YouTube video URL"),
        "unexpected response: {body}"
    );
    app.shutdown().await;
}

#[tokio::test]
async fn missing_access_token_reports_sign_in_error() {
    let app = TestApp::new().await.expect("app");
    save_shared(&app, "refresh_token", "1//refresh").await;

    let resp = app
        .client
        .post(app.url("/api/fetch_video_details"))
        .json(&serde_json::json!({ "url": "https://youtu.be/dQw4w9WgXcQ" }))
        .send()
        .await
        .expect("request");

    let body = resp.text().await.expect("body");
    assert!(
        body.contains("Google access token is missing"),
        "unexpected response: {body}"
    );
    app.shutdown().await;
}

#[tokio::test]
async fn routes_youtube_api_through_configured_socks5_proxy() {
    let app = TestApp::new().await.expect("app");
    save_shared(&app, "refresh_token", "1//refresh").await;
    save_shared(&app, "access_token", "test-access-token").await;
    let (proxy_url, observed_target) = spawn_fake_socks5().await;
    save_local(&app, "socks5_proxy", &proxy_url).await;

    let resp = app
        .client
        .post(app.url("/api/fetch_video_details"))
        .json(&serde_json::json!({ "url": "https://youtu.be/dQw4w9WgXcQ" }))
        .send()
        .await
        .expect("request");
    let body = resp.text().await.expect("body");
    assert!(
        body.contains("send videos.list request"),
        "proxy failure should surface: {body}"
    );

    let target = observed_target.await.expect("proxy should see CONNECT");
    assert_eq!(target, "www.googleapis.com");
    app.shutdown().await;
}

#[tokio::test]
async fn save_videos_deduplicates_by_video_id() {
    let app = TestApp::new().await.expect("app");
    save_shared(&app, "refresh_token", "1//refresh").await;

    let payload = serde_json::json!({
        "videos": [{
            "video_id": "dQw4w9WgXcQ",
            "channel_id": "UC123",
            "channel_title": "Example Channel",
            "channel_thumbnail_url": null,
            "title": "Example Video",
            "thumbnail_url": null,
            "published_at": 1714561800,
            "duration_seconds": 333
        }]
    });
    let first = app
        .client
        .post(app.url("/api/save_videos"))
        .json(&payload)
        .send()
        .await
        .expect("first save");
    assert_eq!(first.status(), StatusCode::OK);
    assert_eq!(first.json::<usize>().await.expect("first count"), 1);

    let second = app
        .client
        .post(app.url("/api/save_videos"))
        .json(&payload)
        .send()
        .await
        .expect("second save");
    assert_eq!(second.status(), StatusCode::OK);
    assert_eq!(second.json::<usize>().await.expect("second count"), 0);
    app.shutdown().await;
}

#[tokio::test]
async fn save_videos_upgrades_type_from_exact_url_hint() {
    let app = TestApp::new().await.expect("app");
    save_shared(&app, "refresh_token", "1//refresh").await;

    let mut video = serde_json::json!({
        "video_id": "dQw4w9WgXcQ",
        "channel_id": "UC123",
        "channel_title": "Example Channel",
        "channel_thumbnail_url": null,
        "title": "Example Video",
        "thumbnail_url": null,
        "published_at": 1714561800,
        "duration_seconds": 333
    });
    let payload = serde_json::json!({ "videos": [video.clone()] });
    let resp = app
        .client
        .post(app.url("/api/save_videos"))
        .json(&payload)
        .send()
        .await
        .expect("initial save");
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.json::<usize>().await.expect("count"), 1);

    video["video_type"] = serde_json::json!(1);
    let resp = app
        .client
        .post(app.url("/api/save_videos"))
        .json(&serde_json::json!({ "videos": [video.clone()] }))
        .send()
        .await
        .expect("upgrade save");
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.json::<usize>().await.expect("count"), 1);

    video["video_type"] = serde_json::json!(0);
    let resp = app
        .client
        .post(app.url("/api/save_videos"))
        .json(&serde_json::json!({ "videos": [video] }))
        .send()
        .await
        .expect("plain save");
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.json::<usize>().await.expect("count"), 0);

    let resp = app
        .client
        .post(app.url("/api/watch_load_page"))
        .json(&serde_json::json!({ "video_id": "dQw4w9WgXcQ", "filters": {} }))
        .send()
        .await
        .expect("load watch page");
    assert_eq!(resp.status(), StatusCode::OK);
    let body: serde_json::Value = resp.json().await.expect("json");
    assert_eq!(body["video"]["video_type"], 1);
    app.shutdown().await;
}
