use leptos::prelude::*;

use crate::dto::{AppError, DiscoveredPeer};

#[component]
pub fn HomePage() -> impl IntoView {
    let peers = Resource::new(|| (), |_| get_peers());

    view! {
        <div class="home">
            <h1>"Afterplay"</h1>
            <p>
                "LAN peer discovery. " "REST API: "<a href="/swagger-ui">"/swagger-ui"</a>
                ", health: "<a href="/api/v1/health">"/api/v1/health"</a> "."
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

#[server]
async fn get_peers() -> Result<Vec<DiscoveredPeer>, AppError> {
    let state = crate::web::utils::expect_app_state();
    Ok(state.peers.borrow().clone())
}
