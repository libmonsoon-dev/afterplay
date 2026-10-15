use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::contract::discovery::DiscoveryService;
use crate::contract::server::ServerTrait;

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
            tokio::spawn(Self::run_peer_receiver(peers_rx)),
            tokio::spawn(Self::run_server(server, cancel.clone())),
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
        peers_tx: mpsc::Sender<SocketAddr>,
    ) {
        if let Err(err) = discovery.listen(&cancel, peers_tx).await {
            Self::fail(&cancel, err, "discovery listen");
        }
    }

    async fn run_peer_receiver(mut peers_rx: mpsc::Receiver<SocketAddr>) {
        while let Some(peer) = peers_rx.recv().await {
            tracing::info!(%peer, "discovered peer");
        }
    }

    async fn run_server(server: Server, cancel: CancellationToken) {
        if let Err(err) = server.run(&cancel).await {
            Self::fail(&cancel, err, "http server");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::net::SocketAddr;
    use std::sync::atomic::{AtomicBool, Ordering};

    use tokio::time::timeout;

    use crate::contract::server::ServerTrait;

    #[derive(Default)]
    struct State {
        broadcast: AtomicBool,
        listen: AtomicBool,
        server: AtomicBool,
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
            tx: mpsc::Sender<SocketAddr>,
        ) -> anyhow::Result<()> {
            self.state.listen.store(true, Ordering::SeqCst);
            let _ = tx.send(SocketAddr::from(([127, 0, 0, 1], 4000))).await;
            cancel.cancelled().await;
            Ok(())
        }
    }

    struct MockServer {
        state: Arc<State>,
    }

    impl ServerTrait for MockServer {
        async fn run(self, cancel: &CancellationToken) -> anyhow::Result<()> {
            self.state.server.store(true, Ordering::SeqCst);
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
                && state.server.load(Ordering::SeqCst))
            {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("both discovery methods and server should start");

        cancel.cancel();

        timeout(Duration::from_secs(1), running)
            .await
            .expect("start should return after cancellation")
            .expect("start task joined");
    }
}
