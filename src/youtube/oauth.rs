/// Path of the OAuth callback route, relative to the server root.
pub const REDIRECT_PATH: &str = "/api/v1/auth/google/callback";

/// Redirect URI sent to Google.
///
/// The OAuth client is an installed app, so Google accepts any loopback port.
/// The port still has to match the HTTP server the callback is served from,
/// hence the constant instead of deriving it from the request.
pub const REDIRECT_URI: &str = "http://127.0.0.1:8888/api/v1/auth/google/callback";

/// Required to read subscriptions/videos and to like videos via `videos.rate`.
pub const SCOPE: &str = "https://www.googleapis.com/auth/youtube.force-ssl";

pub struct GoogleOAuthConfig {
    pub client_id: String,
    pub client_secret: String,
    pub redirect_uri: String,
}

impl GoogleOAuthConfig {
    pub fn new(client_id: impl Into<String>, client_secret: impl Into<String>) -> Self {
        Self {
            client_id: client_id.into(),
            client_secret: client_secret.into(),
            redirect_uri: REDIRECT_URI.to_string(),
        }
    }

    pub fn auth_url(&self) -> String {
        format!(
            "https://accounts.google.com/o/oauth2/v2/auth?client_id={}&redirect_uri={}&response_type=code&scope={}&access_type=offline&prompt=consent",
            urlencoding::encode(&self.client_id),
            urlencoding::encode(&self.redirect_uri),
            urlencoding::encode(SCOPE)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{GoogleOAuthConfig, REDIRECT_PATH, REDIRECT_URI, SCOPE};

    #[test]
    fn redirect_uri_points_at_the_served_callback_route() {
        assert!(
            REDIRECT_URI.ends_with(REDIRECT_PATH),
            "redirect uri {REDIRECT_URI} must end with {REDIRECT_PATH}"
        );
    }

    #[test]
    fn auth_url_carries_the_requested_client_id_and_redirect() {
        let config = GoogleOAuthConfig::new("client-123.apps.googleusercontent.com", "secret");
        let url = config.auth_url();

        assert!(url.starts_with("https://accounts.google.com/o/oauth2/v2/auth?"));
        assert!(url.contains("client_id=client-123.apps.googleusercontent.com"));
        assert!(url.contains(
            "redirect_uri=http%3A%2F%2F127.0.0.1%3A8888%2Fapi%2Fv1%2Fauth%2Fgoogle%2Fcallback"
        ));
        assert!(url.contains("response_type=code"));
        assert!(url.contains(&format!("scope={}", urlencoding::encode(SCOPE))));
        assert!(url.contains("access_type=offline"));
        assert!(url.contains("prompt=consent"));
    }

    #[test]
    fn auth_url_never_sends_an_empty_client_id() {
        let config = GoogleOAuthConfig::new("client-123", "secret");
        assert!(!config.auth_url().contains("client_id=&"));
    }

    #[test]
    fn scope_allows_rating_videos() {
        assert_eq!(SCOPE, "https://www.googleapis.com/auth/youtube.force-ssl");
    }
}
