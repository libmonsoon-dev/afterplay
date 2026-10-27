//! Outbound sync connections.
//!
//! When a peer shows up in the discovery snapshot the manager asks this module
//! to open a websocket to it. The socket is bridged onto the same channel-based
//! engine the inbound handler uses.

use std::net::SocketAddr;

use futures_util::{SinkExt, StreamExt};
use tokio::sync::mpsc;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_util::sync::CancellationToken;

use super::protocol::SyncMessage;
use super::session::{self, SessionContext};

/// Dial `addr` and run the sync protocol until the connection drops or the
/// application shuts down.
pub async fn connect(addr: SocketAddr, ctx: SessionContext, cancel: CancellationToken) {
    let url = format!("ws://{addr}/api/v1/sync");
    let socket = match connect_async(&url).await {
        Ok((socket, _response)) => socket,
        Err(err) => {
            tracing::warn!(?err, %url, "failed to open outbound sync connection");
            return;
        }
    };
    tracing::info!(%url, "opened outbound sync connection");

    let (mut sink, mut stream) = socket.split();
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<SyncMessage>();
    let (in_tx, in_rx) = mpsc::unbounded_channel::<SyncMessage>();

    let writer = tokio::spawn(async move {
        while let Some(message) = out_rx.recv().await {
            let Ok(text) = message.encode() else {
                continue;
            };
            if sink.send(WsMessage::Text(text.into())).await.is_err() {
                break;
            }
        }
    });

    let reader = tokio::spawn(async move {
        while let Some(item) = stream.next().await {
            let message = match item {
                Ok(WsMessage::Text(text)) => SyncMessage::decode(text.as_bytes()).ok(),
                Ok(WsMessage::Binary(bytes)) => SyncMessage::decode(&bytes).ok(),
                Ok(WsMessage::Close(_)) | Err(_) => break,
                Ok(_) => None,
            };
            if let Some(message) = message
                && in_tx.send(message).is_err()
            {
                break;
            }
        }
    });

    session::run_engine(ctx, out_tx, in_rx, cancel).await;

    writer.abort();
    reader.abort();
}
