use std::sync::Arc;
use std::time::Duration;

use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use crate::database::repository::{SettingsRepo, SettingsRepoImpl};
use crate::database::sqlite::Sqlite;
use crate::youtube::token;

/// How often the refresher looks at the stored expiry.
pub const TICK: Duration = Duration::from_secs(60);

/// Keeps the stored Google access token fresh.
///
/// The token is refreshed shortly before it expires. A rejected refresh token
/// (`invalid_grant`) signs the app out by clearing the stored tokens, so the
/// home page sends the user back to the login page. Transient failures are
/// logged and retried on the next tick.
pub async fn run_token_refresh(db: Arc<Sqlite>, cancel: CancellationToken) {
    let repo = SettingsRepoImpl::new(Arc::clone(&db));
    let client = match token::http_client() {
        Ok(client) => client,
        Err(err) => {
            warn!(error = ?err, "token refresh disabled");
            return;
        }
    };

    loop {
        if cancel.is_cancelled() {
            break;
        }

        if let Err(err) = refresh_if_needed(&repo, &client, token::now_ts()).await {
            warn!(error = ?err, "token refresh failed");
        }

        tokio::select! {
            _ = tokio::time::sleep(TICK) => {},
            _ = cancel.cancelled() => break,
        };
    }
}

async fn refresh_if_needed<S: SettingsRepo + Sync>(
    repo: &S,
    client: &reqwest::Client,
    now: i64,
) -> anyhow::Result<()> {
    let Some(config) = token::load_config(repo).await? else {
        return Ok(());
    };
    let Some(refresh_token) = token::stored_refresh_token(repo).await? else {
        return Ok(());
    };
    let expires_at = token::stored_expires_at(repo).await?.unwrap_or(0);
    if !token::needs_refresh(now, expires_at) {
        return Ok(());
    }

    match token::refresh_access_token(client, &config, &refresh_token).await {
        Ok(tokens) => {
            token::store_tokens(repo, &tokens, now).await?;
            info!("refreshed google access token");
            Ok(())
        }
        Err(err) if token::is_invalid_grant(&err.to_string()) => {
            warn!(error = ?err, "google refresh token rejected, signing out");
            token::clear_tokens(repo).await?;
            Ok(())
        }
        Err(err) => Err(err),
    }
}
