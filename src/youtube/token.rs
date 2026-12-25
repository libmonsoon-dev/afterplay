use anyhow::{Context, Result, anyhow};
use serde::Deserialize;

use crate::database::repository::SettingsRepo;
use crate::settings_keys::SettingsKey;
use crate::youtube::oauth::GoogleOAuthConfig;

/// How long before expiry a refresh is attempted.
pub const REFRESH_MARGIN_SECS: i64 = 5 * 60;

const TOKEN_ENDPOINT: &str = "https://oauth2.googleapis.com/token";

/// Subset of Google's token response the app cares about.
#[derive(Debug, Clone, Deserialize)]
pub struct TokenResponse {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub expires_in: Option<i64>,
}

pub fn http_client() -> Result<reqwest::Client> {
    http_client_with_proxy(None)
}

/// Builds an HTTP client, optionally routing all traffic through a proxy URL
/// such as `socks5://127.0.0.1:1080` or `http://proxy:8080`.
pub fn http_client_with_proxy(proxy: Option<&str>) -> Result<reqwest::Client> {
    let mut builder = reqwest::Client::builder();
    if let Some(proxy) = proxy.map(str::trim).filter(|proxy| !proxy.is_empty()) {
        builder = builder.proxy(reqwest::Proxy::all(proxy).context("parse proxy url")?);
    }
    builder.build().context("build http client")
}

pub fn now_ts() -> i64 {
    chrono::Utc::now().timestamp()
}

pub fn expires_at(now: i64, expires_in: i64) -> i64 {
    now + expires_in
}

pub fn needs_refresh(now: i64, expires_at: i64) -> bool {
    expires_at - REFRESH_MARGIN_SECS <= now
}

/// Google answers `{"error": "invalid_grant", ...}` when the refresh token is
/// revoked or expired; anything else is worth retrying later.
pub fn is_invalid_grant(message: &str) -> bool {
    message.contains("invalid_grant")
}

pub async fn exchange_code(
    client: &reqwest::Client,
    config: &GoogleOAuthConfig,
    code: &str,
) -> Result<TokenResponse> {
    post_token(
        client,
        &[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("client_id", &config.client_id),
            ("client_secret", &config.client_secret),
            ("redirect_uri", &config.redirect_uri),
        ],
    )
    .await
}

pub async fn refresh_access_token(
    client: &reqwest::Client,
    config: &GoogleOAuthConfig,
    refresh_token: &str,
) -> Result<TokenResponse> {
    post_token(
        client,
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
            ("client_id", &config.client_id),
            ("client_secret", &config.client_secret),
        ],
    )
    .await
}

async fn post_token(client: &reqwest::Client, params: &[(&str, &str)]) -> Result<TokenResponse> {
    let response = client
        .post(TOKEN_ENDPOINT)
        .form(params)
        .send()
        .await
        .context("send token request")?;
    let status = response.status();
    let body = response.text().await.context("read token response")?;
    if !status.is_success() {
        return Err(anyhow!("token endpoint returned {status}: {body}"));
    }
    serde_json::from_str(&body).context("parse token response")
}

/// Reads the OAuth client credentials from settings. Returns `None` when either
/// value is missing or blank, which is the "not configured yet" case.
pub async fn load_config<S: SettingsRepo + Sync>(repo: &S) -> Result<Option<GoogleOAuthConfig>> {
    let client_id = repo.get_string(SettingsKey::GoogleClientId).await?;
    let client_secret = repo.get_string(SettingsKey::GoogleClientSecret).await?;
    let (Some(client_id), Some(client_secret)) = (client_id, client_secret) else {
        return Ok(None);
    };
    let client_id = client_id.trim();
    let client_secret = client_secret.trim();
    if client_id.is_empty() || client_secret.is_empty() {
        return Ok(None);
    }
    Ok(Some(GoogleOAuthConfig::new(client_id, client_secret)))
}

pub async fn store_tokens<S: SettingsRepo + Sync>(
    repo: &S,
    tokens: &TokenResponse,
    now: i64,
) -> Result<()> {
    repo.set_string(
        SettingsKey::AccessToken,
        tokens.access_token.trim().to_string(),
    )
    .await?;

    if let Some(refresh_token) = tokens.refresh_token.as_deref().map(str::trim)
        && !refresh_token.is_empty()
    {
        repo.set_string(SettingsKey::RefreshToken, refresh_token.to_string())
            .await?;
    }

    if let Some(expires_in) = tokens.expires_in {
        repo.set_string(
            SettingsKey::ExpiresAt,
            expires_at(now, expires_in).to_string(),
        )
        .await?;
    }

    Ok(())
}

pub async fn clear_tokens<S: SettingsRepo + Sync>(repo: &S) -> Result<()> {
    for key in [
        SettingsKey::AccessToken,
        SettingsKey::RefreshToken,
        SettingsKey::ExpiresAt,
    ] {
        repo.set_string(key, String::new()).await?;
    }
    Ok(())
}

pub async fn stored_refresh_token<S: SettingsRepo + Sync>(repo: &S) -> Result<Option<String>> {
    let stored = repo.get_string(SettingsKey::RefreshToken).await?;
    Ok(stored
        .map(|token| token.trim().to_string())
        .filter(|token| !token.is_empty()))
}

pub async fn stored_expires_at<S: SettingsRepo + Sync>(repo: &S) -> Result<Option<i64>> {
    let stored = repo.get_string(SettingsKey::ExpiresAt).await?;
    Ok(stored.and_then(|value| value.trim().parse::<i64>().ok()))
}

#[cfg(test)]
mod tests {
    use super::{REFRESH_MARGIN_SECS, TokenResponse, expires_at, is_invalid_grant, needs_refresh};

    #[test]
    fn expires_at_adds_the_lifetime() {
        assert_eq!(expires_at(1_000, 3_600), 4_600);
    }

    #[test]
    fn needs_refresh_waits_for_the_margin() {
        let now = 1_000;
        assert!(needs_refresh(now, now + REFRESH_MARGIN_SECS));
        assert!(needs_refresh(now, now + REFRESH_MARGIN_SECS - 1));
        assert!(needs_refresh(now, now));
        assert!(!needs_refresh(now, now + REFRESH_MARGIN_SECS + 1));
    }

    #[test]
    fn missing_expiry_forces_a_refresh() {
        assert!(needs_refresh(1_000, 0));
    }

    #[test]
    fn detects_invalid_grant_only() {
        assert!(is_invalid_grant(
            r#"token endpoint returned 400 Bad Request: {"error":"invalid_grant"}"#
        ));
        assert!(!is_invalid_grant(
            r#"token endpoint returned 500 Internal Server Error: {"error":"backend_error"}"#
        ));
        assert!(!is_invalid_grant("send token request: connection refused"));
    }

    #[test]
    fn parses_a_full_token_response() {
        let parsed: TokenResponse = serde_json::from_str(
            r#"{"access_token":"ya29.a","expires_in":3599,"refresh_token":"1//r","scope":"s","token_type":"Bearer"}"#,
        )
        .expect("parse token response");

        assert_eq!(parsed.access_token, "ya29.a");
        assert_eq!(parsed.refresh_token.as_deref(), Some("1//r"));
        assert_eq!(parsed.expires_in, Some(3599));
    }

    #[test]
    fn parses_a_refresh_response_without_refresh_token() {
        let parsed: TokenResponse =
            serde_json::from_str(r#"{"access_token":"ya29.b","expires_in":3599}"#)
                .expect("parse token response");

        assert_eq!(parsed.access_token, "ya29.b");
        assert_eq!(parsed.refresh_token, None);
        assert_eq!(parsed.expires_in, Some(3599));
    }

    #[test]
    fn builds_a_client_with_and_without_a_proxy() {
        assert!(super::http_client_with_proxy(None).is_ok());
        assert!(super::http_client_with_proxy(Some("   ")).is_ok());
        assert!(super::http_client_with_proxy(Some("socks5://127.0.0.1:1080")).is_ok());
        assert!(super::http_client_with_proxy(Some("http://127.0.0.1:8080")).is_ok());
    }

    #[test]
    fn rejects_an_invalid_proxy_url() {
        assert!(super::http_client_with_proxy(Some("not a proxy url")).is_err());
    }
}
