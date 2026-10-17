use std::future::Future;

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::dto::DiscoveredPeer;

pub trait DiscoveryService: Send + Sync {
    fn broadcast(
        &self,
        cancel: &CancellationToken,
    ) -> impl Future<Output = anyhow::Result<()>> + Send;

    fn listen(
        &self,
        cancel: &CancellationToken,
        tx: mpsc::Sender<DiscoveredPeer>,
    ) -> impl Future<Output = anyhow::Result<()>> + Send;
}
