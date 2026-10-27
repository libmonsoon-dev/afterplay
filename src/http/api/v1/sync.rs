use std::net::SocketAddr;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, State};
use axum::response::Response;
use futures_util::{SinkExt, StreamExt};
use tokio::sync::mpsc;
use utoipa_axum::router::OpenApiRouter;

use crate::http::state::AppState;
use crate::sync::SessionKind;
use crate::sync::protocol::SyncMessage;
use crate::sync::session::{self, SessionContext};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().route("/sync", axum::routing::get(handshake))
}

async fn handshake(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    upgrade: WebSocketUpgrade,
) -> Response {
    upgrade.on_upgrade(move |socket| serve(socket, state, addr))
}

async fn serve(socket: WebSocket, state: AppState, addr: SocketAddr) {
    let (mut sink, mut stream) = socket.split();
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<SyncMessage>();
    let (in_tx, in_rx) = mpsc::unbounded_channel::<SyncMessage>();

    let writer = tokio::spawn(async move {
        while let Some(message) = out_rx.recv().await {
            let Ok(text) = message.encode() else {
                continue;
            };
            if sink.send(Message::Text(text.into())).await.is_err() {
                break;
            }
        }
    });

    let reader = tokio::spawn(async move {
        while let Some(item) = stream.next().await {
            let message = match item {
                Ok(Message::Text(text)) => SyncMessage::decode(text.as_bytes()).ok(),
                Ok(Message::Binary(bytes)) => SyncMessage::decode(&bytes).ok(),
                Ok(Message::Close(_)) | Err(_) => break,
                Ok(_) => None,
            };
            if let Some(message) = message
                && in_tx.send(message).is_err()
            {
                break;
            }
        }
    });

    tracing::info!(%addr, "accepted inbound sync connection");
    let ctx = SessionContext {
        db: std::sync::Arc::clone(&state.db),
        sync: std::sync::Arc::clone(&state.sync),
        kind: SessionKind::Inbound,
        addr: Some(addr),
        peer_hint: None,
    };
    session::run_engine(ctx, out_tx, in_rx, state.cancel.clone()).await;

    writer.abort();
    reader.abort();
}
