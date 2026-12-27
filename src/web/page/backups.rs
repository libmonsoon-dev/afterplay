use leptos::prelude::*;

use crate::dto::{AppError, BackupInfo};

/// Formats a Unix timestamp using the browser's locale and time zone, falling
/// back to the server-rendered label if `Intl` is unavailable. Always returns a
/// `String` so SSR and hydration produce the same text node shape.
#[cfg(feature = "hydrate")]
fn format_backup_time(seconds: i64, fallback: &str) -> String {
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
fn format_backup_time(_seconds: i64, fallback: &str) -> String {
    fallback.to_string()
}

/// Deterministic SSR/hydration fallback for row counts.
fn format_count_grouped(count: u64) -> String {
    let digits = count.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    grouped.chars().rev().collect()
}

/// Formats a row count with locale-aware thousands separators on the client.
#[cfg(feature = "hydrate")]
fn format_video_count(count: u64, fallback: &str) -> String {
    use js_sys::{Array, Intl};

    let formatter = Intl::NumberFormat::new(&Array::new(), &Intl::NumberFormatOptions::new());
    formatter
        .format()
        .call1(
            formatter.as_ref(),
            &wasm_bindgen::JsValue::from_f64(count as f64),
        )
        .ok()
        .and_then(|value| value.as_string())
        .unwrap_or_else(|| fallback.to_string())
}

#[cfg(not(feature = "hydrate"))]
fn format_video_count(_count: u64, fallback: &str) -> String {
    fallback.to_string()
}

fn format_size(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;

    let value = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if value < MIB {
        format!("{:.1} KiB", value / KIB)
    } else if value < GIB {
        format!("{:.2} MiB", value / MIB)
    } else {
        format!("{:.2} GiB", value / GIB)
    }
}

#[component]
pub fn BackupsPage() -> impl IntoView {
    let backups = Resource::new(|| (), |_| get_backup_rows());

    view! {
        <div class="backups-page">
            <h1>"Backups"</h1>
            <Suspense fallback=|| {
                view! { <p>"Loading backups…"</p> }
            }>
                {move || {
                    backups
                        .get()
                        .map(|result| match result {
                            Ok(list) => view! { <BackupTable backups=list /> }.into_any(),
                            Err(err) => {
                                view! {
                                    <p class="error">{format!("Failed to load backups: {err}")}</p>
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
fn BackupTable(backups: Vec<BackupInfo>) -> impl IntoView {
    // Effects only run on the client after hydration, so the first render uses
    // exactly the server labels and then switches to browser-locale Intl output.
    let intl_ready = RwSignal::new(false);
    Effect::new(move |_| intl_ready.set(true));

    let rows = backups
        .iter()
        .map(|row| {
            let modified_at = row.modified_at;
            let time_label = row.time_label.clone();
            let count = row.video_count;
            let count_label = format_count_grouped(count);
            view! {
                <tr>
                    <td>
                        {move || {
                            if intl_ready.get() {
                                format_backup_time(modified_at, &time_label)
                            } else {
                                time_label.clone()
                            }
                        }}
                    </td>
                    <td>{format_size(row.size_bytes)}</td>
                    <td>
                        {move || {
                            if intl_ready.get() {
                                format_video_count(count, &count_label)
                            } else {
                                count_label.clone()
                            }
                        }}
                    </td>
                </tr>
            }
        })
        .collect_view();

    view! {
        <table class="backups">
            <thead>
                <tr>
                    <th>"Backed up at"</th>
                    <th>"Size"</th>
                    <th>"Videos"</th>
                </tr>
            </thead>
            <tbody>
                {if backups.is_empty() {
                    view! {
                        <tr>
                            <td colspan="3" class="empty">
                                "No backups yet"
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
async fn get_backup_rows() -> Result<Vec<BackupInfo>, AppError> {
    use anyhow::Context;

    let state = crate::web::utils::expect_app_state();
    let Some(cfg) = state.backup.clone() else {
        return Ok(Vec::new());
    };
    let rows = crate::backup::list(&cfg).await.context("read backups")?;
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_sizes_human_readably() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(1023), "1023 B");
        assert_eq!(format_size(1024), "1.0 KiB");
        assert_eq!(format_size(1536), "1.5 KiB");
        assert_eq!(format_size(1024 * 1024), "1.00 MiB");
        assert_eq!(format_size(1024 * 1024 + 512 * 1024), "1.50 MiB");
        assert_eq!(format_size(1024 * 1024 * 1024), "1.00 GiB");
    }

    #[test]
    fn groups_counts_with_thousands_separators() {
        assert_eq!(format_count_grouped(0), "0");
        assert_eq!(format_count_grouped(999), "999");
        assert_eq!(format_count_grouped(1000), "1,000");
        assert_eq!(format_count_grouped(1234567), "1,234,567");
    }
}
