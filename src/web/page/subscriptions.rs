use leptos::html::Input;
use leptos::prelude::*;
use leptos_router::components::Redirect;

use crate::dto::{AppError, StagedVideo, VideoDetails};

/// Formats a Unix timestamp using the browser's locale and time zone, falling
/// back to the server-rendered label if `Intl` is unavailable. Always returns a
/// `String` so SSR and hydration produce the same text node shape.
#[cfg(feature = "hydrate")]
fn format_published_at(seconds: i64, fallback: &str) -> String {
    use js_sys::{Array, Date, Intl};

    let options = Intl::DateTimeFormatOptions::new();
    options.set_date_style(Intl::DateTimeStyle::Medium);
    options.set_time_style(Intl::DateTimeStyle::Short);

    let formatter = Intl::DateTimeFormat::new(&Array::new(), &options);
    let date = Date::new(&wasm_bindgen::JsValue::from_f64(seconds as f64 * 1000.0));
    formatter
        .format()
        .call1(formatter.as_ref(), date.as_ref())
        .ok()
        .and_then(|value| value.as_string())
        .unwrap_or_else(|| fallback.to_string())
}

#[cfg(not(feature = "hydrate"))]
fn format_published_at(_seconds: i64, fallback: &str) -> String {
    fallback.to_string()
}

fn format_duration(seconds: i64) -> String {
    if seconds <= 0 {
        return String::new();
    }
    let h = seconds / 3600;
    let m = (seconds % 3600) / 60;
    let s = seconds % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

#[component]
pub fn SubscriptionsPage() -> impl IntoView {
    // Blocking so SSR resolves the sign-in state before headers are sent.
    let authenticated = Resource::new_blocking(|| (), |_| subscriptions_is_authenticated());

    view! {
        <Suspense fallback=|| {
            view! { <p>"Loading…"</p> }
        }>
            {move || {
                authenticated
                    .get()
                    .map(|result| match result {
                        Ok(true) => view! { <SubscriptionsContent /> }.into_any(),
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
fn SubscriptionsContent() -> impl IntoView {
    // Effects only run on the client after hydration, so the first render uses
    // exactly the server labels and then switches to browser-locale Intl output.
    let intl_ready = RwSignal::new(false);
    Effect::new(move |_| intl_ready.set(true));

    let staged = RwSignal::new(Vec::<StagedVideo>::new());
    let input_ref = NodeRef::<Input>::new();
    let add_error = RwSignal::new(String::new());
    let save_status = RwSignal::new(String::new());

    let add = Action::new(move |_: &()| {
        let raw = input_ref
            .get()
            .map(|element| element.value())
            .unwrap_or_default();
        async move {
            match fetch_video_details(raw).await {
                Ok(details) => {
                    staged.update(|rows| {
                        if !rows
                            .iter()
                            .any(|row| row.details.video_id == details.video_id)
                        {
                            rows.push(StagedVideo {
                                details,
                                checked: true,
                            });
                        }
                    });
                    add_error.set(String::new());
                    if let Some(input) = input_ref.get() {
                        input.set_value("");
                    }
                }
                Err(err) => add_error.set(err.message),
            }
        }
    });

    let save = Action::new(move |_: &()| {
        let checked: Vec<VideoDetails> = staged.with(|rows| {
            rows.iter()
                .filter(|row| row.checked)
                .map(|row| row.details.clone())
                .collect()
        });
        let checked_ids: Vec<String> = checked
            .iter()
            .map(|details| details.video_id.clone())
            .collect();
        async move {
            match save_videos(checked).await {
                Ok(count) => {
                    staged.update(|rows| {
                        rows.retain(|row| !checked_ids.contains(&row.details.video_id));
                    });
                    save_status.set(format!("Saved {count} video(s)"));
                }
                Err(err) => save_status.set(err.message),
            }
        }
    });

    view! {
        <div class="subscriptions-page">
            <h1>"Subscriptions"</h1>
            <form
                class="add-video"
                on:submit=move |ev| {
                    ev.prevent_default();
                    add.dispatch(());
                }
            >
                <input
                    type="text"
                    node_ref=input_ref
                    placeholder="https://www.youtube.com/watch?v=..."
                />
                <button type="submit" disabled=move || add.pending().get()>
                    "Add"
                </button>
            </form>
            <p class="row-status">{move || add_error.get()}</p>

            <div class="save-bar">
                <button
                    type="button"
                    disabled=move || {
                        save.pending().get()
                            || staged.with(|rows| !rows.iter().any(|row| row.checked))
                    }
                    on:click=move |_| {
                        save.dispatch(());
                    }
                >
                    "Save"
                </button>
                <span class="save-status">{move || save_status.get()}</span>
            </div>

            <table class="subscriptions">
                <thead>
                    <tr>
                        <th></th>
                        <th class="channel-image">"Channel image"</th>
                        <th>"Channel name"</th>
                        <th>"Title"</th>
                        <th>"Thumbnail"</th>
                        <th>"Published"</th>
                        <th>"Duration"</th>
                    </tr>
                </thead>
                <tbody>
                    {move || {
                        let rows = staged.get();
                        if rows.is_empty() {
                            view! {
                                <tr>
                                    <td colspan="7" class="empty">
                                        "No videos added yet"
                                    </td>
                                </tr>
                            }
                                .into_any()
                        } else {
                            rows.into_iter()
                                .map(|row| {
                                    let row_id = row.details.video_id.clone();
                                    let VideoDetails {
                                        channel_title,
                                        channel_thumbnail_url,
                                        title,
                                        thumbnail_url,
                                        published_at,
                                        duration_seconds,
                                        published_label,
                                        ..
                                    } = row.details;
                                    let published_label = published_label.unwrap_or_default();
                                    let channel_image = channel_thumbnail_url
                                        .map(|url| {
                                            let alt = channel_title.clone();
                                            view! {
                                                <img
                                                    class="channel-avatar"
                                                    src=url
                                                    alt=alt
                                                    width="40"
                                                    height="40"
                                                />
                                            }
                                        });
                                    let thumbnail = thumbnail_url
                                        .map(|url| {
                                            let alt = title.clone();
                                            view! {
                                                <img
                                                    class="video-thumbnail"
                                                    src=url
                                                    alt=alt
                                                    width="320"
                                                    height="180"
                                                />
                                            }
                                        });
                                    view! {
                                        <tr>
                                            <td>
                                                <input
                                                    type="checkbox"
                                                    prop:checked=row.checked
                                                    on:change=move |ev| {
                                                        let checked = event_target_checked(&ev);
                                                        let row_id = row_id.clone();
                                                        staged
                                                            .update(|rows| {
                                                                if let Some(row) = rows
                                                                    .iter_mut()
                                                                    .find(|row| row.details.video_id == row_id)
                                                                {
                                                                    row.checked = checked;
                                                                }
                                                            });
                                                    }
                                                />
                                            </td>
                                            <td class="channel-image">{channel_image}</td>
                                            <td>{channel_title}</td>
                                            <td>{title}</td>
                                            <td>{thumbnail}</td>
                                            <td>
                                                {move || {
                                                    if intl_ready.get() {
                                                        published_at
                                                            .map(|seconds| {
                                                                format_published_at(seconds, &published_label)
                                                            })
                                                            .unwrap_or_default()
                                                    } else {
                                                        published_label.clone()
                                                    }
                                                }}
                                            </td>
                                            <td>{format_duration(duration_seconds)}</td>
                                        </tr>
                                    }
                                })
                                .collect_view()
                                .into_any()
                        }
                    }}
                </tbody>
            </table>
        </div>
    }
}

#[server(endpoint = "subscriptions_is_authenticated")]
async fn subscriptions_is_authenticated() -> Result<bool, AppError> {
    use crate::database::repository::{SettingsRepo, SettingsRepoImpl};
    use crate::settings_keys::SettingsKey;

    let state = crate::web::utils::expect_app_state();
    let settings = SettingsRepoImpl::new(std::sync::Arc::clone(&state.db));
    let refresh_token = settings.get_string(SettingsKey::RefreshToken).await?;
    Ok(refresh_token.is_some_and(|token| !token.trim().is_empty()))
}

#[server(endpoint = "fetch_video_details", input = leptos::server_fn::codec::Json)]
async fn fetch_video_details(url: String) -> Result<VideoDetails, AppError> {
    use std::sync::Arc;

    use crate::database::repository::{
        LocalSettingsRepoImpl, SettingsRepo, SettingsRepoImpl, YoutubeRepoImpl,
    };
    use crate::settings_keys::SettingsKey;
    use crate::youtube::videos;

    let state = crate::web::utils::expect_app_state();
    let settings = SettingsRepoImpl::new(Arc::clone(&state.db));
    let access_token = settings
        .get_string(SettingsKey::AccessToken)
        .await?
        .map(|token| token.trim().to_string())
        .filter(|token| !token.is_empty())
        .ok_or_else(|| AppError::new("Google access token is missing; sign in again"))?;

    let local_settings = LocalSettingsRepoImpl::new(Arc::clone(&state.db));
    let client = videos::http_client_for_settings(&local_settings).await?;
    let mut details = videos::fetch_video(&client, &access_token, &url).await?;

    let repo = YoutubeRepoImpl::new(Arc::clone(&state.db));
    let channel_id = details.channel_id.clone();
    let channel = videos::resolve_channel(&repo, &channel_id, || {
        videos::fetch_channel(&client, &access_token, &channel_id)
    })
    .await?;
    details.channel_title = channel.title.unwrap_or(details.channel_title);
    details.channel_thumbnail_url = channel.thumbnail_url;

    Ok(details)
}

#[server(endpoint = "save_videos", input = leptos::server_fn::codec::Json)]
async fn save_videos(videos: Vec<VideoDetails>) -> Result<usize, AppError> {
    use std::sync::Arc;

    use crate::database::repository::YoutubeRepoImpl;
    use crate::database::repository::traits::{YoutubeRepo, YoutubeVideo};

    let state = crate::web::utils::expect_app_state();
    let repo = YoutubeRepoImpl::new(Arc::clone(&state.db));
    let rows = videos
        .into_iter()
        .map(|video| YoutubeVideo {
            video_id: video.video_id,
            channel_id: video.channel_id,
            title: video.title,
            thumbnail_url: video.thumbnail_url,
            published_at: video.published_at,
            duration_seconds: video.duration_seconds,
            video_type: video.video_type,
            seen_at: None,
        })
        .collect::<Vec<_>>();
    Ok(repo.insert_missing_videos(&rows).await?)
}
