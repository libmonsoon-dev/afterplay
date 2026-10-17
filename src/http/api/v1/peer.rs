use axum::extract::{Json, State};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::dto::DiscoveredPeer;
use crate::http::state::AppState;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(peer))
}

#[utoipa::path(
    method(get),
    path = "/peer",
    responses(
        (status = OK, description = "Known peers", body = Vec<DiscoveredPeer>)
    )
)]
async fn peer(State(state): State<AppState>) -> Json<Vec<DiscoveredPeer>> {
    Json(state.peers.borrow().clone())
}
