use std::future::Future;
use std::net::SocketAddr;

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

pub trait DiscoveryService: Send + Sync {
    fn broadcast(
        &self,
        cancel: &CancellationToken,
    ) -> impl Future<Output = anyhow::Result<()>> + Send;

    fn listen(
        &self,
        cancel: &CancellationToken,
        tx: mpsc::Sender<SocketAddr>,
    ) -> impl Future<Output = anyhow::Result<()>> + Send;
}
