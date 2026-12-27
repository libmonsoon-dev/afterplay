use leptos::prelude::*;

use crate::dto::{AppError, PeerSyncRow};

#[component]
pub fn SyncPage() -> impl IntoView {
    let peers = Resource::new(|| (), |_| get_peer_sync_rows());

    view! {
        <div class="sync-page">
            <h1>"Sync"</h1>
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
fn PeerTable(peers: Vec<PeerSyncRow>) -> impl IntoView {
    let rows = peers
        .iter()
        .map(|row| {
            let status = row.status.label();
            let status_class = match row.status {
                crate::dto::PeerSyncStatus::Online => "status-online",
                crate::dto::PeerSyncStatus::Unavailable => "status-unavailable",
                crate::dto::PeerSyncStatus::Syncing => "status-syncing",
            };
            view! {
                <tr>
                    <td>{row.peer.id.to_string()}</td>
                    <td>{row.peer.addr.to_string()}</td>
                    <td class=status_class>{status}</td>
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
                    <th>"Status"</th>
                </tr>
            </thead>
            <tbody>
                {if peers.is_empty() {
                    view! {
                        <tr>
                            <td colspan="3" class="empty">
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
async fn get_peer_sync_rows() -> Result<Vec<PeerSyncRow>, AppError> {
    let state = crate::web::utils::expect_app_state();
    let mut peers = state.peers.borrow().clone();
    peers.sort_by_key(|peer| peer.id);

    let sync = state.sync.read().await;
    let rows = peers
        .into_iter()
        .map(|peer| PeerSyncRow {
            status: sync.peer_status(peer.id),
            peer,
        })
        .collect();

    Ok(rows)
}
