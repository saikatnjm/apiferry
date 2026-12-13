//! Apiferry Native: the desktop API client drawn natively with egui (no WebView, no Electron).
//! It talks to an Apiferry server (a team server, or the built-in one for "This computer") over
//! its REST + WebSocket API, and sends requests from this PC with the apiferry-core engine.
//!
//!   apiferry-native [file to open ...]
//!
//! Files given on the command line (Postman collections and environments, OpenAPI, cURL...) open
//! in a temporary workspace on this computer. `APIFERRY_BENCH_ROUNDS=n` then sends every
//! request n times, and `APIFERRY_BENCH_OUT=path` gets "<count> sent" when done (to measure the
//! app in use).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// Modules owned by parallel agents: keep these three lines (see docs/native-plan.md).
#[allow(dead_code)]
mod icons;
#[allow(dead_code)]
mod script;
#[allow(dead_code)]
mod widgets;

mod app;
mod chat;
mod codegen;
mod cookiejar;
mod extras;
mod gitbackup;
mod host;
mod local;
mod localdata;
mod localtime;
mod net;
mod notify;
mod oauth;
#[cfg(all(unix, not(target_os = "macos")))]
mod paste;
mod persist;
mod prefs;
mod proto;
mod runner;
#[cfg(feature = "shots")]
mod shots;
mod snippet;
mod state;
mod team;
mod theme;
mod ui;
mod update;
#[cfg(windows)]
mod winlink;

use eframe::egui;

const SIGNATURE: &str = r#"
  ___      _ _         _
 / __| __ _(_) |____ _| |_
 \__ \/ _` | | / / _` |  _|
 |___/\__,_|_|_\_\__,_|\__|

        .-"""-.
       /  o o  \      Apiferry - made slowly, runs fast.
       \   ^   /      (the sloth wrote the UI, Rust made it quick)
        '-...-'
       /|     |\
  Built by Saikat · https://saikatroy.netlify.app/ · https://buymeacoffee.com/njmsaikat · https://github.com/saikatnjm
"#;

fn main() -> eframe::Result {
    let start = std::time::Instant::now();
    let files: Vec<String> = std::env::args().skip(1).filter(|a| !a.starts_with("--")).collect();
    if std::env::args().any(|a| a == "--version") {
        println!("apiferry-native {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    println!("{SIGNATURE}");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1360.0, 860.0])
            .with_min_inner_size([900.0, 560.0])
            .with_title("Apiferry")
            .with_app_id("apiferry"),
        ..Default::default()
    };
    let out = eframe::run_native(
        "Apiferry",
        options,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, start, files)))),
    );
    local::remove_scratch();
    out
}
