use reqwest::StatusCode;
use reqwest::redirect::Policy;

use crate::common::TestApp;

const CLIENT_ID: &str = "test-client.apps.googleusercontent.com";
const CLIENT_SECRET: &str = "test-secret";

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

async fn seed_client(app: &TestApp) {
    save_shared(app, "google_client_id", CLIENT_ID).await;
    save_shared(app, "google_client_secret", CLIENT_SECRET).await;
}

fn no_redirects() -> reqwest::Client {
    reqwest::Client::builder()
        .redirect(Policy::none())
        .build()
        .expect("client")
}

async fn login(app: &TestApp) -> reqwest::Response {
    no_redirects()
        .get(app.url("/api/v1/auth/google/login"))
        .send()
        .await
        .expect("login request")
}

#[tokio::test]
async fn login_redirects_to_google_with_the_stored_client_id() {
    let app = TestApp::new().await.expect("app");
    seed_client(&app).await;

    let resp = login(&app).await;
    assert_eq!(resp.status(), StatusCode::SEE_OTHER);

    let location = resp
        .headers()
        .get(reqwest::header::LOCATION)
        .expect("location header")
        .to_str()
        .expect("location is ascii")
        .to_string();

    assert!(
        location.starts_with("https://accounts.google.com/o/oauth2/v2/auth?"),
        "unexpected location: {location}"
    );
    assert!(
        location.contains(&format!("client_id={CLIENT_ID}")),
        "missing client id: {location}"
    );
    assert!(
        !location.contains("client_id=&"),
        "empty client id: {location}"
    );
    assert!(
        location.contains(
            "redirect_uri=http%3A%2F%2F127.0.0.1%3A8888%2Fapi%2Fv1%2Fauth%2Fgoogle%2Fcallback"
        ),
        "unexpected redirect uri: {location}"
    );
    app.shutdown().await;
}

#[tokio::test]
async fn login_fails_loudly_without_credentials() {
    let app = TestApp::new().await.expect("app");

    let resp = login(&app).await;
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);

    let body = resp.text().await.expect("body");
    assert!(
        body.contains("google oauth is not configured"),
        "unexpected body: {body}"
    );
    app.shutdown().await;
}

#[tokio::test]
async fn login_fails_loudly_with_blank_credentials() {
    let app = TestApp::new().await.expect("app");
    save_shared(&app, "google_client_id", "   ").await;
    save_shared(&app, "google_client_secret", CLIENT_SECRET).await;

    let resp = login(&app).await;
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    app.shutdown().await;
}

#[tokio::test]
async fn callback_redirects_home_on_google_error() {
    let app = TestApp::new().await.expect("app");

    let resp = no_redirects()
        .get(app.url("/api/v1/auth/google/callback?error=access_denied"))
        .send()
        .await
        .expect("callback request");

    assert_eq!(resp.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        resp.headers()
            .get(reqwest::header::LOCATION)
            .expect("location header"),
        "/"
    );
    app.shutdown().await;
}

#[tokio::test]
async fn callback_without_a_code_redirects_home() {
    let app = TestApp::new().await.expect("app");

    let resp = no_redirects()
        .get(app.url("/api/v1/auth/google/callback"))
        .send()
        .await
        .expect("callback request");

    assert_eq!(resp.status(), StatusCode::SEE_OTHER);
    app.shutdown().await;
}

#[tokio::test]
async fn callback_without_credentials_fails_before_reaching_google() {
    let app = TestApp::new().await.expect("app");

    let resp = no_redirects()
        .get(app.url("/api/v1/auth/google/callback?code=fake-code"))
        .send()
        .await
        .expect("callback request");

    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    app.shutdown().await;
}
