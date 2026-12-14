//! Settings (Ctrl+,), laid out like Postman's: pages on the left (General, Themes, Shortcuts,
//! Data, Certificates, Proxy, About) and the page on the right. Changes are kept at once.
//! The send settings take effect through `prefs::SendHook` on the next request.
use crate::persist::Settings;
use crate::prefs::{ClientCert, ProxyMode};
use crate::state::{Modal, State};
use crate::theme::{self, p, ThemeKind};
use crate::ui;
use crate::ui::filepick::{self, FilePick, Purpose};
use apiferry_core::{Collection, Environment, Item};
use eframe::egui::{self, RichText, Ui};
use serde_json::{json, Value};

/// A page of the dialog.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    General,
    Themes,
    Notifications,
    Shortcuts,
    Data,
    Certificates,
    Proxy,
    About,
}

const PAGES: [(Page, &str, &str); 8] = [
    (Page::General, "settings", "General"),
    (Page::Themes, "moon", "Themes"),
    (Page::Notifications, "bell", "Notifications"),
    (Page::Shortcuts, "lightning", "Shortcuts"),
    (Page::Data, "export", "Data"),
    (Page::Certificates, "lock", "Certificates"),
    (Page::Proxy, "globe", "Proxy"),
    (Page::About, "info", "About"),
];

/// Something chosen on a page that needs the whole state; done after drawing.
enum Act {
    ExportAll,
    Import,
    UnderTheHood,
}

/// Height of the page area: the same on every page, so the window doesn't jump or grow.
const PAGE_H: f32 = 440.0;

/// The dialog's body. Sets `close` when Done is clicked.
pub fn show(ui: &mut Ui, st: &mut State, close: &mut bool) {
    let mut act = None;
    let page = st.extras.settings_page;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Settings").size(16.0).strong().color(p().text));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui::icon_button(ui, "close", "Close").clicked() {
                *close = true;
            }
        });
    });
    ui.add_space(8.0);
    let before = st.settings.clone();
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(150.0);
            for (pg, icon, label) in PAGES {
                let on = page == pg;
                // Drawn by hand: a Button puts its text at its left edge, under the icon.
                let (rect, r) = ui.allocate_exact_size(egui::vec2(150.0, 28.0), egui::Sense::click());
                if on || r.hovered() {
                    ui.painter().rect_filled(
                        rect,
                        egui::CornerRadius::same(theme::RADIUS_SM),
                        if on { p().raised } else { p().border },
                    );
                }
                ui.painter().text(
                    egui::pos2(rect.min.x + 30.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    label,
                    theme::body(13.0),
                    if on { p().text } else { p().text_weak },
                );
                let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
                ui::icon_at(
                    ui,
                    icon,
                    egui::Rect::from_center_size(egui::pos2(r.rect.min.x + 14.0, r.rect.center().y), egui::vec2(13.0, 13.0)),
                    if on { p().accent } else { p().text_faint },
                );
                if r.clicked() {
                    st.extras.settings_page = pg;
                }
            }
        });
        // A fixed-height line: a plain separator in a row takes all the height there is, and in a
        // window that sizes itself to its content that made the window grow every frame, forever.
        ui.add_sized([9.0, PAGE_H], egui::Separator::default().vertical());
        ui.vertical(|ui| {
            ui.set_width(540.0);
            ui.set_height(PAGE_H);
            egui::ScrollArea::vertical()
                .id_salt("settings-page")
                .max_height(PAGE_H)
                .auto_shrink([false, false])
                .show(ui, |ui| match page {
                    Page::General => general(ui, &mut st.settings),
                    Page::Themes => themes(ui, &mut st.settings),
                    Page::Notifications => notifications(ui, &mut st.settings),
                    Page::Shortcuts => ui::modals::shortcuts_table(ui),
                    Page::Data => {
                        act = data(ui, st.collections.len(), st.envs.len());
                        git_backup(ui, &mut st.settings.git_backup, &st.backup.status());
                    }
                    Page::Certificates => certificates(ui, &mut st.settings),
                    Page::Proxy => proxy(ui, &mut st.settings),
                    Page::About => act = about(ui),
                });
        });
    });
    if st.settings != before {
        st.settings.save();
    }
    ui.add_space(8.0);
    ui::right_row(ui, |ui| {
        if ui::button(ui, "Done").clicked() {
            *close = true;
        }
    });
    match act {
        Some(Act::ExportAll) => export_all(st),
        Some(Act::Import) => ui::import::open(st),
        Some(Act::UnderTheHood) => st.modal = Some(Modal::UnderTheHood),
        None => {}
    }
}

fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(text).strong().color(p().text));
    ui.add_space(4.0);
}

/// A setting: its name and a hint on the left, the control on the right.
fn row(ui: &mut Ui, label: &str, hint: &str, add: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_width(330.0);
            ui.label(RichText::new(label).color(p().text));
            if !hint.is_empty() {
                ui.add(egui::Label::new(RichText::new(hint).color(p().text_faint).small()).wrap());
            }
        });
        add(ui);
    });
    ui.add_space(8.0);
}

fn toggle(ui: &mut Ui, label: &str, hint: &str, v: &mut bool) {
    row(ui, label, hint, |ui| {
        ui.checkbox(v, if *v { "On" } else { "Off" });
    });
}

fn general(ui: &mut Ui, s: &mut Settings) {
    heading(ui, "Request");
    row(ui, "Request timeout", "How long to wait for a response before giving up.", |ui| {
        ui.add(
            egui::DragValue::new(&mut s.timeout_ms)
                .range(1000..=3_600_000)
                .suffix(" ms")
                .speed(100),
        );
    });
    row(
        ui,
        "Largest response",
        "Bigger responses are refused, so a huge download can't fill memory.",
        |ui| {
            ui.add(egui::DragValue::new(&mut s.prefs.max_response_mb).range(1..=50).suffix(" MB"));
        },
    );
    let mut verify = !s.insecure;
    toggle(
        ui,
        "Check SSL certificates",
        "Stop when a server's certificate isn't valid. Turn off only for test servers.",
        &mut verify,
    );
    s.insecure = !verify;
    toggle(
        ui,
        "Follow redirects",
        "Go to the new address on 3xx answers (up to 10 times).",
        &mut s.follow_redirects,
    );
    toggle(
        ui,
        "Send no-cache header",
        "Add \"Cache-Control: no-cache\" so servers and proxies answer fresh.",
        &mut s.prefs.send_no_cache,
    );
    toggle(
        ui,
        "Send a request token header",
        "Add a random \"Apiferry-Token\" header to each request.",
        &mut s.prefs.send_token,
    );
    toggle(
        ui,
        "Trim keys and values in request body",
        "Remove spaces around form-data and x-www-form-urlencoded keys and values.",
        &mut s.prefs.trim_keys,
    );
    heading(ui, "Layout");
    toggle(
        ui,
        "Response beside the request",
        "Two panes side by side instead of one above the other (Ctrl+Alt+V).",
        &mut s.two_pane,
    );
    hosting(ui, &mut s.host);
    heading(ui, "App");
    toggle(
        ui,
        "Offer app updates",
        "Show an Update button when your team server runs a newer Apiferry. Nothing is checked in the background.",
        &mut s.prefs.update_offer,
    );
}

/// How new chat messages are announced (all on by default, like a chat app).
fn notifications(ui: &mut Ui, s: &mut Settings) {
    let n = &mut s.notify;
    heading(ui, "Chat messages");
    toggle(
        ui,
        "Play a sound",
        "A short sound when someone sends you a message, also while Apiferry is minimized. Not for the chat you are reading.",
        &mut n.sound,
    );
    row(ui, "Sound for", "Which messages make a sound and flash the taskbar.", |ui| {
        ui.add_enabled_ui(n.sound || n.flash, |ui| {
            ui.vertical(|ui| {
                ui.radio_value(&mut n.only_direct, false, "All messages");
                ui.radio_value(&mut n.only_direct, true, "DMs and @mentions");
                ui.add_space(4.0);
                if ui::button(ui, "Play a test sound").clicked() {
                    crate::notify::play(n.tone, n.volume);
                }
            });
        });
    });
    row(ui, "Sound", "Pick one to hear it.", |ui| {
        ui.add_enabled_ui(n.sound, |ui| {
            egui::ComboBox::from_id_salt("notify-tone")
                .selected_text(n.tone.name())
                .show_ui(ui, |ui| {
                    for t in crate::notify::Tone::ALL {
                        if ui.selectable_value(&mut n.tone, t, t.name()).clicked() {
                            crate::notify::play(t, n.volume);
                        }
                    }
                });
        });
    });
    row(ui, "Volume", "How loud the sound is.", |ui| {
        ui.add_enabled(n.sound, egui::Slider::new(&mut n.volume, 0..=100).suffix(" %"));
    });
    toggle(
        ui,
        "Show the unread count",
        "On the app icon in the Windows taskbar or the Linux dock (GNOME, KDE) and in the window title, such as \"(3) Apiferry\".",
        &mut n.badge,
    );
    toggle(
        ui,
        "Flash the taskbar",
        "When a message comes in while Apiferry is in the background.",
        &mut n.flash,
    );
}

/// Host a team on this PC: the port and whether it starts with the app (off by default).
fn hosting(ui: &mut Ui, h: &mut crate::host::HostCfg) {
    ui.add_space(12.0);
    heading(ui, "Host a team on this PC");
    ui.label(
        RichText::new("For offices without a server: this PC runs the team server and everyone on the network connects to it (workspace menu > Host a team on this PC). It works while this PC is on and Apiferry is open. The system may ask once to allow Apiferry on the network.")
            .color(p().text_weak),
    );
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Port").color(p().text_weak));
        ui.add(egui::DragValue::new(&mut h.port).range(1024..=65535).speed(1));
        ui.label(
            RichText::new("(takes effect the next time hosting starts)")
                .small()
                .color(p().text_faint),
        );
    });
    ui.checkbox(&mut h.auto, "Start hosting when Apiferry opens");
}

fn themes(ui: &mut Ui, s: &mut Settings) {
    heading(ui, "Theme");
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        for (k, icon) in [
            (ThemeKind::System, "monitor"),
            (ThemeKind::Light, "sun"),
            (ThemeKind::Dark, "moon"),
            (ThemeKind::Ferrous, "rust-gear"),
        ] {
            if theme_tile(ui, k, icon, s.theme == k) && s.theme != k {
                s.theme = k;
                theme::apply(ui.ctx(), k);
            }
        }
    });
    ui.add_space(6.0);
    ui.label(
        RichText::new("System follows your computer's light or dark setting. Ferrous is a rust-iron and steel look.")
            .color(p().text_faint)
            .small(),
    );
}

/// One theme choice: a small preview in that theme's own colours (System is half light, half
/// dark), its icon, and its name under it; the chosen one has an accent ring. True when clicked.
fn theme_tile(ui: &mut Ui, k: ThemeKind, icon: &str, on: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(76.0, 74.0), egui::Sense::click());
    let card = egui::Rect::from_min_size(rect.min, egui::vec2(76.0, 52.0));
    let painter = ui.painter();
    let r = egui::CornerRadius::same(10);
    let (look, other) = match k {
        ThemeKind::Light => (&theme::LIGHT, None),
        ThemeKind::Ferrous => (&theme::FERROUS, None),
        ThemeKind::System => (&theme::LIGHT, Some(&theme::DARK)),
        _ => (&theme::DARK, None),
    };
    painter.rect_filled(card, r, look.bg);
    if let Some(dark) = other {
        // the right half dark, split on a diagonal: a rounded card cut down the middle (so its
        // corners stay round), then the light triangle the diagonal leaves on the dark side
        let (top, bottom, mid) = (card.top(), card.bottom(), card.center().x);
        let right = egui::Rect::from_x_y_ranges(mid - 10.0..=card.right(), top..=bottom);
        painter
            .with_clip_rect(right.intersect(painter.clip_rect()))
            .rect_filled(card, r, dark.bg);
        let pts = vec![
            egui::pos2(mid - 10.0, top),
            egui::pos2(mid + 10.0, top),
            egui::pos2(mid - 10.0, bottom),
        ];
        painter.add(egui::Shape::convex_polygon(pts, look.bg, egui::Stroke::NONE));
        painter.rect_stroke(card, r, egui::Stroke::new(1.0, p().border), egui::StrokeKind::Inside);
    }
    // a hint of the app inside: a side bar and an accent line
    let side = egui::Rect::from_min_size(card.min + egui::vec2(6.0, 6.0), egui::vec2(10.0, 40.0));
    painter.rect_filled(side, egui::CornerRadius::same(3), look.panel);
    let line = egui::Rect::from_min_size(card.min + egui::vec2(20.0, 8.0), egui::vec2(22.0, 4.0));
    painter.rect_filled(line, egui::CornerRadius::same(2), look.accent);
    let icon_rect = egui::Rect::from_center_size(card.center() + egui::vec2(8.0, 6.0), egui::vec2(18.0, 18.0));
    let icon_color = other.map_or(look.text, |d| d.text);
    ui::icon_at(ui, icon, icon_rect, icon_color);
    let painter = ui.painter();
    let hover = resp.hovered();
    let ring = if on {
        egui::Stroke::new(2.0, p().accent)
    } else {
        egui::Stroke::new(1.0, if hover { p().border_strong } else { p().border })
    };
    painter.rect_stroke(
        card.expand(if on { 2.0 } else { 0.0 }),
        egui::CornerRadius::same(if on { 12 } else { 10 }),
        ring,
        egui::StrokeKind::Inside,
    );
    painter.text(
        egui::pos2(rect.center().x, rect.max.y - 9.0),
        egui::Align2::CENTER_CENTER,
        k.label(),
        theme::body(12.0),
        if on { p().text } else { p().text_weak },
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Settings → Data → Back up to Git (personal workspaces; off by default).
fn git_backup(ui: &mut Ui, g: &mut crate::gitbackup::GitBackup, status: &str) {
    ui.add_space(12.0);
    heading(ui, "Back up to Git");
    ui.label(
        RichText::new(
            "Keep a history of your personal workspaces in a Git folder: one readable file per collection and environment, committed a few seconds after you stop editing. Team workspaces are not included (the team server keeps their history).",
        )
        .color(p().text_weak),
    );
    ui.add_space(6.0);
    if !crate::gitbackup::git_found() {
        ui.label(RichText::new("Git isn't installed on this computer, so this is off.").color(p().warn));
        return;
    }
    ui.checkbox(&mut g.on, "Back up personal workspaces");
    if !g.on {
        return;
    }
    ui.horizontal(|ui| {
        ui.label(RichText::new("Folder").color(p().text_weak));
        ui.add(
            egui::TextEdit::singleline(&mut g.folder)
                .hint_text("~/apiferry-backup")
                .desired_width(380.0),
        );
    });
    ui.horizontal(|ui| {
        ui.label(RichText::new("Push to").color(p().text_weak));
        ui.add(
            egui::TextEdit::singleline(&mut g.remote)
                .hint_text("optional: git@github.com:you/apiferry-backup.git")
                .desired_width(368.0),
        );
    });
    ui.label(
        RichText::new(
            "Use a private repository. Pushing uses the Git sign-in already set up on this computer (an SSH key or a saved login).",
        )
        .small()
        .color(p().text_faint),
    );
    ui.checkbox(&mut g.secrets, "Include tokens, passwords and secret variables");
    if g.secrets {
        ui.label(
            RichText::new("Anyone who can read the folder or the repository can use them.")
                .small()
                .color(p().warn),
        );
    } else {
        ui.label(
            RichText::new("Left out: they are written empty, and {{variable}} references are kept.")
                .small()
                .color(p().text_faint),
        );
    }
    ui.label(
        RichText::new("To restore, Import a collection or environment file from the folder.")
            .small()
            .color(p().text_faint),
    );
    if !status.is_empty() {
        ui.label(RichText::new(status).small().color(p().text_weak));
    }
}

fn data(ui: &mut Ui, collections: usize, envs: usize) -> Option<Act> {
    let mut act = None;
    heading(ui, "Export data");
    ui.label(
        RichText::new(format!(
            "Save every collection ({collections}) and environment ({envs}) of this workspace in one file, in the Postman data format other tools can read."
        ))
        .color(p().text_weak),
    );
    ui.add_space(6.0);
    if ui::button(ui, "Export all data").clicked() {
        act = Some(Act::ExportAll);
    }
    ui.add_space(12.0);
    heading(ui, "Import data");
    ui.label(
        RichText::new(
            "Bring in collections and environments from a file, a link or pasted text: Postman, OpenAPI, Insomnia, HAR, cURL and more.",
        )
        .color(p().text_weak),
    );
    ui.add_space(6.0);
    if ui::button(ui, "Import...").clicked() {
        act = Some(Act::Import);
    }
    act
}

/// Read a PEM file for a certificate setting. Err: a message to show.
fn read_pem(path: &std::path::Path) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("Couldn't read the file: {e}"))?;
    if meta.len() > 1_000_000 {
        return Err("That file is too big to be a certificate.".into());
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("Couldn't read the file: {e}"))?;
    if !text.contains("-----BEGIN") {
        return Err("That file isn't a PEM certificate or key (it should contain -----BEGIN).".into());
    }
    Ok(text)
}

fn file_name(path: &std::path::Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// A "Select file" button that reads a PEM file into `pem` (and its name into `name`).
fn pem_picker(ui: &mut Ui, id: &str, pem: &mut String, name: &mut String) {
    let fid = egui::Id::unique(("settings-pem", id));
    let err_id = fid.with("err");
    if let Some(path) = filepick::take(ui.ctx(), fid) {
        match read_pem(&path) {
            Ok(t) => {
                *pem = t;
                *name = file_name(&path);
                ui.data_mut(|d| d.remove::<String>(err_id));
            }
            Err(e) => {
                ui.data_mut(|d| d.insert_temp(err_id, e));
            }
        }
    }
    ui.horizontal(|ui| {
        let label = if pem.is_empty() { "Select file" } else { "Replace" };
        if ui::button(ui, label).clicked() {
            filepick::open(
                ui.ctx(),
                FilePick::open_file(Purpose::Field(fid), "Select a PEM file", &["pem", "crt", "cer", "key"]),
            );
        }
        if !pem.is_empty() {
            ui.label(RichText::new(if name.is_empty() { "(set)" } else { name.as_str() }).color(p().text_weak));
        }
    });
    if let Some(e) = ui.data(|d| d.get_temp::<String>(err_id)) {
        ui.label(RichText::new(e).color(p().err).small());
    }
}

fn certificates(ui: &mut Ui, s: &mut Settings) {
    let pr = &mut s.prefs;
    heading(ui, "CA certificates");
    ui.label(
        RichText::new("Trust servers signed by your own certificate authority (a PEM file with one or more certificates).")
            .color(p().text_weak),
    );
    ui.add_space(4.0);
    ui.checkbox(&mut pr.ca_on, "Use these CA certificates");
    if pr.ca_on {
        pem_picker(ui, "ca", &mut pr.ca_pem, &mut pr.ca_file);
    }
    ui.add_space(12.0);
    heading(ui, "Client certificates");
    ui.label(RichText::new("Sent to servers that ask who you are (mutual TLS). One per host; the port is optional.").color(p().text_weak));
    ui.add_space(4.0);
    let mut remove = None;
    for (i, c) in pr.certs.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.label(RichText::new(&c.host).font(theme::mono(12.5)).color(p().text));
            ui.label(
                RichText::new(format!("{}  ·  {}", c.cert_file, c.key_file))
                    .color(p().text_faint)
                    .small(),
            );
            if ui::icon_button(ui, "trash", "Remove").clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        pr.certs.remove(i);
    }
    let id = egui::Id::unique("settings-new-cert");
    let mut c: ClientCert = ui.data_mut(|d| d.get_temp(id)).unwrap_or_default();
    egui::Frame::new()
        .stroke(egui::Stroke::new(1.0, p().border))
        .corner_radius(theme::RADIUS)
        .inner_margin(10)
        .show(ui, |ui| {
            ui.label(RichText::new("Add a certificate").color(p().text_weak).small());
            ui.add(
                egui::TextEdit::singleline(&mut c.host)
                    .hint_text("Host, for example api.example.test:8443")
                    .desired_width(320.0),
            );
            ui.horizontal(|ui| {
                ui.label(RichText::new("Certificate").color(p().text_weak));
                pem_picker(ui, "cert", &mut c.cert, &mut c.cert_file);
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new("Private key").color(p().text_weak));
                pem_picker(ui, "key", &mut c.key, &mut c.key_file);
            });
            let ready = !c.host.trim().is_empty() && !c.cert.is_empty() && !c.key.is_empty();
            if ui.add_enabled(ready, egui::Button::new("Add")).clicked() {
                c.host = c.host.trim().to_string();
                pr.certs.retain(|x| !x.host.eq_ignore_ascii_case(&c.host));
                pr.certs.push(std::mem::take(&mut c));
            }
        });
    if c == ClientCert::default() {
        ui.data_mut(|d| d.remove::<ClientCert>(id));
    } else {
        ui.data_mut(|d| {
            d.insert_temp(id, c);
        });
    }
}

fn proxy(ui: &mut Ui, s: &mut Settings) {
    let pr = &mut s.prefs;
    heading(ui, "Proxy");
    ui.label(RichText::new("Where HTTP requests go out. WebSocket, gRPC and MQTT connect directly.").color(p().text_weak));
    ui.add_space(6.0);
    ui.radio_value(
        &mut pr.proxy,
        ProxyMode::System,
        "Use the system proxy (HTTP_PROXY, HTTPS_PROXY, NO_PROXY)",
    );
    ui.radio_value(&mut pr.proxy, ProxyMode::Off, "No proxy");
    ui.radio_value(&mut pr.proxy, ProxyMode::Custom, "Use this proxy:");
    if pr.proxy != ProxyMode::Custom {
        return;
    }
    ui.add_space(6.0);
    egui::Grid::new("proxy-grid").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
        ui.label(RichText::new("Address").color(p().text_weak));
        ui.add(
            egui::TextEdit::singleline(&mut pr.proxy_url)
                .hint_text("http://proxy.example.test:3128")
                .desired_width(320.0),
        );
        ui.end_row();
        ui.label(RichText::new("Username").color(p().text_weak));
        ui.add(
            egui::TextEdit::singleline(&mut pr.proxy_user)
                .hint_text("optional")
                .desired_width(320.0),
        );
        ui.end_row();
        ui.label(RichText::new("Password").color(p().text_weak));
        ui::secret_edit(ui, "proxy-pass", &mut pr.proxy_pass, 320.0, "", None);
        ui.end_row();
        ui.label(RichText::new("Skip the proxy for").color(p().text_weak));
        ui.add(
            egui::TextEdit::singleline(&mut pr.no_proxy)
                .hint_text("localhost, 127.0.0.1, .corp.example.test")
                .desired_width(320.0),
        );
        ui.end_row();
    });
}

fn about(ui: &mut Ui) -> Option<Act> {
    let mut act = None;
    heading(ui, "Apiferry");
    egui::Grid::new("about-grid").num_columns(2).spacing([24.0, 6.0]).show(ui, |ui| {
        ui.label(RichText::new("Version").color(p().text_weak));
        ui.label(RichText::new(env!("CARGO_PKG_VERSION")).font(theme::mono(12.5)));
        ui.end_row();
        ui.label(RichText::new("Licence").color(p().text_weak));
        ui.label("MIT, free and open source");
        ui.end_row();
        ui.label(RichText::new("Built with").color(p().text_weak));
        ui.label("Rust, egui, tokio, reqwest, rustls, QuickJS");
        ui.end_row();
    });
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if ui::button(ui, "Under the hood").clicked() {
            act = Some(Act::UnderTheHood);
        }
        ui.hyperlink_to("Source code", "https://github.com/saikatnjm/apiferry");
        ui.label(RichText::new("·").color(p().text_faint));
        ui.hyperlink_to("Buy me a coffee", "https://buymeacoffee.com/njmsaikat");
    });
    act
}

/// Every collection and environment, in Postman's "Export data" format (`import_dump` reads it).
pub fn dump(collections: &[Collection], items: &[Item], envs: &[Environment]) -> Value {
    use apiferry_core::import::postman::{export_collection, export_environment};
    json!({
        "version": 1,
        "collections": collections.iter().map(|c| export_collection(c, items)).collect::<Vec<_>>(),
        "environments": envs.iter().map(export_environment).collect::<Vec<_>>(),
    })
}

fn export_all(st: &mut State) {
    let v = dump(&st.collections, &st.items, &st.envs);
    let name = format!(
        "{}.apiferry_data.json",
        st.workspace()
            .map(|w| crate::persist::safe(&w.name))
            .unwrap_or_else(|| "workspace".into())
    );
    match serde_json::to_string_pretty(&v) {
        Ok(text) => match crate::state::write_download(&name, text.as_bytes()) {
            Ok(path) => st.toast(format!("Exported to {path}")),
            Err(e) => st.error(format!("Couldn't save the file: {e}")),
        },
        Err(e) => st.error(format!("Couldn't export: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use apiferry_core::{ItemData, RequestData, KV};

    #[test]
    fn the_dump_imports_back() {
        let col = Collection {
            id: "c1".into(),
            workspace_id: "w".into(),
            name: "Shop".into(),
            description: String::new(),
            auth: apiferry_core::Auth::None,
            variables: vec![KV::new("base", "http://h.test")],
            pre_request_script: String::new(),
            test_script: String::new(),
            rev: 1,
            updated_by: String::new(),
            updated_at: 0,
        };
        let item = Item {
            id: "i1".into(),
            collection_id: "c1".into(),
            parent_id: None,
            name: "List".into(),
            sort: 1.0,
            data: ItemData::Request(RequestData {
                url: "{{base}}/items".into(),
                ..Default::default()
            }),
            rev: 1,
            updated_by: String::new(),
            updated_at: 0,
        };
        let env = Environment {
            id: "e1".into(),
            workspace_id: "w".into(),
            name: "Local".into(),
            variables: vec![KV::new("token", "t")],
            rev: 1,
            updated_by: String::new(),
            updated_at: 0,
        };
        let v = dump(&[col], &[item], &[env]);
        let r = apiferry_core::import::import_value(v, None).expect("imports");
        assert_eq!(r.collections.len(), 1);
        assert_eq!(r.collections[0].name, "Shop");
        assert_eq!(r.collections[0].request_count(), 1);
        assert_eq!(r.environments[0].name, "Local");
    }
}
