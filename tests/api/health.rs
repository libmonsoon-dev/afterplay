use crate::common::TestApp;

#[tokio::test]
async fn serves_health() {
    let app = TestApp::new().await.expect("app");
    let resp = app.health().await.expect("request");
    assert_eq!(resp.status(), reqwest::StatusCode::OK);
    assert_eq!(resp.text().await.expect("body"), "ok");
    app.shutdown().await;
}
