use axum::extract::FromRef;
use leptos::config::LeptosOptions;
use tokio::sync::watch;

use crate::db::Pool;
use crate::dto::DiscoveredPeer;

#[derive(Clone, FromRef)]
pub struct AppState {
    pub leptos_options: LeptosOptions,
    pub db_pool: Pool,
    pub peers: watch::Receiver<Vec<DiscoveredPeer>>,
}
