//! Apiferry web UI (Leptos, compiled to WebAssembly). The same bundle runs in the
//! browser (served by apiferry-server) and inside the desktop app.
mod api;
mod app;
mod editors;
mod modals;
mod request;
mod scripts;
mod runner;
mod cookies;
mod sidebar;
mod store;
mod updates;
mod util;

use wasm_bindgen::prelude::*;

const SIGNATURE: &str = r#"
  ___      _ _         _
 / __| __ _(_) |____ _| |_
 \__ \/ _` | | / / _` |  _|
 |___/\__,_|_|_\_\__,_|\__|

        .-"""-.
       /  o o  \      Apiferry — made slowly, runs fast.
       \   ^   /      (the sloth wrote the UI, Rust made it quick)
        '-...-'
       /|     |\
"#;

#[wasm_bindgen(start)]
pub fn start() {
    console_error_panic_hook::set_once();
    web_sys::console::log_1(&JsValue::from_str(SIGNATURE));
    web_sys::console::log_1(&JsValue::from_str(
        "Built by Saikat · https://saikatroy.netlify.app/ · ☕ https://buymeacoffee.com/njmsaikat · https://github.com/saikatnjm",
    ));
    leptos::mount::mount_to_body(app::App);
}
