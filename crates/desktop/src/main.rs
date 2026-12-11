//! Apiferry desktop: the same Rust/WebAssembly UI in the system WebView (no bundled Chromium),
//! with requests sent natively from this PC so localhost and office-LAN APIs work directly.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use apiferry_core::{SendRequest, SendResponse};
use tauri::Manager;

#[tauri::command]
async fn send_request(req: SendRequest) -> Result<SendResponse, String> {
    apiferry_core::engine::send(req).await
}

/// "This computer": the built-in server, started once (on the first call) and kept for the
/// app's lifetime. Only reachable from this PC (127.0.0.1), with a token only this window gets;
/// the database lives in the app's data folder, readable only by this user.
static LOCAL: tokio::sync::OnceCell<Result<(String, String), String>> = tokio::sync::OnceCell::const_new();

#[tauri::command]
async fn local_server(app: tauri::AppHandle) -> Result<serde_json::Value, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?.join("local");
    match LOCAL.get_or_init(|| apiferry_server::start_local(dir)).await {
        Ok((url, token)) => Ok(serde_json::json!({ "url": url, "token": token })),
        Err(e) => Err(e.clone()),
    }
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
        .invoke_handler(tauri::generate_handler![send_request, local_server])
        // start the built-in server while the window loads
        .setup(|app| {
            let h = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let _ = local_server(h).await;
            });
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Apiferry");
}
