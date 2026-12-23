use utoipa_axum::router::OpenApiRouter;

use crate::http::state::AppState;

mod auth;
mod health;
mod peer;
mod sync;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .merge(health::router())
        .merge(peer::router())
        .merge(sync::router())
        .merge(auth::router())
}
