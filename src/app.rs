use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::contract::discovery::DiscoveryService;

const PEER_CHANNEL_CAPACITY: usize = 1;
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

pub struct App<Discovery> {
    discovery: Arc<Discovery>,
}

impl<Discovery: DiscoveryService> App<Discovery> {
    pub fn new(discovery: Discovery) -> Self {
        Self {
            discovery: Arc::new(discovery),
        }
    }

    pub async fn start(&self, cancel: &CancellationToken)
    where
        Discovery: 'static,
    {
        let (peers_tx, peers_rx) = mpsc::channel(PEER_CHANNEL_CAPACITY);
        let mut handles = Vec::with_capacity(3);

        handles.push(tokio::spawn(Self::run_broadcast(
            Arc::clone(&self.discovery),
            cancel.clone(),
        )));

        handles.push(tokio::spawn(Self::run_listen(
            Arc::clone(&self.discovery),
            cancel.clone(),
            peers_tx,
        )));

        handles.push(tokio::spawn(Self::run_peer_receiver(peers_rx)));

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

    async fn run_broadcast(discovery: Arc<Discovery>, cancel: CancellationToken) {
        if let Err(err) = discovery.broadcast(&cancel).await {
            tracing::error!(?err, "discovery broadcast stopped");
        }
    }

    async fn run_listen(
        discovery: Arc<Discovery>,
        cancel: CancellationToken,
        peers_tx: mpsc::Sender<SocketAddr>,
    ) {
        if let Err(err) = discovery.listen(&cancel, peers_tx).await {
            tracing::error!(?err, "discovery listen stopped");
        }
    }

    async fn run_peer_receiver(mut peers_rx: mpsc::Receiver<SocketAddr>) {
        while let Some(peer) = peers_rx.recv().await {
            tracing::info!(%peer, "discovered peer");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::net::SocketAddr;
    use std::sync::atomic::{AtomicBool, Ordering};

    use tokio::time::timeout;

    #[derive(Default)]
    struct State {
        broadcast: AtomicBool,
        listen: AtomicBool,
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

    #[tokio::test]
    async fn starts_both_tasks_and_joins_on_cancel() {
        let state = Arc::new(State::default());
        let app = App::new(MockDiscovery {
            state: Arc::clone(&state),
        });
        let cancel = CancellationToken::new();

        let running = tokio::spawn({
            let cancel = cancel.clone();
            async move { app.start(&cancel).await }
        });

        timeout(Duration::from_secs(1), async {
            while !(state.broadcast.load(Ordering::SeqCst) && state.listen.load(Ordering::SeqCst)) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("both discovery methods should start");

        cancel.cancel();

        timeout(Duration::from_secs(1), running)
            .await
            .expect("start should return after cancellation")
            .expect("start task joined");
    }
}
