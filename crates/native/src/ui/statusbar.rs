//! The footer: sidebar toggle, connection state, Console, and on the right the live proof of
//! what the app is made of ("Native Rust · 74 MB · started in 0.10 s", opening "Under the
//! hood") plus the two-pane toggle. (The Console panel is in `console.rs`.)
use crate::state::{Conn, Modal, State};
use crate::theme::{self, p};
use crate::ui;
use eframe::egui::{self, RichText, Ui};
use std::time::{Duration, Instant};

/// This process's memory (PSS: its fair share of shared pages), read only on frames that are
/// drawn anyway, at most every 2 seconds. Linux only; elsewhere nothing is shown.
#[derive(Default)]
pub struct MemProbe {
    last: Option<Instant>,
    mb: Option<u64>,
}

impl MemProbe {
    /// Memory in MB, refreshed when the last reading is older than 2 s.
    pub fn mb(&mut self) -> Option<u64> {
        if self.last.is_none_or(|t| t.elapsed() > Duration::from_secs(2)) {
            self.last = Some(Instant::now());
            self.mb = read_pss_kb().map(|kb| (kb + 512) / 1024);
        }
        self.mb
    }
}

/// Pss from /proc/self/smaps_rollup, in kB.
pub fn read_pss_kb() -> Option<u64> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let text = std::fs::read_to_string("/proc/self/smaps_rollup").ok()?;
    let line = text.lines().find(|l| l.starts_with("Pss:"))?;
    line.split_whitespace().nth(1)?.parse().ok()
}

/// Draw the footer.
pub fn show(ui: &mut Ui, st: &mut State, mem: &mut MemProbe, started_s: Option<f32>) {
    ui.horizontal_centered(|ui| {
        if ui::icon_button(ui, "sidebar-toggle", "Show or hide the sidebar (Ctrl+\\)").clicked() {
            st.settings.sidebar_hidden = !st.settings.sidebar_hidden;
            st.settings.save();
        }
        let mut tip = None;
        let (dot, text) = match &st.conn {
            Conn::Local => (p().ok, "This computer".to_string()),
            Conn::Scratch => (p().warn, "Opened files (not saved)".to_string()),
            Conn::Server(id) => {
                // the address in use: the office network's or the public one
                let base = st.net.base();
                let url = if base.is_empty() { st.servers.get(id).map(|s| s.url.clone()).unwrap_or_default() } else { base };
                let host = crate::state::host_of(&url);
                if st.online && st.net.on_lan() {
                    tip = Some("Straight to the server over the office network: nothing goes through the tunnel. Outside the office the app uses the public address by itself.");
                    (p().ok, format!("Online · office network · {host}"))
                } else if st.online {
                    (p().ok, format!("Online · {host}"))
                } else {
                    (p().warn, format!("Reconnecting to {host}…"))
                }
            }
            Conn::None => (p().text_faint, String::new()),
        };
        let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
        ui.painter().circle_filled(r.center(), 3.5, dot);
        let label = ui.label(RichText::new(text).color(p().text_weak).small());
        if let Some(t) = tip {
            label.on_hover_text(t);
        }
        ui.add_space(8.0);
        let busy = st.tabs.iter().any(|t| t.sending);
        let state = if busy {
            "Sending…"
        } else if st.loading {
            "Loading…"
        } else {
            "Ready"
        };
        ui.label(RichText::new(state).color(p().text_faint).small());
        ui.add_space(8.0);
        if ui
            .add(
                egui::Button::new(
                    RichText::new("Console")
                        .color(if st.console_open { p().accent } else { p().text_weak })
                        .small(),
                )
                .frame(false),
            )
            .on_hover_text("Ctrl+Alt+C")
            .clicked()
        {
            st.console_open = !st.console_open;
        }
        // Postman's bottom bar: Find and replace, Vault, Trash
        let link = |ui: &mut Ui, text: &str, tip: &str| {
            ui.add(egui::Button::new(RichText::new(text).color(p().text_weak).small()).frame(false))
                .on_hover_text(tip)
                .clicked()
        };
        if link(
            ui,
            "Find and replace",
            "Search the workspace's requests and environments, and replace",
        ) {
            ui::find_replace::open(st);
        }
        if link(ui, "Vault", "Secrets kept only on this computer: use them as {{vault:name}}") {
            ui::vault::open(st);
        }
        if link(ui, "Trash", "Deleted collections, requests and environments: restore them") {
            ui::trash::open(st);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let icon = if st.settings.two_pane {
                "split-horizontal"
            } else {
                "split-vertical"
            };
            if ui::icon_button(ui, icon, "Response beside or below the request (Ctrl+Alt+V)").clicked() {
                st.settings.two_pane = !st.settings.two_pane;
                st.settings.save();
            }
            ui.add_space(6.0);
            let mut proof = String::from("Native Rust");
            if let Some(mb) = mem.mb() {
                proof.push_str(&format!(" · {mb} MB"));
            }
            if let Some(s) = started_s {
                proof.push_str(&format!(" · started in {s:.2} s"));
            }
            let r = ui.add(egui::Button::new(RichText::new(proof).font(theme::mono(11.0)).color(p().text_weak)).frame(false));
            if r.on_hover_text("What's under the hood").clicked() {
                st.modal = Some(Modal::UnderTheHood);
            }
            let r = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover()).0;
            ui::icon_at(ui, "rust-gear", r, p().accent);
        });
    });
}
