pub mod app;
pub(crate) mod error;
mod page;
#[cfg(feature = "ssr")]
pub(crate) mod utils;

#[cfg(feature = "hydrate")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn hydrate() {
    console_error_panic_hook::set_once();
    leptos::mount::hydrate_body(crate::web::app::App);
}
