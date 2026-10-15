use std::future::Future;

use tokio_util::sync::CancellationToken;

pub trait ServerTrait: Send + Sync {
    fn run(self, cancel: &CancellationToken) -> impl Future<Output = anyhow::Result<()>> + Send;
}
