use leptos::prelude::*;
use leptos_router::{
    NavigateOptions, components::Redirect, hooks::use_navigate, hooks::use_params_map,
    hooks::use_query_map,
};

use crate::dto::{
    AppError, VideoType, WatchChannelOption, WatchDurationStats, WatchFilters, WatchQueueRow,
    WatchSeenFilter, WatchSortBy, WatchSortOrder, WatchTypeFilter,
};

/// Tracks how many in-app `/watch` navigations happened in this tab, so the
/// Previous button is only enabled when there is an in-app page to go back to.
#[derive(Clone, Copy)]
pub struct WatchHistory {
    pub depth: RwSignal<usize>,
}

/// Blocks rendering until the sign-in state is known so `<Redirect>` emits a
/// real HTTP status during SSR.
#[component]
fn WatchAuthGate(children: ChildrenFn) -> impl IntoView {
    let authenticated = Resource::new_blocking(|| (), |_| watch_is_authenticated());

    view! {
        <Suspense fallback=|| {
            view! { <p>"Loading…"</p> }
        }>
            {move || {
                authenticated
                    .get()
                    .map(|result| match result {
                        Ok(true) => children().into_any(),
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

/// `/watch` without an id: redirects to the first video matching the query
/// filters, or shows the empty watch page when there are no matches.
#[component]
pub fn WatchIndexPage() -> impl IntoView {
    view! {
        <WatchAuthGate>
            <WatchIndexContent />
        </WatchAuthGate>
    }
}

#[component]
fn WatchIndexContent() -> impl IntoView {
    let query = use_query_map();
    let filters = Signal::derive(move || filters_from_query(query.get()));
    let first = Resource::new_blocking(move || filters.get(), watch_load_first_video);

    view! {
        <Suspense fallback=|| {
            view! { <p>"Loading…"</p> }
        }>
            {move || {
                first
                    .get()
                    .map(|result| match result {
                        Ok(Some(video_id)) => {
                            let path = filters.get_untracked().watch_path(&video_id);
                            view! { <Redirect path=path /> }.into_any()
                        }
                        Ok(None) => {
                            view! {
                                <WatchView video_id=Signal::derive(String::new) filters=filters />
                            }
                                .into_any()
                        }
                        Err(err) => {
                            view! { <p class="error">{format!("Failed to load videos: {err}")}</p> }
                                .into_any()
                        }
                    })
            }}
        </Suspense>
    }
}

/// `/watch/:id`
#[component]
pub fn WatchPage() -> impl IntoView {
    view! {
        <WatchAuthGate>
            <WatchPageContent />
        </WatchAuthGate>
    }
}

#[component]
fn WatchPageContent() -> impl IntoView {
    let params = use_params_map();
    let query = use_query_map();
    let video_id = Signal::derive(move || params.get().get("id").unwrap_or_default());
    let filters = Signal::derive(move || filters_from_query(query.get()));

    view! { <WatchView video_id=video_id filters=filters /> }
}

fn filters_from_query(query: leptos_router::params::ParamsMap) -> WatchFilters {
    WatchFilters {
        channel: query
            .get("channel")
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty()),
        seen: query
            .get("seen")
            .map(|value| WatchSeenFilter::parse(&value))
            .unwrap_or_default(),
        video_type: query
            .get("type")
            .map(|value| WatchTypeFilter::parse(&value))
            .unwrap_or_default(),
        sort_by: query
            .get("sort_by")
            .map(|value| WatchSortBy::parse(&value))
            .unwrap_or_default(),
        sort_order: query
            .get("sort_order")
            .map(|value| WatchSortOrder::parse(&value))
            .unwrap_or_default(),
    }
}

#[component]
fn WatchView(video_id: Signal<String>, filters: Signal<WatchFilters>) -> impl IntoView {
    let data = Resource::new(
        move || (video_id.get(), filters.get()),
        |(video_id, filters)| watch_load_page(video_id, filters),
    );
    let navigate = use_navigate();
    let history = use_context::<WatchHistory>()
        .expect("watch history context")
        .depth;
    let error = RwSignal::new(String::new());
    let ended_guard = RwSignal::new(String::new());
    let next_id = RwSignal::new(None::<String>);
    let video_type = RwSignal::new(VideoType::Video);

    // Effects only run on the client after hydration. Entering /watch from a
    // different route creates a fresh WatchView and resets the history depth.
    #[cfg(feature = "hydrate")]
    Effect::new(move |_| history.set(0));

    let nav_for_go_to = navigate.clone();
    let go_to = Callback::new(move |path: String| {
        history.update(|depth| *depth += 1);
        nav_for_go_to(&path, NavigateOptions::default());
    });

    let skip = Callback::new(move |(current, next): (String, Option<String>)| {
        let navigate = navigate.clone();
        leptos::task::spawn_local(async move {
            match watch_mark_seen(current).await {
                Ok(()) => error.set(String::new()),
                Err(err) => {
                    error.set(err.message);
                    return;
                }
            }
            if let Some(next) = next {
                history.update(|depth| *depth += 1);
                let path = filters.get_untracked().watch_path(&next);
                navigate(&path, NavigateOptions::default());
            }
        });
    });

    let like = Callback::new(move |video_id: String| {
        leptos::task::spawn_local(async move {
            match watch_like_video(video_id).await {
                Ok(()) => {
                    error.set(String::new());
                    data.refetch();
                }
                Err(err) => error.set(err.message),
            }
        });
    });

    let on_ended = Callback::new(move |_| {
        let current = video_id.get_untracked();
        if ended_guard.get_untracked() == current {
            return;
        }
        ended_guard.set(current.clone());
        skip.run((current, next_id.get_untracked()));
    });

    let previous = Callback::new(move |_| {
        if history.get_untracked() > 0 {
            history.update(|depth| *depth -= 1);
            #[cfg(feature = "hydrate")]
            client_js::history_back();
        }
    });

    view! {
        <div class="watch-page">
            <WatchPlayer
                video_id=video_id
                video_type=Signal::derive(move || video_type.get())
                on_ended=on_ended
            />
            <Suspense fallback=|| {
                view! { <p>"Loading…"</p> }
            }>
                {move || {
                    data.get()
                        .map(|result| match result {
                            Ok(page) => {
                                let current_id = video_id.get_untracked();
                                let can_go_back = history.get() > 0;
                                let first = page.queue.first().map(|row| row.video_id.clone());
                                next_id.set(first.clone());
                                let current_type = page
                                    .video
                                    .as_ref()
                                    .map(|video| video.video_type)
                                    .unwrap_or_default();
                                if video_type.get_untracked() != current_type {
                                    video_type.set(current_type);
                                }
                                let next_path = first
                                    .as_ref()
                                    .map(|id| page.filters.watch_path(id));
                                view! {
                                    <p class="watch-status">{move || error.get()}</p>
                                    <WatchControls
                                        video_id=current_id.clone()
                                        liked=page.liked
                                        has_video=page.video.is_some()
                                        can_go_back
                                        next_id=first
                                        next_path=next_path
                                        previous=previous
                                        like=like
                                        skip=skip
                                        go_to=go_to
                                    />
                                    <WatchFiltersBar
                                        filters=filters
                                        video_id=video_id
                                        channels=page.channels
                                    />
                                    <WatchQueueTable
                                        queue=page.queue
                                        stats=page.stats
                                        filters=page.filters
                                        go_to=go_to
                                    />
                                }
                                    .into_any()
                            }
                            Err(err) => {
                                view! {
                                    <p class="error">{format!("Failed to load video: {err}")}</p>
                                }
                                    .into_any()
                            }
                        })
                }}
            </Suspense>
        </div>
    }
}

/// Renders the player container and mounts the YouTube Iframe API on hydration.
#[component]
#[allow(unused_variables)]
fn WatchPlayer(
    video_id: Signal<String>,
    video_type: Signal<VideoType>,
    on_ended: Callback<()>,
) -> impl IntoView {
    #[cfg(feature = "hydrate")]
    Effect::new(move |_| {
        let id = video_id.get();
        if id.is_empty() {
            client_js::destroy_player();
        } else {
            client_js::mount_player(&id, video_type.get() == VideoType::Short, move || {
                on_ended.run(());
            });
        }
    });

    #[cfg(feature = "hydrate")]
    on_cleanup(client_js::destroy_player);

    view! {
        <div class="watch-player">
            <div id="watch-yt-player" class="watch-player-frame"></div>
        </div>
        {move || {
            let id = video_id.get();
            if id.is_empty() {
                view! { <p class="empty">"No video to play"</p> }.into_any()
            } else {
                view! { <p class="watch-video-id">{format!("Video: {id}")}</p> }.into_any()
            }
        }}
    }
}

#[component]
#[allow(clippy::too_many_arguments)]
fn WatchControls(
    video_id: String,
    liked: bool,
    has_video: bool,
    can_go_back: bool,
    next_id: Option<String>,
    next_path: Option<String>,
    previous: Callback<()>,
    like: Callback<String>,
    skip: Callback<(String, Option<String>)>,
    go_to: Callback<String>,
) -> impl IntoView {
    let video_for_like = video_id.clone();
    let video_for_skip = video_id.clone();
    let has_next = next_id.is_some();
    let path_for_next = next_path;

    view! {
        <div class="watch-controls">
            <button type="button" disabled=move || !can_go_back on:click=move |_| previous.run(())>
                "Previous"
            </button>
            <button
                type="button"
                disabled=move || !has_next
                on:click=move |_| {
                    if let Some(path) = path_for_next.clone() {
                        go_to.run(path);
                    }
                }
            >
                "Next"
            </button>
            <button
                type="button"
                disabled=move || !has_video || liked
                on:click=move |_| like.run(video_for_like.clone())
            >
                {if liked { "Liked" } else { "Like" }}
            </button>
            <button
                type="button"
                disabled=move || !has_next
                on:click=move |_| skip.run((video_for_skip.clone(), next_id.clone()))
            >
                "Skip"
            </button>
        </div>
    }
}

#[component]
fn WatchFiltersBar(
    filters: Signal<WatchFilters>,
    video_id: Signal<String>,
    channels: Vec<WatchChannelOption>,
) -> impl IntoView {
    let go_to_navigate = use_navigate();
    let history = use_context::<WatchHistory>()
        .expect("watch history context")
        .depth;

    let apply = Callback::new(move |filters: WatchFilters| {
        let path = filters.watch_path(&video_id.get_untracked());
        history.update(|depth| *depth += 1);
        go_to_navigate(&path, NavigateOptions::default());
    });

    let channel_options = channels
        .into_iter()
        .map(|channel| {
            view! { <option value=channel.channel_id>{channel.title}</option> }
        })
        .collect_view();

    view! {
        <div class="watch-filters">
            <label>
                "Seen"
                <select
                    prop:value=move || filters.get().seen.as_str()
                    on:change=move |ev| {
                        let mut next = filters.get_untracked();
                        next.seen = WatchSeenFilter::parse(&event_target_value(&ev));
                        apply.run(next);
                    }
                >
                    <option value="unseen">"Unseen"</option>
                    <option value="seen">"Seen"</option>
                    <option value="all">"All"</option>
                </select>
            </label>
            <label>
                "Type"
                <select
                    prop:value=move || filters.get().video_type.as_str()
                    on:change=move |ev| {
                        let mut next = filters.get_untracked();
                        next.video_type = WatchTypeFilter::parse(&event_target_value(&ev));
                        apply.run(next);
                    }
                >
                    <option value="all">"All types"</option>
                    <option value="video">"Video"</option>
                    <option value="short">"Short"</option>
                    <option value="live">"Live"</option>
                </select>
            </label>
            <label>
                "Channel"
                <select
                    prop:value=move || filters.get().channel.clone().unwrap_or_default()
                    on:change=move |ev| {
                        let mut next = filters.get_untracked();
                        next.channel = Some(event_target_value(&ev)).filter(|v| !v.is_empty());
                        apply.run(next);
                    }
                >
                    <option value="">"All channels"</option>
                    {channel_options}
                </select>
            </label>
            <label>
                "Sort by"
                <select
                    prop:value=move || filters.get().sort_by.as_str()
                    on:change=move |ev| {
                        let mut next = filters.get_untracked();
                        next.sort_by = WatchSortBy::parse(&event_target_value(&ev));
                        apply.run(next);
                    }
                >
                    <option value="published_at">"Upload time"</option>
                </select>
            </label>
            <label>
                "Order"
                <select
                    prop:value=move || filters.get().sort_order.as_str()
                    on:change=move |ev| {
                        let mut next = filters.get_untracked();
                        next.sort_order = WatchSortOrder::parse(&event_target_value(&ev));
                        apply.run(next);
                    }
                >
                    <option value="desc">"Newest first"</option>
                    <option value="asc">"Oldest first"</option>
                </select>
            </label>
        </div>
    }
}

/// Formats a Unix timestamp using the browser's locale and time zone, falling
/// back to the server-rendered label if `Intl` is unavailable.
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
fn WatchQueueTable(
    queue: Vec<WatchQueueRow>,
    stats: WatchDurationStats,
    filters: WatchFilters,
    go_to: Callback<String>,
) -> impl IntoView {
    let duration_label = format_duration(stats.total_duration_seconds);
    let duration_label = if duration_label.is_empty() {
        "0:00".to_string()
    } else {
        duration_label
    };
    let video_word = if stats.video_count == 1 {
        "video"
    } else {
        "videos"
    };
    let summary = format!("{} {video_word}, {duration_label} total", stats.video_count);
    let intl_ready = RwSignal::new(false);
    Effect::new(move |_| intl_ready.set(true));

    let body = if queue.is_empty() {
        view! {
            <tr>
                <td colspan="6" class="empty">
                    "No videos"
                </td>
            </tr>
        }
        .into_any()
    } else {
        queue
            .into_iter()
            .map(|row| {
                let path = filters.watch_path(&row.video_id);
                let on_click_path = path.clone();
                let published_at = row.published_at;
                let duration_seconds = row.duration_seconds;
                let published_label = row.published_label.unwrap_or_default();
                let seen = if row.seen_at.is_some() {
                    "Seen"
                } else {
                    "Unseen"
                };
                view! {
                    <tr>
                        <td>
                            <a
                                href=path
                                class="watch-queue-link"
                                on:click=move |ev| {
                                    ev.prevent_default();
                                    go_to.run(on_click_path.clone());
                                }
                            >
                                {row.title}
                            </a>
                        </td>
                        <td>{row.channel_title}</td>
                        <td>
                            {move || {
                                if intl_ready.get() {
                                    published_at
                                        .map(|seconds| format_published_at(
                                            seconds,
                                            &published_label,
                                        ))
                                        .unwrap_or_default()
                                } else {
                                    published_label.clone()
                                }
                            }}
                        </td>
                        <td>{format_duration(duration_seconds)}</td>
                        <td>{row.video_type.label()}</td>
                        <td>{seen}</td>
                    </tr>
                }
            })
            .collect_view()
            .into_any()
    };

    view! {
        <p class="watch-stats">{summary}</p>
        <table class="watch-queue">
            <thead>
                <tr>
                    <th>"Title"</th>
                    <th>"Channel"</th>
                    <th>"Published"</th>
                    <th>"Duration"</th>
                    <th>"Type"</th>
                    <th>"Status"</th>
                </tr>
            </thead>
            <tbody>{body}</tbody>
        </table>
    }
}

#[server(endpoint = "watch_is_authenticated")]
async fn watch_is_authenticated() -> Result<bool, AppError> {
    use crate::database::repository::{SettingsRepo, SettingsRepoImpl};
    use crate::settings_keys::SettingsKey;

    let state = crate::web::utils::expect_app_state();
    let settings = SettingsRepoImpl::new(std::sync::Arc::clone(&state.db));
    let refresh_token = settings.get_string(SettingsKey::RefreshToken).await?;
    Ok(refresh_token.is_some_and(|token| !token.trim().is_empty()))
}

#[server(endpoint = "watch_load_first_video", input = leptos::server_fn::codec::Json)]
async fn watch_load_first_video(filters: WatchFilters) -> Result<Option<String>, AppError> {
    use std::sync::Arc;

    use crate::database::repository::traits::WatchQueueQuery;
    use crate::database::repository::{YoutubeRepo, YoutubeRepoImpl};

    let state = crate::web::utils::expect_app_state();
    let repo = YoutubeRepoImpl::new(Arc::clone(&state.db));
    let rows = repo
        .list_watch_queue(&WatchQueueQuery {
            filters,
            exclude_video_id: None,
            limit: 1,
        })
        .await?;
    Ok(rows.into_iter().next().map(|row| row.video_id))
}

#[server(endpoint = "watch_load_page", input = leptos::server_fn::codec::Json)]
async fn watch_load_page(
    video_id: String,
    filters: WatchFilters,
) -> Result<crate::dto::WatchPageData, AppError> {
    use std::sync::Arc;

    use crate::database::repository::traits::WatchQueueQuery;
    use crate::database::repository::{YoutubeRepo, YoutubeRepoImpl};
    use crate::dto::{WatchChannelOption, WatchPageData, WatchVideo};

    let state = crate::web::utils::expect_app_state();
    let repo = YoutubeRepoImpl::new(Arc::clone(&state.db));
    let video = repo.get_watch_video(&video_id).await?;
    let current = match video {
        Some(v) => {
            let channel_title = repo
                .get_channel(&v.channel_id)
                .await?
                .and_then(|channel| channel.title)
                .filter(|title| !title.trim().is_empty())
                .unwrap_or_else(|| v.channel_id.clone());
            Some(WatchVideo {
                video_id: v.video_id,
                channel_id: v.channel_id.clone(),
                channel_title,
                title: v.title,
                thumbnail_url: v.thumbnail_url,
                published_at: v.published_at,
                duration_seconds: v.duration_seconds,
                video_type: v.video_type,
                seen_at: v.seen_at,
            })
        }
        None => None,
    };
    let liked = repo.get_liked_at(&video_id).await?.is_some();
    let queue = repo
        .list_watch_queue(&WatchQueueQuery {
            filters: filters.clone(),
            exclude_video_id: Some(video_id.clone()),
            limit: 10,
        })
        .await?;
    let channels = repo
        .list_channels_for_filter()
        .await?
        .into_iter()
        .map(|channel| WatchChannelOption {
            title: channel
                .title
                .filter(|title| !title.trim().is_empty())
                .unwrap_or_else(|| channel.channel_id.clone()),
            channel_id: channel.channel_id,
        })
        .collect();
    let stats = repo.watch_duration_stats(&filters).await?;
    Ok(WatchPageData {
        video: current,
        liked,
        queue,
        channels,
        filters,
        stats,
    })
}

#[server(endpoint = "watch_like_video", input = leptos::server_fn::codec::Json)]
async fn watch_like_video(video_id: String) -> Result<(), AppError> {
    use std::sync::Arc;

    use crate::database::repository::{
        LocalSettingsRepoImpl, SettingsRepo, SettingsRepoImpl, YoutubeRepo, YoutubeRepoImpl,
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

    let repo = YoutubeRepoImpl::new(Arc::clone(&state.db));
    if repo.get_liked_at(&video_id).await?.is_some() {
        return Ok(());
    }

    let local_settings = LocalSettingsRepoImpl::new(Arc::clone(&state.db));
    let client = videos::http_client_for_settings(&local_settings).await?;
    videos::like_video(&client, &access_token, &video_id).await?;
    repo.insert_like(&video_id, chrono::Utc::now().timestamp())
        .await?;
    Ok(())
}

#[server(endpoint = "watch_mark_seen", input = leptos::server_fn::codec::Json)]
async fn watch_mark_seen(video_id: String) -> Result<(), AppError> {
    use std::sync::Arc;

    use crate::database::repository::{YoutubeRepo, YoutubeRepoImpl};

    let state = crate::web::utils::expect_app_state();
    let repo = YoutubeRepoImpl::new(Arc::clone(&state.db));
    repo.mark_seen(&video_id).await?;
    Ok(())
}

#[cfg(feature = "hydrate")]
mod client_js {
    use std::cell::RefCell;

    use wasm_bindgen::prelude::*;

    #[wasm_bindgen(inline_js = r#"
        var __afterplayOnEnded = null;
        var __afterplayPendingVideoId = null;
        var __afterplayPlayer = null;
        var __afterplayShortMode = false;
        var __afterplayShortPoll = null;
        var __afterplayShortFired = false;
        var __afterplayShortPrevTime = null;
        var __afterplayCurrentVideoId = null;
        function __afterplayTriggerEnded() {
            __afterplayShortFired = true;
            if (typeof __afterplayOnEnded === 'function') __afterplayOnEnded();
        }
        function __afterplayCheckShortEnd() {
            if (!__afterplayShortMode || __afterplayShortFired) return;
            var player = __afterplayPlayer;
            if (!player || typeof player.getCurrentTime !== 'function') return;
            var current = player.getCurrentTime();
            var duration = player.getDuration();
            if (typeof current !== 'number' || !isFinite(current)) return;
            var durationKnown = typeof duration === 'number' && duration > 0 && isFinite(duration);
            var finished = durationKnown && current >= duration - 0.25;
            var looped = typeof __afterplayShortPrevTime === 'number'
                && __afterplayShortPrevTime >= 1
                && current < __afterplayShortPrevTime - 1
                && (!durationKnown || __afterplayShortPrevTime >= duration - 1);
            __afterplayShortPrevTime = current;
            if (finished || looped) __afterplayTriggerEnded();
        }
        export function setYouTubeShortMode(isShort) {
            if (__afterplayShortPoll) { clearInterval(__afterplayShortPoll); __afterplayShortPoll = null; }
            __afterplayShortMode = !!isShort;
            __afterplayShortFired = false;
            __afterplayShortPrevTime = null;
            if (__afterplayShortMode) __afterplayShortPoll = setInterval(__afterplayCheckShortEnd, 250);
        }
        export function ensureYouTubeIframeApi(onReady) {
            if (window.YT && window.YT.Player) { onReady(); return; }
            var prev = window.onYouTubeIframeAPIReady;
            window.onYouTubeIframeAPIReady = function () {
                if (typeof prev === 'function') prev();
                onReady();
            };
            if (!document.querySelector('script[data-afterplay-yt-api]')) {
                var script = document.createElement('script');
                script.src = 'https://www.youtube.com/iframe_api';
                script.async = true;
                script.setAttribute('data-afterplay-yt-api', '1');
                document.head.appendChild(script);
            }
        }
        export function setYouTubeOnEnded(cb) { __afterplayOnEnded = cb; }
        export function setYouTubePendingVideoId(videoId) { __afterplayPendingVideoId = videoId; }
        export function ytCreatePlayer(elementId) {
            __afterplayPlayer = new window.YT.Player(elementId, {
                host: 'https://www.youtube-nocookie.com',
                playerVars: { enablejsapi: 1, origin: window.location.origin },
                events: {
                    onReady: function (event) {
                        if (__afterplayPendingVideoId) {
                            __afterplayCurrentVideoId = __afterplayPendingVideoId;
                            event.target.loadVideoById(__afterplayPendingVideoId);
                            __afterplayPendingVideoId = null;
                        }
                    },
                    onStateChange: function (event) {
                        if (event.data === 0) __afterplayTriggerEnded();
                    }
                }
            });
            return __afterplayPlayer;
        }
        export function ytDestroyPlayer(player) {
            if (__afterplayShortPoll) { clearInterval(__afterplayShortPoll); __afterplayShortPoll = null; }
            __afterplayPlayer = null;
            __afterplayCurrentVideoId = null;
            if (player && typeof player.destroy === 'function') player.destroy();
        }
        export function ytLoadVideo(player, videoId) {
            if (__afterplayCurrentVideoId === videoId) return;
            __afterplayCurrentVideoId = videoId;
            if (player && typeof player.loadVideoById === 'function') player.loadVideoById(videoId);
        }
        export function ytIsConnected(player) {
            try {
                var el = player && typeof player.getIframe === 'function' ? player.getIframe() : null;
                return !!(el && el.isConnected);
            } catch (_) {
                return false;
            }
        }
        export function historyBack() { window.history.back(); }
    "#)]
    extern "C" {
        fn ensureYouTubeIframeApi(on_ready: &JsValue);
        fn setYouTubeOnEnded(cb: &JsValue);
        fn setYouTubeShortMode(is_short: bool);
        fn setYouTubePendingVideoId(video_id: &str);
        fn ytCreatePlayer(element_id: &str) -> JsValue;
        fn ytDestroyPlayer(player: &JsValue);
        fn ytLoadVideo(player: &JsValue, video_id: &str);
        fn ytIsConnected(player: &JsValue) -> bool;
        fn historyBack();
    }

    thread_local! {
        static PLAYER: RefCell<Option<JsValue>> = const { RefCell::new(None) };
        static ON_ENDED: RefCell<Option<Closure<dyn FnMut()>>> = const { RefCell::new(None) };
    }

    pub fn mount_player(video_id: &str, is_short: bool, on_ended: impl Fn() + 'static) {
        if video_id.trim().is_empty() {
            destroy_player();
            return;
        }

        let callback = Closure::new(on_ended);
        setYouTubeOnEnded(callback.as_ref());
        setYouTubeShortMode(is_short);
        ON_ENDED.with(|cell| *cell.borrow_mut() = Some(callback));
        setYouTubePendingVideoId(video_id);

        let existing = PLAYER.with(|cell| {
            let mut player_slot = cell.borrow_mut();
            if let Some(player) = player_slot.as_ref() {
                if ytIsConnected(player) {
                    ytLoadVideo(player, video_id);
                    return true;
                }
                // The player iframe was removed by a route change or rerender;
                // drop the stale handle and recreate it on the current container.
                *player_slot = None;
            }
            false
        });
        if existing {
            return;
        }

        let on_ready = Closure::once_into_js(create_player);
        ensureYouTubeIframeApi(&on_ready);
    }

    fn create_player() {
        PLAYER.with(|cell| {
            if let Some(old) = cell.borrow_mut().take() {
                ytDestroyPlayer(&old);
            }
            let player = ytCreatePlayer("watch-yt-player");
            *cell.borrow_mut() = Some(player);
        });
    }

    pub fn destroy_player() {
        setYouTubePendingVideoId("");
        setYouTubeShortMode(false);
        PLAYER.with(|cell| {
            if let Some(old) = cell.borrow_mut().take() {
                ytDestroyPlayer(&old);
            }
        });
    }

    pub fn history_back() {
        historyBack();
    }
}
