use std::future::Future;

use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use crate::dto::DiscoveredPeer;

pub trait ServerTrait: Send + Sync {
    fn run(
        self,
        cancel: &CancellationToken,
        peers: watch::Receiver<Vec<DiscoveredPeer>>,
    ) -> impl Future<Output = anyhow::Result<()>> + Send;
}
