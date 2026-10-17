use crate::http::AppState;

pub fn expect_app_state() -> AppState {
    leptos::prelude::expect_context()
}

pub fn expect_response_options() -> leptos_axum::ResponseOptions {
    leptos::prelude::expect_context()
}
