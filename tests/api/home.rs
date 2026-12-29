use reqwest::StatusCode;
use reqwest::redirect::Policy;

use crate::common::TestApp;

fn no_redirects() -> reqwest::Client {
    reqwest::Client::builder()
        .redirect(Policy::none())
        .build()
        .expect("client")
}

#[tokio::test]
async fn root_redirects_to_watch() {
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
        "/watch"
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
        "/watch"
    );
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
