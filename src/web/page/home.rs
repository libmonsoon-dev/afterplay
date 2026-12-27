use leptos::prelude::*;
use leptos_router::components::Redirect;

use crate::dto::AppError;

#[component]
pub fn HomePage() -> impl IntoView {
    // Blocking so SSR resolves the sign-in state before the response starts
    // streaming: a redirect has to be decided before headers are sent.
    let authenticated = Resource::new_blocking(|| (), |_| is_authenticated());

    view! {
        <Suspense fallback=|| {
            view! { <p>"Loading…"</p> }
        }>
            {move || {
                authenticated
                    .get()
                    .map(|result| match result {
                        Ok(true) => view! { <HomeContent /> }.into_any(),
                        Ok(false) => view! { <Redirect path="/login" /> }.into_any(),
                        Err(err) => {
                            tracing::warn!(?err, "failed to check sign-in state");
                            view! { <Redirect path="/login" /> }.into_any()
                        }
                    })
            }}
        </Suspense>
    }
}

#[component]
fn HomeContent() -> impl IntoView {
    view! {
        <div class="home">
            <h1>"Home"</h1>
            <p>"Welcome to Afterplay."</p>
        </div>
    }
}

/// A user is signed in once Google handed out a refresh token. The background
/// refresher clears it when Google rejects it, which sends the user back here.
#[server]
async fn is_authenticated() -> Result<bool, AppError> {
    use crate::database::repository::{SettingsRepo, SettingsRepoImpl};
    use crate::settings_keys::SettingsKey;

    let state = crate::web::utils::expect_app_state();
    let settings = SettingsRepoImpl::new(std::sync::Arc::clone(&state.db));
    let refresh_token = settings.get_string(SettingsKey::RefreshToken).await?;
    Ok(refresh_token.is_some_and(|token| !token.trim().is_empty()))
}
