//! Apiferry desktop: the same Rust/WebAssembly UI in the system WebView (no bundled Chromium),
//! with requests sent natively from this PC so localhost and office-LAN APIs work directly.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use apiferry_core::{SendRequest, SendResponse};

#[tauri::command]
async fn send_request(req: SendRequest) -> Result<SendResponse, String> {
    apiferry_core::engine::send(req).await
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![send_request])
        .run(tauri::generate_context!())
        .expect("error while running Apiferry");
}
