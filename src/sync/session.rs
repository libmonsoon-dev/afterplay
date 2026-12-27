//! Shared sync engine.
//!
//! Both the inbound (axum) and outbound (tungstenite) transports reduce a
//! websocket to two channels: one carrying decoded messages from the peer, and
//! one the engine uses to hand messages back. This module owns the engine so
//! the transports only deal with their respective socket types.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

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

/// How often an established session asks the peer for its changes.
///
/// The MVP keeps no per-peer watermark, so each request is a full resync from
/// version 0; cr-sqlite applies duplicates idempotently.
pub const RESYNC_INTERVAL: Duration = Duration::from_secs(5);

/// Runs the protocol on top of the given channels until either the peer
/// disconnects or the application shuts down.
pub async fn run_engine(
    ctx: SessionContext,
    out_tx: mpsc::UnboundedSender<SyncMessage>,
    in_rx: mpsc::UnboundedReceiver<SyncMessage>,
    cancel: CancellationToken,
) {
    run_engine_with_interval(ctx, out_tx, in_rx, cancel, RESYNC_INTERVAL).await;
}

/// Same as [`run_engine`], with an explicit resync interval (used by tests).
pub async fn run_engine_with_interval(
    ctx: SessionContext,
    out_tx: mpsc::UnboundedSender<SyncMessage>,
    mut in_rx: mpsc::UnboundedReceiver<SyncMessage>,
    cancel: CancellationToken,
    resync_interval: Duration,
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

    // The Hello handler already sends the initial ChangesRequest, so the first
    // timer tick waits for a full interval.
    let mut resync = tokio::time::interval_at(
        tokio::time::Instant::now() + resync_interval,
        resync_interval,
    );
    resync.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    let mut state = EngineState {
        remote_site_id: None,
        id,
    };

    loop {
        tokio::select! {
            _ = cancel.cancelled() => break,
            _ = resync.tick() => {
                let _ = out_tx.send(SyncMessage::ChangesRequest { since: 0 });
            }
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
                    ctx.sync.write().await.set_syncing(self.id, true);
                    let send_result = out_tx.send(SyncMessage::Changes { changes });
                    ctx.sync.write().await.set_syncing(self.id, false);
                    let _ = send_result;
                }
            }
            SyncMessage::Changes { changes } => {
                if !changes.is_empty() {
                    ctx.sync.write().await.set_syncing(self.id, true);
                    let result = ctx.db.apply_changes(&changes).await;
                    ctx.sync.write().await.set_syncing(self.id, false);
                    let applied = result?;
                    tracing::debug!(session = %self.id, applied, "applied remote changes");
                }
            }
            SyncMessage::Ping => {
                let _ = out_tx.send(SyncMessage::Pong);
            }
            SyncMessage::Pong => {}
        }
        Ok(())
    }
}
