//! Apiferry web UI (Leptos, compiled to WebAssembly). The same bundle runs in the
//! browser (served by apiferry-server) and inside the desktop app.
mod api;
mod app;
mod collab;
mod specsync;
mod wsreq;
mod editors;
mod graphql;
mod grpcreq;
mod icons;
mod modals;
mod request;
mod scripts;
mod runner;
mod cookies;
mod sidebar;
mod signin;
mod tools;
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
    // desktop: connect to "This computer" (the built-in server) or the open team server first
    // plain browser task: Leptos's own task runner starts only when the app mounts
    wasm_bindgen_futures::spawn_local(async {
        api::prepare().await;
        leptos::mount::mount_to_body(app::App);
    });
}
