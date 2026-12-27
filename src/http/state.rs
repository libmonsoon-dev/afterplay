use axum::extract::FromRef;
use leptos::config::LeptosOptions;
use std::sync::Arc;
use tokio::sync::{RwLock, watch};
use tokio_util::sync::CancellationToken;

use crate::backup;
use crate::database::sqlite::Sqlite;
use crate::dto::DiscoveredPeer;
use crate::sync::SyncController;

#[derive(Clone, FromRef)]
pub struct AppState {
    pub leptos_options: LeptosOptions,
    pub db: Arc<Sqlite>,
    pub peers: watch::Receiver<Vec<DiscoveredPeer>>,
    pub sync: Arc<RwLock<SyncController>>,
    pub backup: Option<backup::Config>,
    pub cancel: CancellationToken,
}
