//! Apiferry desktop: the same Rust/WebAssembly UI in the system WebView (no bundled Chromium),
//! with requests sent natively from this PC so localhost and office-LAN APIs work directly.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use apiferry_core::{SendRequest, SendResponse};

#[tauri::command]
async fn send_request(req: SendRequest) -> Result<SendResponse, String> {
    apiferry_core::engine::send(req).await
}

/// Linux: WebKitGTK's GPU compositing costs about 45 MB (GL contexts and buffers in two processes)
/// and gains an API client nothing: the UI is text and forms. Software rendering also avoids the
/// blank-window bugs some GPU drivers have with WebKitGTK. `APIFERRY_GPU=1` turns it back on.
#[cfg(target_os = "linux")]
fn lighter_webview() {
    if std::env::var_os("APIFERRY_GPU").is_none() && std::env::var_os("WEBKIT_DISABLE_COMPOSITING_MODE").is_none() {
        std::env::set_var("WEBKIT_DISABLE_COMPOSITING_MODE", "1");
    }
}

fn main() {
    #[cfg(target_os = "linux")]
    lighter_webview();
    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .invoke_handler(tauri::generate_handler![send_request])
        .run(tauri::generate_context!())
        .expect("error while running Apiferry");
}
