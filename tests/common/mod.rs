use afterplay::contract::server::ServerTrait;
use afterplay::http::{Config, Server};
use anyhow::Context;
use std::net::SocketAddr;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

pub struct TestApp {
    addr: SocketAddr,
    cancel: CancellationToken,
    handle: Option<JoinHandle<anyhow::Result<()>>>,
    client: reqwest::Client,
}

impl TestApp {
    pub async fn new() -> anyhow::Result<Self> {
        let server = Server::new(Config::new(0))
            .await
            .context("bind test server")?;
        let addr = server.local_addr().context("local addr")?;
        let cancel = CancellationToken::new();
        let handle = tokio::spawn({
            let cancel = cancel.clone();
            async move { server.run(&cancel).await }
        });

        Ok(Self {
            addr,
            cancel,
            handle: Some(handle),
            client: reqwest::Client::new(),
        })
    }
    pub async fn health(&self) -> Result<reqwest::Response, reqwest::Error> {
        self.client.get(self.url("/health")).send().await
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.addr.port())
    }

    pub async fn shutdown(mut self) {
        self.cancel.cancel();
        if let Some(handle) = self.handle.take() {
            let _ = handle.await;
        }
    }
}

impl Drop for TestApp {
    fn drop(&mut self) {
        self.cancel.cancel();
        if let Some(handle) = self.handle.take() {
            handle.abort();
        }
    }
}
