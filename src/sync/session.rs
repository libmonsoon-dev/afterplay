//! Shared sync engine.
//!
//! Both the inbound (axum) and outbound (tungstenite) transports reduce a
//! websocket to two channels: one carrying decoded messages from the peer, and
//! one the engine uses to hand messages back. This module owns the engine so
//! the transports only deal with their respective socket types.

use std::net::SocketAddr;
use std::sync::Arc;

use tokio::sync::{RwLock, mpsc};
use tokio_util::sync::CancellationToken;

use crate::database::sqlite::Sqlite;

use super::controller::{SessionKind, SyncController, SyncSession};
use super::protocol::SyncMessage;

/// Everything a session needs to talk to the rest of the application.
#[derive(Clone)]
pub struct SessionContext {
    pub db: Arc<Sqlite>,
    pub sync: Arc<RwLock<SyncController>>,
    pub kind: SessionKind,
    pub addr: Option<SocketAddr>,
    /// Peer this session was dialed for, when known up front.
    pub peer_hint: Option<uuid::Uuid>,
}

/// Runs the protocol on top of the given channels until either the peer
/// disconnects or the application shuts down.
pub async fn run_engine(
    ctx: SessionContext,
    out_tx: mpsc::UnboundedSender<SyncMessage>,
    mut in_rx: mpsc::UnboundedReceiver<SyncMessage>,
    cancel: CancellationToken,
) {
    let identity = ctx.sync.read().await.identity().clone();
    let session = SyncSession::new(ctx.kind, ctx.addr, out_tx.clone());
    let id = session.id;
    ctx.sync.write().await.register(session);
    if let Some(peer_id) = ctx.peer_hint {
        ctx.sync.write().await.set_peer_hint(id, peer_id);
    }

    let _ = out_tx.send(SyncMessage::Hello {
        peer_id: identity.peer_id,
        site_id: identity.site_id,
    });

    let mut state = EngineState {
        remote_site_id: None,
        id,
    };

    loop {
        tokio::select! {
            _ = cancel.cancelled() => break,
            incoming = in_rx.recv() => {
                let Some(message) = incoming else { break };
                if let Err(err) = state.handle(&ctx, &out_tx, message).await {
                    tracing::warn!(?err, session = %id, "sync session failed to handle message");
                }
            }
        }
    }

    ctx.sync.write().await.unregister(id);
    tracing::debug!(session = %id, "sync session closed");
}

struct EngineState {
    remote_site_id: Option<Vec<u8>>,
    id: uuid::Uuid,
}

impl EngineState {
    async fn handle(
        &mut self,
        ctx: &SessionContext,
        out_tx: &mpsc::UnboundedSender<SyncMessage>,
        message: SyncMessage,
    ) -> anyhow::Result<()> {
        match message {
            SyncMessage::Hello { peer_id, site_id } => {
                tracing::info!(session = %self.id, %peer_id, "sync peer identified");
                ctx.sync
                    .write()
                    .await
                    .identify(self.id, peer_id, site_id.clone());
                self.remote_site_id = Some(site_id);
                // Ask for everything the peer has; the MVP keeps no per-peer
                // watermark, so the request always starts from zero.
                let _ = out_tx.send(SyncMessage::ChangesRequest { since: 0 });
            }
            SyncMessage::ChangesRequest { since } => {
                let exclude = self.remote_site_id.clone().unwrap_or_default();
                let changes = ctx.db.changes_since(since, &exclude).await?;
                if !changes.is_empty() {
                    tracing::debug!(session = %self.id, count = changes.len(), "sending changes");
                    let _ = out_tx.send(SyncMessage::Changes { changes });
                }
            }
            SyncMessage::Changes { changes } => {
                let applied = ctx.db.apply_changes(&changes).await?;
                tracing::info!(session = %self.id, applied, "applied remote changes");
            }
            SyncMessage::Ping => {
                let _ = out_tx.send(SyncMessage::Pong);
            }
            SyncMessage::Pong => {}
        }
        Ok(())
    }
}
