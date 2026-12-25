use leptos::prelude::*;
use leptos_router::components::Redirect;

use crate::dto::{AppError, DiscoveredPeer};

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
    let peers = Resource::new(|| (), |_| get_peers());

    view! {
        <div class="home">
            <h1>"Afterplay"</h1>
            <p>
                "LAN peer discovery. " "REST API: "<a href="/swagger-ui">"/swagger-ui"</a>
                ", health: "<a href="/api/v1/health">"/api/v1/health"</a> ", settings: "
                <a href="/settings">"/settings"</a> ", subscriptions: "
                <a href="/subscriptions">"/subscriptions"</a> "."
            </p>
            <Suspense fallback=|| {
                view! { <p>"Loading peers…"</p> }
            }>
                {move || {
                    peers
                        .get()
                        .map(|result| match result {
                            Ok(list) => view! { <PeerTable peers=list /> }.into_any(),
                            Err(err) => {
                                view! {
                                    <p class="error">{format!("Failed to load peers: {err}")}</p>
                                }
                                    .into_any()
                            }
                        })
                }}
            </Suspense>
        </div>
    }
}

#[component]
fn PeerTable(peers: Vec<DiscoveredPeer>) -> impl IntoView {
    let rows = peers
        .iter()
        .map(|peer| {
            view! {
                <tr>
                    <td>{peer.id.to_string()}</td>
                    <td>{peer.addr.to_string()}</td>
                </tr>
            }
        })
        .collect_view();

    view! {
        <table class="peers">
            <thead>
                <tr>
                    <th>"Peer"</th>
                    <th>"Address"</th>
                </tr>
            </thead>
            <tbody>
                {if peers.is_empty() {
                    view! {
                        <tr>
                            <td colspan="2" class="empty">
                                "No peers discovered yet"
                            </td>
                        </tr>
                    }
                        .into_any()
                } else {
                    rows.into_any()
                }}
            </tbody>
        </table>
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

#[server]
async fn get_peers() -> Result<Vec<DiscoveredPeer>, AppError> {
    let state = crate::web::utils::expect_app_state();
    let peers = state.peers.borrow().clone();
    Ok(peers)
}
