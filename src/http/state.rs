use axum::extract::FromRef;
use leptos::config::LeptosOptions;
use std::sync::Arc;
use tokio::sync::watch;

use crate::database::sqlite::Sqlite;
use crate::dto::DiscoveredPeer;

#[derive(Clone, FromRef)]
pub struct AppState {
    pub leptos_options: LeptosOptions,
    pub db: Arc<Sqlite>,
    pub peers: watch::Receiver<Vec<DiscoveredPeer>>,
}
