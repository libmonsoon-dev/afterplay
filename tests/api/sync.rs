use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::time::timeout;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;

use afterplay::sync::SyncMessage;

use crate::common::TestApp;

const STEP_TIMEOUT: Duration = Duration::from_secs(5);

fn websocket_url(app: &TestApp) -> String {
    app.url("/api/v1/sync").replace("http://", "ws://")
}

async fn next_message<S>(socket: &mut S) -> SyncMessage
where
    S: StreamExt<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    let frame = timeout(STEP_TIMEOUT, socket.next())
        .await
        .expect("sync message within timeout")
        .expect("socket still open")
        .expect("frame decoded");

    match frame {
        Message::Text(text) => SyncMessage::decode(text.as_bytes()).expect("decode sync message"),
        Message::Binary(bytes) => SyncMessage::decode(&bytes).expect("decode sync message"),
        other => panic!("unexpected frame: {other:?}"),
    }
}

#[tokio::test]
async fn greets_the_peer_and_answers_ping() {
    let app = TestApp::new().await.expect("boot test app");
    let (mut socket, _response) = connect_async(websocket_url(&app))
        .await
        .expect("open sync websocket");

    match next_message(&mut socket).await {
        SyncMessage::Hello { site_id, .. } => assert_eq!(site_id.len(), 16, "site id is 16 bytes"),
        other => panic!("expected Hello, got {other:?}"),
    }

    socket
        .send(Message::Text("{\"type\":\"ping\"}".into()))
        .await
        .expect("send ping");

    assert_eq!(
        next_message(&mut socket).await,
        SyncMessage::Pong,
        "engine should answer Ping with Pong"
    );

    socket.close(None).await.expect("close socket");
    app.shutdown().await;
}
