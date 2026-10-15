use std::net::{Ipv4Addr, SocketAddr};

use axum::Router;
use axum::routing::get;
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

use crate::contract::server::ServerTrait;

use super::Config;

pub struct Server {
    listener: TcpListener,
    router: Router,
}

impl Server {
    pub async fn new(cfg: Config) -> anyhow::Result<Self> {
        let listener =
            TcpListener::bind(SocketAddr::from((Ipv4Addr::UNSPECIFIED, cfg.port))).await?;
        let router = Router::new().route("/health", get(health));
        Ok(Self { listener, router })
    }

    pub fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.listener.local_addr()
    }
}

async fn health() -> &'static str {
    "ok"
}

impl ServerTrait for Server {
    async fn run(self, cancel: &CancellationToken) -> anyhow::Result<()> {
        let addr = self.listener.local_addr()?;
        tracing::info!(%addr, "http server listening");
        axum::serve(self.listener, self.router)
            .with_graceful_shutdown({
                let cancel = cancel.clone();
                async move { cancel.cancelled().await }
            })
            .await?;
        Ok(())
    }
}
