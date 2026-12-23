use crate::common::TestApp;

const SHARED_KEYS: [&str; 6] = [
    "google_client_id",
    "google_client_secret",
    "access_token",
    "refresh_token",
    "expires_at",
    "last_youtube_sync_at",
];

async fn keys(app: &TestApp) -> serde_json::Value {
    let resp = app
        .client
        .post(app.url("/api/settings_keys"))
        .send()
        .await
        .expect("request keys");
    assert_eq!(resp.status(), reqwest::StatusCode::OK);
    resp.json().await.expect("keys json")
}

async fn values(app: &TestApp) -> serde_json::Value {
    let resp = app
        .client
        .post(app.url("/api/settings_values"))
        .send()
        .await
        .expect("request values");
    assert_eq!(resp.status(), reqwest::StatusCode::OK);
    resp.json().await.expect("values json")
}

async fn save_shared(app: &TestApp, key: &str, value: &str) -> reqwest::Response {
    app.client
        .post(app.url("/api/save_shared_setting"))
        .form(&[("key", key), ("value", value)])
        .send()
        .await
        .expect("save shared setting")
}

async fn save_local(app: &TestApp, key: &str, value: &str) -> reqwest::Response {
    app.client
        .post(app.url("/api/save_local_setting"))
        .form(&[("key", key), ("value", value)])
        .send()
        .await
        .expect("save local setting")
}

#[tokio::test]
async fn settings_page_lists_keys_from_enums() {
    let app = TestApp::new().await.expect("app");
    let resp = app
        .client
        .get(app.url("/settings"))
        .send()
        .await
        .expect("request");
    assert_eq!(resp.status(), reqwest::StatusCode::OK);

    let body = resp.text().await.expect("body");
    assert!(
        body.contains("Shared settings"),
        "missing shared section: {body}"
    );
    assert!(
        body.contains("Local settings"),
        "missing local section: {body}"
    );
    for key in SHARED_KEYS {
        assert!(body.contains(key), "missing shared key {key}: {body}");
    }
    assert!(body.contains("socks5_proxy"), "missing local key: {body}");
    assert_eq!(
        body.matches("<input").count(),
        SHARED_KEYS.len() + 1,
        "expected one input per key: {body}"
    );
    app.shutdown().await;
}

#[tokio::test]
async fn settings_page_shows_saved_values() {
    let app = TestApp::new().await.expect("app");
    assert_eq!(
        save_shared(&app, "google_client_secret", "very-secret")
            .await
            .status(),
        reqwest::StatusCode::OK
    );

    let body = app
        .client
        .get(app.url("/settings"))
        .send()
        .await
        .expect("request")
        .text()
        .await
        .expect("body");
    assert!(body.contains("very-secret"), "missing saved value: {body}");
    app.shutdown().await;
}

#[tokio::test]
async fn settings_keys_are_served_from_enums() {
    let app = TestApp::new().await.expect("app");
    let keys = keys(&app).await;

    let shared: Vec<&str> = keys["shared"]
        .as_array()
        .expect("shared array")
        .iter()
        .map(|key| key.as_str().expect("shared key string"))
        .collect();
    assert_eq!(shared, SHARED_KEYS);

    let local: Vec<&str> = keys["local"]
        .as_array()
        .expect("local array")
        .iter()
        .map(|key| key.as_str().expect("local key string"))
        .collect();
    assert_eq!(local, ["socks5_proxy"]);
    app.shutdown().await;
}

#[tokio::test]
async fn saving_shared_setting_persists_value() {
    let app = TestApp::new().await.expect("app");
    assert_eq!(
        save_shared(&app, "google_client_id", "client-123")
            .await
            .status(),
        reqwest::StatusCode::OK
    );

    let values = values(&app).await;
    let saved = values["shared"]
        .as_array()
        .expect("shared array")
        .iter()
        .find(|entry| entry["key"] == "google_client_id")
        .expect("saved shared entry");
    assert_eq!(saved["value"], "client-123");
    assert!(
        values["local"].as_array().expect("local array").is_empty(),
        "local settings must stay untouched"
    );
    app.shutdown().await;
}

#[tokio::test]
async fn saving_local_setting_persists_value() {
    let app = TestApp::new().await.expect("app");
    assert_eq!(
        save_local(&app, "socks5_proxy", "socks5://127.0.0.1:1080")
            .await
            .status(),
        reqwest::StatusCode::OK
    );

    let values = values(&app).await;
    let saved = values["local"]
        .as_array()
        .expect("local array")
        .iter()
        .find(|entry| entry["key"] == "socks5_proxy")
        .expect("saved local entry");
    assert_eq!(saved["value"], "socks5://127.0.0.1:1080");
    app.shutdown().await;
}

#[tokio::test]
async fn saved_values_are_trimmed() {
    let app = TestApp::new().await.expect("app");

    let resp = save_shared(&app, "google_client_id", "  123  ").await;
    assert_eq!(resp.status(), reqwest::StatusCode::OK);

    let values = values(&app).await;
    let saved = values["shared"]
        .as_array()
        .expect("shared array")
        .iter()
        .find(|entry| entry["key"] == "google_client_id")
        .expect("saved shared entry");
    assert_eq!(saved["value"], "123");
    app.shutdown().await;
}
