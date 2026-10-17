use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use tokio::sync::{mpsc, watch};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::contract::discovery::DiscoveryService;
use crate::contract::server::ServerTrait;
use crate::dto::{DiscoveredPeer, PeerInfo};

const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

pub struct App<Discovery, Server> {
    discovery: Arc<Discovery>,
    server: Server,
}

impl<Discovery, Server> App<Discovery, Server>
where
    Discovery: DiscoveryService,
    Server: ServerTrait,
{
    pub fn new(discovery: Discovery, server: Server) -> Self {
        Self {
            discovery: Arc::new(discovery),
            server,
        }
    }

    pub async fn start(self, cancel: &CancellationToken)
    where
        Discovery: 'static,
        Server: 'static,
    {
        const PEER_CHANNEL_CAPACITY: usize = 1;
        let Self { discovery, server } = self;
        let (peers_tx, peers_rx) = mpsc::channel(PEER_CHANNEL_CAPACITY);
        let (snapshots_tx, snapshots_rx) = watch::channel(Vec::new());
        let handles = vec![
            tokio::spawn(Self::run_discovery_broadcast(
                Arc::clone(&discovery),
                cancel.clone(),
            )),
            tokio::spawn(Self::run_discovery_listen(
                Arc::clone(&discovery),
                cancel.clone(),
                peers_tx,
            )),
            tokio::spawn(Self::run_peer_registry(peers_rx, snapshots_tx)),
            tokio::spawn(Self::run_server(server, cancel.clone(), snapshots_rx)),
        ];

        cancel.cancelled().await;

        let join = async {
            for handle in handles {
                let _ = handle.await;
            }
        };
        if tokio::time::timeout(SHUTDOWN_TIMEOUT, join).await.is_err() {
            tracing::warn!("discovery tasks did not shut down within timeout");
        }
    }

    fn fail(cancel: &CancellationToken, err: anyhow::Error, what: &str) {
        tracing::error!(?err, what, "task stopped, shutting down");
        cancel.cancel();
    }

    async fn run_discovery_broadcast(discovery: Arc<Discovery>, cancel: CancellationToken) {
        if let Err(err) = discovery.broadcast(&cancel).await {
            Self::fail(&cancel, err, "discovery broadcast");
        }
    }

    async fn run_discovery_listen(
        discovery: Arc<Discovery>,
        cancel: CancellationToken,
        peers_tx: mpsc::Sender<DiscoveredPeer>,
    ) {
        if let Err(err) = discovery.listen(&cancel, peers_tx).await {
            Self::fail(&cancel, err, "discovery listen");
        }
    }

    async fn run_peer_registry(
        mut peers_rx: mpsc::Receiver<DiscoveredPeer>,
        snapshots_tx: watch::Sender<Vec<PeerInfo>>,
    ) {
        let mut peers: HashMap<Uuid, PeerInfo> = HashMap::new();
        while let Some(peer) = peers_rx.recv().await {
            tracing::info!(id = %peer.id, %peer.addr, "discovered peer");
            upsert(&mut peers, peer, Utc::now());
            snapshots_tx.send_replace(sort(&peers));
        }
    }

    async fn run_server(
        server: Server,
        cancel: CancellationToken,
        peers_rx: watch::Receiver<Vec<PeerInfo>>,
    ) {
        if let Err(err) = server.run(&cancel, peers_rx).await {
            Self::fail(&cancel, err, "http server");
        }
    }
}

fn upsert(peers: &mut HashMap<Uuid, PeerInfo>, peer: DiscoveredPeer, now: DateTime<Utc>) {
    let entry = peers.entry(peer.id).or_insert(PeerInfo {
        id: peer.id,
        addr: peer.addr,
        first_seen: now,
        last_seen: now,
    });
    entry.addr = peer.addr;
    entry.last_seen = now;
}

fn sort(peers: &HashMap<Uuid, PeerInfo>) -> Vec<PeerInfo> {
    let mut snapshot: Vec<PeerInfo> = peers.values().cloned().collect();
    snapshot.sort_by(|a, b| b.last_seen.cmp(&a.last_seen).then(b.id.cmp(&a.id)));
    snapshot
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::net::SocketAddr;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use tokio::time::timeout;

    use crate::contract::server::ServerTrait;

    #[derive(Default)]
    struct State {
        broadcast: AtomicBool,
        listen: AtomicBool,
        server: AtomicBool,
        peers: AtomicUsize,
    }

    struct MockDiscovery {
        state: Arc<State>,
    }

    impl DiscoveryService for MockDiscovery {
        async fn broadcast(&self, cancel: &CancellationToken) -> anyhow::Result<()> {
            self.state.broadcast.store(true, Ordering::SeqCst);
            cancel.cancelled().await;
            Ok(())
        }

        async fn listen(
            &self,
            cancel: &CancellationToken,
            tx: mpsc::Sender<DiscoveredPeer>,
        ) -> anyhow::Result<()> {
            self.state.listen.store(true, Ordering::SeqCst);
            let peer = DiscoveredPeer {
                id: Uuid::new_v4(),
                addr: SocketAddr::from(([127, 0, 0, 1], 4000)),
            };
            let _ = tx.send(peer).await;
            cancel.cancelled().await;
            Ok(())
        }
    }

    struct MockServer {
        state: Arc<State>,
    }

    impl ServerTrait for MockServer {
        async fn run(
            self,
            cancel: &CancellationToken,
            peers: watch::Receiver<Vec<PeerInfo>>,
        ) -> anyhow::Result<()> {
            self.state.server.store(true, Ordering::SeqCst);
            while peers.borrow().is_empty() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            self.state
                .peers
                .store(peers.borrow().len(), Ordering::SeqCst);
            cancel.cancelled().await;
            Ok(())
        }
    }

    #[tokio::test]
    async fn starts_all_tasks_and_joins_on_cancel() {
        let state = Arc::new(State::default());
        let app = App::new(
            MockDiscovery {
                state: Arc::clone(&state),
            },
            MockServer {
                state: Arc::clone(&state),
            },
        );
        let cancel = CancellationToken::new();

        let running = tokio::spawn({
            let cancel = cancel.clone();
            async move { app.start(&cancel).await }
        });

        timeout(Duration::from_secs(1), async {
            while !(state.broadcast.load(Ordering::SeqCst)
                && state.listen.load(Ordering::SeqCst)
                && state.server.load(Ordering::SeqCst)
                && state.peers.load(Ordering::SeqCst) == 1)
            {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("discovery, server and peer snapshot should be published");

        cancel.cancel();

        timeout(Duration::from_secs(1), running)
            .await
            .expect("start should return after cancellation")
            .expect("start task joined");
    }

    #[test]
    fn upsert_tracks_first_and_last_seen() {
        let mut peers = HashMap::new();
        let id = Uuid::new_v4();
        let first = Utc::now();
        let second = first + chrono::TimeDelta::seconds(5);

        upsert(
            &mut peers,
            DiscoveredPeer {
                id,
                addr: SocketAddr::from(([127, 0, 0, 1], 4000)),
            },
            first,
        );
        upsert(
            &mut peers,
            DiscoveredPeer {
                id,
                addr: SocketAddr::from(([127, 0, 0, 1], 4001)),
            },
            second,
        );

        let snapshot = sort(&peers);
        assert_eq!(snapshot.len(), 1);
        assert_eq!(snapshot[0].addr.port(), 4001);
        assert_eq!(snapshot[0].first_seen, first);
        assert_eq!(snapshot[0].last_seen, second);
    }
}
