//! The footer: sidebar toggle, connection state, Console, and on the right the live proof of
//! what the app is made of ("Native Rust 74 MB · 0.1 s" beside the Rust gear, small, the full words in its tooltip, opening "Under the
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

/// A host on this computer or a private network (not reached through a tunnel).
fn private_host(host: &str) -> bool {
    let h = host.rsplit_once(':').map_or(host, |(h, _)| h);
    let o: Vec<u8> = h.split('.').filter_map(|x| x.parse().ok()).collect();
    h == "localhost"
        || h.ends_with(".local")
        || (o.len() == 4 && (o[0] == 10 || o[0] == 127 || (o[0] == 192 && o[1] == 168) || (o[0] == 172 && (16..32).contains(&o[1]))))
}

/// Draw the footer.
pub fn show(ui: &mut Ui, st: &mut State, mem: &mut MemProbe, started_s: Option<f32>) {
    ui.horizontal_centered(|ui| {
        if ui::icon_button(ui, "sidebar-toggle", "Show or hide the sidebar (Ctrl+\\)").clicked() {
            st.settings.sidebar_hidden = !st.settings.sidebar_hidden;
            st.settings.save();
        }
        // a dot, an icon and one word; the address and the details are in the tooltip
        let (dot, icon, text, tip): (_, &str, String, String) = match &st.conn {
            Conn::Local => (p().ok, "laptop", "This computer".into(), "Working alone: everything is saved on this computer.".into()),
            Conn::Scratch => (p().warn, "file", "Opened files".into(), "Opened files, not saved anywhere yet.".into()),
            Conn::Server(id) => {
                // the address in use: the office network's or the public one
                let base = st.net.base();
                let url = if base.is_empty() { st.servers.get(id).map(|s| s.url.clone()).unwrap_or_default() } else { base };
                let host = crate::state::host_of(&url);
                let lan = st.net.on_lan();
                let (icon, word) = if lan {
                    ("building", "Office")
                } else if private_host(&host) {
                    ("laptop", "Server")
                } else {
                    ("globe", "Tunnel")
                };
                if st.online && lan {
                    (p().ok, icon, word.into(), format!("Online · office network · {host}\nStraight to the server: nothing goes through the tunnel. Outside the office the app uses the public address by itself."))
                } else if st.online {
                    (p().ok, icon, word.into(), format!("Online · {host}"))
                } else {
                    (p().err, icon, "Offline".into(), format!("Reconnecting to {host}…"))
                }
            }
            Conn::None => (p().text_faint, "", String::new(), String::new()),
        };
        let offline = matches!(st.conn, Conn::Server(_)) && !st.online;
        let r = ui
            .horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let (r, _) = ui.allocate_exact_size(egui::vec2(8.0, 10.0), egui::Sense::hover());
                ui.painter().circle_filled(r.center(), 3.5, dot);
                if !icon.is_empty() {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                    ui::icon_at(ui, icon, r, p().text_weak);
                }
                ui.label(RichText::new(text).color(if offline { p().err } else { p().text_weak }).small());
            })
            .response;
        if !tip.is_empty() {
            r.on_hover_text(tip);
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
            // "⚙ Native Rust 69 MB · 1.0 s": the name in the accent colour, the numbers dimmer,
            // small and tight; the full wording is in the tooltip
            let mut nums = Vec::new();
            let mut tip = String::from("Native Rust app, no web engine");
            if let Some(mb) = mem.mb() {
                nums.push(format!("{mb} MB"));
                tip.push_str(&format!("\nMemory in use: {mb} MB"));
            }
            if let Some(s) = started_s {
                nums.push(format!("{s:.1} s"));
                tip.push_str(&format!("\nStarted in {s:.2} s"));
            }
            tip.push_str("\nClick: what's under the hood");
            let font = theme::mono(10.0);
            let mut job = egui::text::LayoutJob::default();
            let fmt = |color| egui::TextFormat { font_id: font.clone(), color, ..Default::default() };
            job.append("Native Rust", 0.0, fmt(p().accent));
            if !nums.is_empty() {
                job.append(&nums.join(" · "), 4.0, fmt(p().text_faint));
            }
            let r = ui.add(egui::Button::new(job).frame(false));
            if r.on_hover_text(tip).clicked() {
                st.modal = Some(Modal::UnderTheHood);
            }
            ui.spacing_mut().item_spacing.x = 2.0;
            let r = ui.allocate_exact_size(egui::vec2(11.0, 11.0), egui::Sense::hover()).0;
            ui::icon_at(ui, "rust-gear", r, p().accent);
            ui.spacing_mut().item_spacing.x = 8.0;
            ai_chip(ui, st);
        });
    });
}

/// "AI 1/3": your AI tools seen using your tokens, one dot each (green: seen in the last 5
/// minutes). Hover lists them; click opens Account at its AI tools.
fn ai_chip(ui: &mut Ui, st: &mut State) {
    if !matches!(st.conn, Conn::Server(_)) {
        return;
    }
    let pairs: Vec<(&str, &crate::team::Client)> = st
        .team
        .tokens
        .iter()
        .flat_map(|t| t.clients.iter().map(move |c| (t.name.as_str(), c)))
        .collect();
    if pairs.is_empty() {
        return;
    }
    let active = pairs.iter().filter(|x| x.1.active()).count();
    let font = egui::TextStyle::Small.resolve(ui.style());
    let text = format!("AI {active}/{}", pairs.len());
    let galley = ui.fonts_mut(|f| f.layout_no_wrap(text, font, p().text_weak));
    let dots = pairs.len().min(4);
    let dots_w = 8.0 + 6.0 * (dots - 1) as f32;
    let (rect, r) = ui.allocate_exact_size(egui::vec2(galley.size().x + dots_w + 18.0, 18.0), egui::Sense::click());
    let border = if active > 0 {
        p().accent.gamma_multiply(0.6)
    } else {
        p().border_strong
    };
    let paint = ui.painter();
    paint.rect_stroke(
        rect,
        egui::CornerRadius::same(9),
        egui::Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );
    for (i, (_, c)) in pairs.iter().take(dots).enumerate() {
        let at = egui::pos2(rect.left() + 8.0 + 4.0 + 6.0 * i as f32, rect.center().y);
        let color = if c.active() { p().ok } else { p().text_faint };
        paint.circle_filled(at, 4.0, color);
        paint.circle_stroke(at, 4.0, egui::Stroke::new(1.0, p().raised));
    }
    paint.galley(
        egui::pos2(rect.left() + 12.0 + dots_w, rect.center().y - galley.size().y / 2.0),
        galley,
        p().text_weak,
    );
    let r = r.on_hover_ui(|ui| {
        ui.set_min_width(240.0);
        ui.label(RichText::new("Your AI tools").strong().color(p().text));
        ui.label(
            RichText::new(format!("{active} active · {} total", pairs.len()))
                .color(p().text_faint)
                .small(),
        );
        ui.add_space(4.0);
        for (token, c) in &pairs {
            ui.horizontal(|ui| {
                ui::team::tool_dot(ui, c.active());
                ui.label(RichText::new(format!("{} · token {token}", c.label())).color(p().text_weak).small());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(crate::team::age_short(c.seen_ago)).color(p().text_faint).small());
                });
            });
        }
    });
    if r.clicked() {
        ui::team::run(st, ui::team::Act::Connect);
    }
}
