use reqwest::StatusCode;
use reqwest::redirect::Policy;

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

fn no_redirects() -> reqwest::Client {
    reqwest::Client::builder()
        .redirect(Policy::none())
        .build()
        .expect("client")
}

#[tokio::test]
async fn serves_home_page_once_signed_in() {
    let app = TestApp::new().await.expect("app");
    save_shared(&app, "refresh_token", "1//refresh").await;

    let resp = app.home().await.expect("request");
    assert_eq!(resp.status(), StatusCode::OK);

    let body = resp.text().await.expect("body");
    assert!(body.contains("Afterplay"));
    app.shutdown().await;
}

#[tokio::test]
async fn signed_out_home_redirects_to_login() {
    let app = TestApp::new().await.expect("app");

    let resp = no_redirects()
        .get(app.url("/"))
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

    let html_resp = no_redirects()
        .get(app.url("/"))
        .header(reqwest::header::ACCEPT, "text/html")
        .send()
        .await
        .expect("html request");

    assert_eq!(html_resp.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        html_resp
            .headers()
            .get(reqwest::header::LOCATION)
            .expect("html location header"),
        "/login"
    );
    app.shutdown().await;
}

#[tokio::test]
async fn blank_refresh_token_does_not_count_as_signed_in() {
    let app = TestApp::new().await.expect("app");
    save_shared(&app, "refresh_token", "   ").await;

    let resp = no_redirects()
        .get(app.url("/"))
        .send()
        .await
        .expect("request");

    assert_eq!(resp.status(), StatusCode::SEE_OTHER);
    app.shutdown().await;
}

#[tokio::test]
async fn unknown_route_returns_404() {
    let app = TestApp::new().await.expect("app");
    let resp = app
        .client
        .get(app.url("/definitely-not-a-page"))
        .send()
        .await
        .expect("request");
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    app.shutdown().await;
}
