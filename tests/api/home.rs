use crate::common::TestApp;

#[tokio::test]
async fn serves_home_page() {
    let app = TestApp::new().await.expect("app");
    let resp = app.home().await.expect("request");
    assert_eq!(resp.status(), reqwest::StatusCode::OK);

    let body = resp.text().await.expect("body");
    assert!(body.contains("Afterplay"));
    assert!(body.contains("/swagger-ui"));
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
    assert_eq!(resp.status(), reqwest::StatusCode::NOT_FOUND);
    app.shutdown().await;
}
