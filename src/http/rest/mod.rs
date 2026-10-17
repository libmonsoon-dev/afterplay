use axum::extract::{Json, State};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::dto::PeerInfo;
use crate::http::state::AppState;

pub fn v1_handler() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(health))
        .routes(routes!(peers))
}

/// Get health of the service.
#[utoipa::path(
    method(get),
    path = "/health",
    responses(
        (status = OK, description = "Success", body = str, content_type = "text/plain")
    )
)]
async fn health() -> &'static str {
    "ok"
}

/// List peers discovered on the LAN, most recently seen first.
#[utoipa::path(
    method(get),
    path = "/peers",
    responses(
        (status = OK, description = "Known peers sorted by last seen", body = Vec<PeerInfo>)
    )
)]
async fn peers(State(state): State<AppState>) -> Json<Vec<PeerInfo>> {
    Json(state.peers.borrow().clone())
}
