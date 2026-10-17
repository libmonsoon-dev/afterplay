use std::net::{Ipv4Addr, SocketAddr};

use crate::common::TestApp;

#[tokio::test]
async fn serves_empty_peer_list_by_default() {
    let app = TestApp::new().await.expect("app");
    let resp = app.peer().await.expect("request");
    assert_eq!(resp.status(), reqwest::StatusCode::OK);

    let peers: Vec<serde_json::Value> = resp.json().await.expect("json body");
    assert!(peers.is_empty());
    app.shutdown().await;
}

#[tokio::test]
async fn serves_announced_peers() {
    let app = TestApp::new().await.expect("app");
    app.announce_peer(SocketAddr::from((Ipv4Addr::LOCALHOST, 4000)));

    let resp = app.peer().await.expect("request");
    assert_eq!(resp.status(), reqwest::StatusCode::OK);

    let peers: Vec<serde_json::Value> = resp.json().await.expect("json body");
    assert_eq!(peers.len(), 1);
    assert_eq!(peers[0]["addr"], "127.0.0.1:4000");
    assert!(peers[0]["id"].is_string());
    assert!(peers[0].get("first_seen").is_none());
    assert!(peers[0].get("last_seen").is_none());
    app.shutdown().await;
}
