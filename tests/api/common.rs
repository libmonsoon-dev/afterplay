use std::net::SocketAddr;
use std::path::PathBuf;

use afterplay::contract::server::ServerTrait;
use afterplay::db;
use afterplay::dto::PeerInfo;
use afterplay::http::{Config, Server};
use anyhow::Context;
use chrono::Utc;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub struct TestApp {
    addr: SocketAddr,
    cancel: CancellationToken,
    handle: Option<JoinHandle<anyhow::Result<()>>>,
    pub client: reqwest::Client,
    peers_tx: watch::Sender<Vec<PeerInfo>>,
    db_dir: PathBuf,
}

impl TestApp {
    pub async fn new() -> anyhow::Result<Self> {
        let db_dir = std::env::temp_dir().join(format!("afterplay-test-{}", Uuid::new_v4()));
        let db_path = db_dir.join("test.sqlite");
        let pool = db::connect(&db_path).await.context("db pool")?;
        db::run_migrations(&db_path).await.context("migrations")?;

        let leptos_options = leptos::config::get_configuration(Some("Cargo.toml"))
            .context("leptos configuration")?
            .leptos_options;

        let server = Server::new(Config::new(0), leptos_options, pool)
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
            db_dir,
        })
    }

    /// Publishes a peer snapshot the way the discovery registry does.
    pub fn announce_peer(&self, addr: SocketAddr) {
        let now = Utc::now();
        let peer = PeerInfo {
            id: Uuid::new_v4(),
            addr,
            first_seen: now,
            last_seen: now,
        };
        self.peers_tx.send_replace(vec![peer]);
    }

    pub async fn health(&self) -> Result<reqwest::Response, reqwest::Error> {
        self.client.get(self.url("/api/v1/health")).send().await
    }

    pub async fn peers(&self) -> Result<reqwest::Response, reqwest::Error> {
        self.client.get(self.url("/api/v1/peers")).send().await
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
        let _ = std::fs::remove_dir_all(&self.db_dir);
    }
}

impl Drop for TestApp {
    fn drop(&mut self) {
        self.cancel.cancel();
        if let Some(handle) = self.handle.take() {
            handle.abort();
        }
        let _ = std::fs::remove_dir_all(&self.db_dir);
    }
}
