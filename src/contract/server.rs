use std::future::Future;

use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use crate::dto::PeerInfo;

pub trait ServerTrait: Send + Sync {
    fn run(
        self,
        cancel: &CancellationToken,
        peers: watch::Receiver<Vec<PeerInfo>>,
    ) -> impl Future<Output = anyhow::Result<()>> + Send;
}
