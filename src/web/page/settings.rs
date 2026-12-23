use leptos::html::Input;
use leptos::prelude::*;
use serde::{Deserialize, Serialize};

use crate::dto::AppError;
use crate::settings_keys::{LocalSettingsKey, SettingsKey};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeyValue<K> {
    pub key: K,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SettingsKeys {
    pub shared: Vec<SettingsKey>,
    pub local: Vec<LocalSettingsKey>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SettingsValues {
    pub shared: Vec<KeyValue<SettingsKey>>,
    pub local: Vec<KeyValue<LocalSettingsKey>>,
}

#[component]
pub fn SettingsPage() -> impl IntoView {
    let data = Resource::new(|| (), |_| load_settings());
    let status = RwSignal::new(String::new());
    let on_saved = Callback::new(move |()| {
        status.set("Saved".to_string());
        data.refetch();
    });

    view! {
        <div class="settings-page">
            <h1>"Settings"</h1>
            <p>
                "Keys come from the " <code>"SettingsKey"</code> " and "
                <code>"LocalSettingsKey"</code> " enums. Values are edited as raw text."
            </p>
            <p class="page-status">{move || status.get()}</p>
            <Transition fallback=|| {
                view! { <p>"Loading settings…"</p> }
            }>
                {move || {
                    data.get()
                        .map(|result| match result {
                            Ok((keys, values)) => {
                                view! {
                                    <SharedSettingsSection
                                        keys=keys.shared
                                        values=values.shared
                                        on_saved=on_saved
                                    />
                                    <LocalSettingsSection
                                        keys=keys.local
                                        values=values.local
                                        on_saved=on_saved
                                    />
                                }
                                    .into_any()
                            }
                            Err(err) => {
                                view! {
                                    <p class="error">{format!("Failed to load settings: {err}")}</p>
                                }
                                    .into_any()
                            }
                        })
                }}
            </Transition>
        </div>
    }
}

#[component]
fn SettingsSection(title: &'static str, class: &'static str, children: Children) -> impl IntoView {
    view! {
        <section class=format!("settings {class}")>
            <h2>{title}</h2>
            <table>
                <thead>
                    <tr>
                        <th>"Key"</th>
                        <th>"Value"</th>
                        <th></th>
                    </tr>
                </thead>
                <tbody>{children()}</tbody>
            </table>
        </section>
    }
}

#[component]
fn SharedSettingsSection(
    keys: Vec<SettingsKey>,
    values: Vec<KeyValue<SettingsKey>>,
    on_saved: Callback<()>,
) -> impl IntoView {
    let rows = keys
        .into_iter()
        .map(|setting_key| {
            let value = values
                .iter()
                .find(|entry| entry.key == setting_key)
                .map(|entry| entry.value.clone())
                .unwrap_or_default();
            view! { <SharedSettingsRow setting_key=setting_key value=value on_saved=on_saved /> }
        })
        .collect_view();

    view! {
        <SettingsSection title="Shared settings" class="shared">
            {rows}
        </SettingsSection>
    }
}

#[component]
fn LocalSettingsSection(
    keys: Vec<LocalSettingsKey>,
    values: Vec<KeyValue<LocalSettingsKey>>,
    on_saved: Callback<()>,
) -> impl IntoView {
    let rows = keys
        .into_iter()
        .map(|setting_key| {
            let value = values
                .iter()
                .find(|entry| entry.key == setting_key)
                .map(|entry| entry.value.clone())
                .unwrap_or_default();
            view! { <LocalSettingsRow setting_key=setting_key value=value on_saved=on_saved /> }
        })
        .collect_view();

    view! {
        <SettingsSection title="Local settings" class="local">
            {rows}
        </SettingsSection>
    }
}

#[component]
fn SharedSettingsRow(
    setting_key: SettingsKey,
    value: String,
    on_saved: Callback<()>,
) -> impl IntoView {
    let input_ref = NodeRef::<Input>::new();
    let save = Action::new(move |_: &()| {
        let raw = input_ref
            .get()
            .map(|element| element.value())
            .unwrap_or_default();
        async move {
            let result = save_shared_setting(setting_key, raw).await;
            if result.is_ok() {
                on_saved.run(());
            }
            result
        }
    });

    view! {
        <tr>
            <td>
                <code>{setting_key.as_str()}</code>
            </td>
            <td>
                <input type="text" node_ref=input_ref value=value />
            </td>
            <td>
                <button
                    type="button"
                    disabled=move || save.pending().get()
                    on:click=move |_| {
                        save.dispatch(());
                    }
                >
                    "Save"
                </button>
                <span class="row-status">
                    {move || match save.value().get() {
                        Some(Err(err)) => err.message,
                        _ => String::new(),
                    }}
                </span>
            </td>
        </tr>
    }
}

#[component]
fn LocalSettingsRow(
    setting_key: LocalSettingsKey,
    value: String,
    on_saved: Callback<()>,
) -> impl IntoView {
    let input_ref = NodeRef::<Input>::new();
    let save = Action::new(move |_: &()| {
        let raw = input_ref
            .get()
            .map(|element| element.value())
            .unwrap_or_default();
        async move {
            let result = save_local_setting(setting_key, raw).await;
            if result.is_ok() {
                on_saved.run(());
            }
            result
        }
    });

    view! {
        <tr>
            <td>
                <code>{setting_key.as_str()}</code>
            </td>
            <td>
                <input type="text" node_ref=input_ref value=value />
            </td>
            <td>
                <button
                    type="button"
                    disabled=move || save.pending().get()
                    on:click=move |_| {
                        save.dispatch(());
                    }
                >
                    "Save"
                </button>
                <span class="row-status">
                    {move || match save.value().get() {
                        Some(Err(err)) => err.message,
                        _ => String::new(),
                    }}
                </span>
            </td>
        </tr>
    }
}

async fn load_settings() -> Result<(SettingsKeys, SettingsValues), AppError> {
    let keys = get_settings_keys();
    let values = get_settings_values();
    Ok((keys.await?, values.await?))
}

#[server(endpoint = "settings_keys")]
async fn get_settings_keys() -> Result<SettingsKeys, AppError> {
    Ok(SettingsKeys {
        shared: SettingsKey::ALL.to_vec(),
        local: LocalSettingsKey::ALL.to_vec(),
    })
}

#[server(endpoint = "settings_values")]
async fn get_settings_values() -> Result<SettingsValues, AppError> {
    use crate::database::repository::{
        LocalSettingsRepo, LocalSettingsRepoImpl, SettingsRepo, SettingsRepoImpl,
    };

    let state = crate::web::utils::expect_app_state();
    let settings = SettingsRepoImpl::new(std::sync::Arc::clone(&state.db));
    let local_settings = LocalSettingsRepoImpl::new(std::sync::Arc::clone(&state.db));

    let mut shared = Vec::with_capacity(SettingsKey::ALL.len());
    for key in SettingsKey::ALL {
        if let Some(value) = settings.get_string(*key).await? {
            shared.push(KeyValue { key: *key, value });
        }
    }

    let mut local = Vec::with_capacity(LocalSettingsKey::ALL.len());
    for key in LocalSettingsKey::ALL {
        if let Some(value) = local_settings.get_string(*key).await? {
            local.push(KeyValue { key: *key, value });
        }
    }

    Ok(SettingsValues { shared, local })
}

#[server(endpoint = "save_shared_setting")]
async fn save_shared_setting(key: SettingsKey, value: String) -> Result<(), AppError> {
    use crate::database::repository::{SettingsRepo, SettingsRepoImpl};

    let state = crate::web::utils::expect_app_state();
    let settings = SettingsRepoImpl::new(std::sync::Arc::clone(&state.db));
    settings.set_string(key, value.trim().to_string()).await?;
    Ok(())
}

#[server(endpoint = "save_local_setting")]
async fn save_local_setting(key: LocalSettingsKey, value: String) -> Result<(), AppError> {
    use crate::database::repository::{LocalSettingsRepo, LocalSettingsRepoImpl};

    let state = crate::web::utils::expect_app_state();
    let local_settings = LocalSettingsRepoImpl::new(std::sync::Arc::clone(&state.db));
    local_settings
        .set_string(key, value.trim().to_string())
        .await?;
    Ok(())
}
