//! Drives outbound connections from the UDP discovery snapshot.
//!
//! The manager reacts to the `watch` channel published by the peer registry and
//! opens a connection to every newly discovered peer, making sure each peer is
//! dialed at most once at a time.

use std::collections::HashSet;
use std::sync::Arc;

use tokio::sync::{RwLock, mpsc, watch};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::database::sqlite::Sqlite;
use crate::dto::DiscoveredPeer;

use super::client;
use super::controller::{SessionKind, SyncController};
use super::session::SessionContext;

/// Runs until `cancel` fires, connecting to peers as they are discovered.
pub async fn run(
    db: Arc<Sqlite>,
    mut peers: watch::Receiver<Vec<DiscoveredPeer>>,
    sync: Arc<RwLock<SyncController>>,
    cancel: CancellationToken,
) {
    // Peers whose outbound session is being established or already live.
    let mut dialing: HashSet<Uuid> = HashSet::new();
    let (finished_tx, mut finished_rx) = mpsc::unbounded_channel::<Uuid>();

    loop {
        tokio::select! {
            _ = cancel.cancelled() => break,
            finished = finished_rx.recv() => {
                match finished {
                    Some(peer_id) => { dialing.remove(&peer_id); }
                    None => break,
                }
            }
            changed = peers.changed() => {
                if changed.is_err() {
                    break;
                }
                let snapshot = peers.borrow_and_update().clone();
                for peer in snapshot {
                    if dialing.contains(&peer.id) {
                        continue;
                    }
                    if sync.read().await.has_outbound_to(peer.id) {
                        continue;
                    }
                    dialing.insert(peer.id);
                    let ctx = SessionContext {
                        db: Arc::clone(&db),
                        sync: Arc::clone(&sync),
                        kind: SessionKind::Outbound,
                        addr: Some(peer.addr),
                        peer_hint: Some(peer.id),
                    };
                    let cancel = cancel.clone();
                    let finished_tx = finished_tx.clone();
                    tokio::spawn(async move {
                        client::connect(peer.addr, ctx, cancel).await;
                        let _ = finished_tx.send(peer.id);
                    });
                }
            }
        }
    }

    sync.write().await.close_all();
}
