use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{RwLock, mpsc, watch};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::backup;
use crate::contract::discovery::DiscoveryService;
use crate::contract::server::ServerTrait;
use crate::database::sqlite::Sqlite;
use crate::dto::DiscoveredPeer;
use crate::sync::{SyncController, manager};
use crate::youtube;

pub struct App<Discovery, Server> {
    discovery: Arc<Discovery>,
    server: Server,
    db: Arc<Sqlite>,
    sync: Arc<RwLock<SyncController>>,
    backup: Option<backup::Config>,
}

impl<Discovery, Server> App<Discovery, Server>
where
    Discovery: DiscoveryService,
    Server: ServerTrait,
{
    pub fn new(
        discovery: Discovery,
        server: Server,
        db: Arc<Sqlite>,
        sync: Arc<RwLock<SyncController>>,
        backup: Option<backup::Config>,
    ) -> Self {
        Self {
            discovery: Arc::new(discovery),
            server,
            db,
            sync,
            backup,
        }
    }

    pub async fn start(self, cancel: &CancellationToken)
    where
        Discovery: 'static,
        Server: 'static,
    {
        const PEER_CHANNEL_CAPACITY: usize = 1;
        const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);
        let Self {
            discovery,
            server,
            db,
            sync,
            backup,
        } = self;
        let (peers_tx, peers_rx) = mpsc::channel(PEER_CHANNEL_CAPACITY);
        let (snapshots_tx, snapshots_rx) = watch::channel(Vec::new());
        let mut handles = vec![
            tokio::spawn(Self::run_discovery_broadcast(
                Arc::clone(&discovery),
                cancel.clone(),
            )),
            tokio::spawn(Self::run_discovery_listen(
                Arc::clone(&discovery),
                cancel.clone(),
                peers_tx,
            )),
            tokio::spawn(Self::run_peer_registry(
                peers_rx,
                snapshots_tx,
                Arc::clone(&sync),
            )),
            tokio::spawn(manager::run(
                Arc::clone(&db),
                snapshots_rx.clone(),
                Arc::clone(&sync),
                cancel.clone(),
            )),
            tokio::spawn(youtube::refresh::run_token_refresh(
                Arc::clone(&db),
                cancel.clone(),
            )),
            tokio::spawn(Self::run_server(server, cancel.clone(), snapshots_rx)),
        ];
        if let Some(cfg) = backup {
            handles.push(tokio::spawn(backup::run(cfg, cancel.clone())));
        }

        cancel.cancelled().await;

        let join = async {
            for handle in handles {
                let _ = handle.await;
            }
        };
        if tokio::time::timeout(SHUTDOWN_TIMEOUT, join).await.is_err() {
            tracing::warn!("discovery tasks did not shut down within timeout");
        }

        if let Err(err) = db.finalize().await {
            tracing::warn!(?err, "failed to finalize cr-sqlite");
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
        snapshots_tx: watch::Sender<Vec<DiscoveredPeer>>,
        sync: Arc<RwLock<SyncController>>,
    ) {
        let mut peers: HashMap<Uuid, DiscoveredPeer> = HashMap::new();
        while let Some(peer) = peers_rx.recv().await {
            let is_new = !peers.contains_key(&peer.id);
            peers.insert(peer.id, peer);
            snapshots_tx.send_replace(peers.values().copied().collect());
            if is_new {
                let status = sync.read().await.peer_status(peer.id);
                tracing::info!(
                    peer_id = %peer.id,
                    status = status.label(),
                    "peer status changed"
                );
            }
        }
    }

    async fn run_server(
        server: Server,
        cancel: CancellationToken,
        peers_rx: watch::Receiver<Vec<DiscoveredPeer>>,
    ) {
        if let Err(err) = server.run(&cancel, peers_rx).await {
            Self::fail(&cancel, err, "http server");
        }
    }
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
            peers: watch::Receiver<Vec<DiscoveredPeer>>,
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
        let db = Arc::new(
            crate::database::sqlite::Sqlite::new(crate::database::sqlite::Config::for_test())
                .await
                .expect("test database"),
        );
        let sync = Arc::new(RwLock::new(SyncController::new(
            crate::sync::SyncIdentity {
                peer_id: Uuid::new_v4(),
                site_id: vec![0; 16],
            },
        )));
        let app = App::new(
            MockDiscovery {
                state: Arc::clone(&state),
            },
            MockServer {
                state: Arc::clone(&state),
            },
            db,
            sync,
            None,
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

    #[tokio::test]
    async fn registry_deduplicates_by_id_and_updates_addr() {
        let (peers_tx, peers_rx) = mpsc::channel(1);
        let (snapshots_tx, snapshots_rx) = watch::channel(Vec::new());
        let sync = Arc::new(RwLock::new(SyncController::new(
            crate::sync::SyncIdentity {
                peer_id: Uuid::new_v4(),
                site_id: vec![0; 16],
            },
        )));
        let registry = tokio::spawn(App::<MockDiscovery, MockServer>::run_peer_registry(
            peers_rx,
            snapshots_tx,
            sync,
        ));

        let id = Uuid::new_v4();
        peers_tx
            .send(DiscoveredPeer {
                id,
                addr: SocketAddr::from(([127, 0, 0, 1], 4000)),
            })
            .await
            .expect("send first");
        peers_tx
            .send(DiscoveredPeer {
                id,
                addr: SocketAddr::from(([127, 0, 0, 1], 4001)),
            })
            .await
            .expect("send second");
        drop(peers_tx);
        registry.await.expect("registry joined");

        let snapshot = snapshots_rx.borrow().clone();
        assert_eq!(snapshot.len(), 1);
        assert_eq!(snapshot[0].id, id);
        assert_eq!(snapshot[0].addr.port(), 4001);
    }
}
