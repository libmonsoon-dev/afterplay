use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::sync::{RwLock, mpsc};
use tokio::time::{Instant, timeout};
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use afterplay::database::sqlite::{self, Sqlite};
use afterplay::sync::{
    Change, SessionKind, SyncController, SyncIdentity, SyncMessage, SyncValue, session,
};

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

#[tokio::test]
async fn periodically_resyncs_changes_added_after_handshake() {
    let db = Arc::new(Sqlite::new(sqlite::Config::for_test()).await.expect("db"));
    let site_id = db.site_id().await.expect("site id");
    let sync = Arc::new(RwLock::new(SyncController::new(SyncIdentity {
        peer_id: Uuid::new_v4(),
        site_id: site_id.clone(),
    })));
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<SyncMessage>();
    let (in_tx, in_rx) = mpsc::unbounded_channel::<SyncMessage>();
    let cancel = CancellationToken::new();
    let ctx = session::SessionContext {
        db: Arc::clone(&db),
        sync,
        kind: SessionKind::Inbound,
        addr: None,
        peer_hint: None,
    };
    let engine = tokio::spawn(session::run_engine_with_interval(
        ctx,
        out_tx,
        in_rx,
        cancel.clone(),
        Duration::from_millis(50),
    ));

    let first = timeout(STEP_TIMEOUT, out_rx.recv())
        .await
        .expect("hello within timeout")
        .expect("channel open");
    assert!(matches!(first, SyncMessage::Hello { .. }));

    let remote_site_id = vec![7u8; 16];
    in_tx
        .send(SyncMessage::Hello {
            peer_id: Uuid::new_v4(),
            site_id: remote_site_id.clone(),
        })
        .expect("send hello");
    let initial = timeout(STEP_TIMEOUT, out_rx.recv())
        .await
        .expect("initial request within timeout")
        .expect("channel open");
    assert_eq!(initial, SyncMessage::ChangesRequest { since: 0 });

    // A local write arriving after the handshake must be picked up by the
    // periodic resync rather than waiting for a new connection.
    let late = SyncValue::Text("Late video".into());
    db.apply_changes(&[Change {
        table: "youtube_videos".into(),
        pk: vec![1, 0x0b, 2, b'v', b'1'],
        cid: "title".into(),
        val: late.clone(),
        col_version: 1,
        db_version: 1,
        site_id: site_id.clone(),
        cl: 1,
        seq: 0,
    }])
    .await
    .expect("apply local change");

    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let message = timeout(STEP_TIMEOUT, out_rx.recv())
            .await
            .expect("periodic request within timeout")
            .expect("channel open");
        assert_eq!(message, SyncMessage::ChangesRequest { since: 0 });
        let changes = db.changes_since(0, &remote_site_id).await.expect("changes");
        if changes.iter().any(|change| change.val == late) {
            in_tx
                .send(SyncMessage::Changes { changes })
                .expect("send changes");
            break;
        }
        assert!(Instant::now() < deadline, "late change was never resynced");
    }

    in_tx.send(SyncMessage::Ping).expect("send ping");
    let pong = timeout(STEP_TIMEOUT, out_rx.recv())
        .await
        .expect("pong within timeout")
        .expect("channel open");
    assert_eq!(pong, SyncMessage::Pong);

    cancel.cancel();
    engine.await.expect("engine join");
    db.finalize().await.expect("finalize cr-sqlite");
}
