use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::database::repository::SettingsRepoImpl;
use crate::http::state::AppState;
use crate::youtube::oauth::GoogleOAuthConfig;
use crate::youtube::token;

const NOT_CONFIGURED: &str =
    "google oauth is not configured: set google_client_id and google_client_secret on /settings";
const SETTINGS_READ_FAILED: &str = "failed to read google oauth settings";

#[derive(Deserialize)]
struct CallbackQuery {
    code: Option<String>,
    error: Option<String>,
}

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(login))
        .routes(routes!(callback))
}

#[utoipa::path(
    method(get),
    path = "/auth/google/login",
    responses(
        (status = 302, description = "Redirect to Google OAuth"),
        (status = 500, description = "Google OAuth client is not configured")
    )
)]
async fn login(State(state): State<AppState>) -> Response {
    let settings = SettingsRepoImpl::new(Arc::clone(&state.db));

    let config = match token::load_config(&settings).await {
        Ok(Some(config)) => config,
        Ok(None) => return (StatusCode::INTERNAL_SERVER_ERROR, NOT_CONFIGURED).into_response(),
        Err(err) => {
            tracing::error!(error = ?err, "failed to read google oauth settings");
            return (StatusCode::INTERNAL_SERVER_ERROR, SETTINGS_READ_FAILED).into_response();
        }
    };

    Redirect::to(&config.auth_url()).into_response()
}

#[utoipa::path(
    method(get),
    path = "/auth/google/callback",
    params(
        ("code" = Option<String>, Query, description = "Authorization code issued by Google"),
        ("error" = Option<String>, Query, description = "OAuth error reported by Google")
    ),
    responses(
        (status = 302, description = "Redirect to the home page"),
        (status = 500, description = "Google OAuth client is not configured")
    )
)]
async fn callback(State(state): State<AppState>, Query(query): Query<CallbackQuery>) -> Response {
    if let Some(error) = query.error {
        tracing::warn!(%error, "google oauth callback returned an error");
        return Redirect::to("/").into_response();
    }

    let Some(code) = query.code.filter(|code| !code.trim().is_empty()) else {
        tracing::warn!("google oauth callback without a code");
        return Redirect::to("/").into_response();
    };

    let settings = SettingsRepoImpl::new(Arc::clone(&state.db));

    let config = match token::load_config(&settings).await {
        Ok(Some(config)) => config,
        Ok(None) => return (StatusCode::INTERNAL_SERVER_ERROR, NOT_CONFIGURED).into_response(),
        Err(err) => {
            tracing::error!(error = ?err, "failed to read google oauth settings");
            return (StatusCode::INTERNAL_SERVER_ERROR, SETTINGS_READ_FAILED).into_response();
        }
    };

    exchange_and_store(&settings, &config, &code).await;

    Redirect::to("/").into_response()
}

async fn exchange_and_store(settings: &SettingsRepoImpl, config: &GoogleOAuthConfig, code: &str) {
    let exchange = async {
        let client = token::http_client()?;
        let tokens = token::exchange_code(&client, config, code).await?;
        token::store_tokens(settings, &tokens, token::now_ts()).await
    };

    if let Err(err) = exchange.await {
        tracing::warn!(error = ?err, "google code exchange failed");
    }
}
