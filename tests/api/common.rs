use std::net::SocketAddr;
use std::sync::Arc;

use afterplay::contract::server::ServerTrait;
use afterplay::database::sqlite;
use afterplay::dto::DiscoveredPeer;
use afterplay::http::{Config, Server};
use afterplay::sync::{SyncController, SyncIdentity};
use anyhow::Context;
use tokio::sync::{RwLock, watch};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub struct TestApp {
    addr: SocketAddr,
    cancel: CancellationToken,
    handle: Option<JoinHandle<anyhow::Result<()>>>,
    pub client: reqwest::Client,
    peers_tx: watch::Sender<Vec<DiscoveredPeer>>,
}

impl TestApp {
    pub async fn new() -> anyhow::Result<Self> {
        let sqlite_config = sqlite::Config::for_test();
        let sqlite = sqlite::Sqlite::new(sqlite_config)
            .await
            .context("db pool")?;
        let sqlite = Arc::new(sqlite);

        let sync = Arc::new(RwLock::new(SyncController::new(SyncIdentity {
            peer_id: Uuid::new_v4(),
            site_id: sqlite.site_id().await.context("site id")?,
        })));

        let leptos_options = leptos::config::get_configuration(Some("Cargo.toml"))
            .context("leptos configuration")?
            .leptos_options;

        let server = Server::new(Config::new(0), leptos_options, sqlite, sync)
            .await
            .context("bind test server")?;
        let addr = server.local_addr().context("local addr")?;
        let cancel = CancellationToken::new();
        let (peers_tx, peers_rx) = watch::channel(Vec::new());
        let handle = tokio::spawn({
            let cancel = cancel.clone();
            async move { server.run(&cancel, peers_rx).await }
        });

        Ok(Self {
            addr,
            cancel,
            handle: Some(handle),
            client: reqwest::Client::new(),
            peers_tx,
        })
    }

    pub fn announce_peer(&self, addr: SocketAddr) {
        let peer = DiscoveredPeer {
            id: Uuid::new_v4(),
            addr,
        };
        self.peers_tx.send_replace(vec![peer]);
    }

    pub async fn health(&self) -> Result<reqwest::Response, reqwest::Error> {
        self.client.get(self.url("/api/v1/health")).send().await
    }

    pub async fn peer(&self) -> Result<reqwest::Response, reqwest::Error> {
        self.client.get(self.url("/api/v1/peer")).send().await
    }

    pub async fn home(&self) -> Result<reqwest::Response, reqwest::Error> {
        self.client.get(self.url("/")).send().await
    }

    pub fn url(&self, path: &str) -> String {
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
