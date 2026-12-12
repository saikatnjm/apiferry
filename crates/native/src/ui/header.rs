//! The top bar: the Apiferry mark and the workspace switcher (workspaces, then where they live:
//! this computer or a team server), search across requests (Ctrl+K), settings and the account.
use crate::persist::LOCAL;
use crate::state::{host_of, Conn, Modal, State};
use crate::theme::{self, p, ThemeKind};
use crate::ui;
use apiferry_core::ItemData;
use eframe::egui::{self, pos2, vec2, Align2, CornerRadius, Rect, RichText, Sense, Ui};

enum Act {
    Workspace(String),
    Local,
    Server(String),
    AddServer,
    SignOut,
    Open(String),
    Modal(Modal),
    Theme(ThemeKind),
    Team(ui::team::Act),
}

/// Draw the bar.
pub fn show(ui: &mut Ui, st: &mut State) {
    let mut acts = vec![];
    ui.horizontal_centered(|ui| {
        ui.add_space(4.0);
        brand(ui);
        ui.add_space(10.0);
        workspace_switcher(ui, st, &mut acts);
        let search_w = (ui.available_width() * 0.42).clamp(220.0, 520.0);
        ui.add_space(((ui.available_width() - search_w) / 2.0 - 120.0).max(12.0));
        search(ui, st, search_w, &mut acts);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(6.0);
            account(ui, st, &mut acts);
            ui.add_space(4.0);
            settings_menu(ui, st, &mut acts);
            ui::team::bell(ui, st);
        });
    });
    for a in acts {
        match a {
            Act::Workspace(id) => st.switch_workspace(id),
            Act::Local => {
                if st.conn != Conn::Local {
                    st.start_local(false)
                }
            }
            Act::Server(id) => st.open_server(&id),
            Act::AddServer => st.add_server(),
            Act::SignOut => st.sign_out(),
            Act::Open(id) => {
                st.open_item(&id, false);
                if let Some(it) = st.item(&id).cloned() {
                    st.expand_to(&it);
                }
            }
            Act::Modal(m) => st.modal = Some(m),
            Act::Theme(k) => {
                st.settings.theme = k;
                st.settings.save();
                theme::apply(ui.ctx(), k);
            }
            Act::Team(a) => ui::team::run(st, a),
        }
    }
}

/// The Apiferry mark: a small cyan-to-violet tile with a ferry wave, and the name.
fn brand(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
    ui::paint_gradient(ui.painter(), rect, CornerRadius::same(6), false);
    ui::icon_at(ui, "ws", rect.shrink(5.0), p().on_accent);
    ui.label(RichText::new("Apiferry").strong().size(14.0).color(p().text));
}

fn where_label(st: &State) -> String {
    match &st.conn {
        Conn::Local => "This computer".into(),
        Conn::Scratch => "Opened files (not saved)".into(),
        Conn::Server(id) => st.servers.get(id).map(|s| host_of(&s.url)).unwrap_or_default(),
        Conn::None => String::new(),
    }
}

fn workspace_switcher(ui: &mut Ui, st: &State, acts: &mut Vec<Act>) {
    let name = st.workspace().map(|w| w.name.clone()).unwrap_or_else(|| "Workspace".into());
    let btn = ui.add(
        // a long name is cut short, so it can't push the search box and buttons out of the header
        egui::Button::new(RichText::new(format!("{}    ", ui::shorten(&name, 28))).color(p().text))
            .fill(egui::Color32::TRANSPARENT)
            .min_size(vec2(0.0, 28.0)),
    );
    let chev = egui::Rect::from_center_size(egui::pos2(btn.rect.max.x - 14.0, btn.rect.center().y), vec2(10.0, 10.0));
    ui::icon_at(ui, "chevron-down", chev, p().text_weak);
    egui::Popup::menu(&btn).width(300.0).show(|ui| {
        ui.set_min_width(280.0);
        let Some(me) = &st.me else { return };
        ui.label(RichText::new("Workspaces").color(p().text_faint).small());
        for w in &me.workspaces {
            let team = w
                .team_id
                .as_ref()
                .and_then(|t| me.teams.iter().find(|x| &x.id == t))
                .map(|t| t.name.as_str())
                .unwrap_or("Personal");
            let on = st.workspace_id.as_deref() == Some(w.id.as_str());
            let label = format!("{}{}", if on { "> " } else { "" }, w.name);
            if ui::menu_item(
                ui,
                if w.team_id.is_some() { "users" } else { "user" },
                &format!("{label}   ({team})"),
            ) {
                acts.push(Act::Workspace(w.id.clone()));
            }
        }
        if let Some(a) = ui::team::workspace_menu(ui, st) {
            acts.push(Act::Team(a));
        }
        ui.separator();
        ui.label(
            RichText::new(format!("Working on: {}", where_label(st)))
                .color(p().text_faint)
                .small(),
        );
        if st.conn != Conn::Local && ui::menu_item(ui, "laptop", "This computer") {
            acts.push(Act::Local);
        }
        for s in &st.servers.list {
            if Conn::Server(s.id.clone()) != st.conn && ui::menu_item(ui, "globe", &s.name) {
                acts.push(Act::Server(s.id.clone()));
            }
        }
        if ui::menu_item(ui, "plus", "Add a team server") {
            acts.push(Act::AddServer);
        }
    });
}

/// Search every request of the workspace by name or URL; Enter opens the first match.
fn search(ui: &mut Ui, st: &mut State, width: f32, acts: &mut Vec<Act>) {
    let id = egui::Id::unique("header-search");
    let mut q = ui.data_mut(|d| d.get_temp::<String>(id)).unwrap_or_default();
    let edit = ui.add(
        egui::TextEdit::singleline(&mut q)
            .hint_text("Search Apiferry   (Ctrl+K)")
            .desired_width(width)
            .margin(vec2(28.0, 5.0)),
    );
    ui::icon_at(
        ui,
        "search",
        Rect::from_center_size(pos2(edit.rect.min.x + 14.0, edit.rect.center().y), vec2(13.0, 13.0)),
        p().text_faint,
    );
    if std::mem::take(&mut st.focus_search) {
        edit.request_focus();
    }
    let needle = q.trim().to_lowercase();
    let mut hits: Vec<(&str, &str, &str)> = vec![];
    if !needle.is_empty() {
        for it in &st.items {
            if let ItemData::Request(r) = &it.data {
                if it.name.to_lowercase().contains(&needle) || r.url.to_lowercase().contains(&needle) {
                    hits.push((&it.id, &it.name, &r.method));
                    if hits.len() >= 12 {
                        break;
                    }
                }
            }
        }
    }
    let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    let mut picked = None;
    if enter {
        picked = hits.first().map(|h| h.0.to_string());
    }
    if !needle.is_empty() && (edit.has_focus() || edit.lost_focus()) {
        egui::Popup::from_response(&edit).open(true).width(width).show(|ui| {
            if hits.is_empty() {
                ui.label(RichText::new("No requests match").color(p().text_faint));
            }
            for (hid, name, method) in &hits {
                let (rect, r) = ui.allocate_exact_size(vec2(width - 16.0, 26.0), Sense::click());
                if r.hovered() {
                    ui.painter().rect_filled(rect, CornerRadius::same(4), p().border);
                }
                ui.painter().text(
                    pos2(rect.min.x + 6.0, rect.center().y),
                    Align2::LEFT_CENTER,
                    theme::method_short(method),
                    theme::mono(10.5),
                    theme::method_color(method),
                );
                ui.painter().text(
                    pos2(rect.min.x + 54.0, rect.center().y),
                    Align2::LEFT_CENTER,
                    *name,
                    theme::body(13.0),
                    p().text,
                );
                if r.clicked() {
                    picked = Some(hid.to_string());
                }
            }
        });
    }
    if let Some(p) = picked {
        acts.push(Act::Open(p));
        q.clear();
    }
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) && edit.has_focus() {
        q.clear();
    }
    ui.data_mut(|d| d.insert_temp(id, q));
}

fn settings_menu(ui: &mut Ui, st: &State, acts: &mut Vec<Act>) {
    let btn = ui::icon_button(ui, "settings", "Settings");
    egui::Popup::menu(&btn).show(|ui| {
        ui.set_min_width(220.0);
        if ui::menu_item(ui, "settings", "Settings") {
            acts.push(Act::Modal(Modal::Settings));
        }
        ui.label(RichText::new("Theme").color(p().text_faint).small());
        for k in [ThemeKind::Dark, ThemeKind::Light, ThemeKind::Ferrous] {
            let label = format!("{}{}", k.label(), if st.settings.theme == k { "  (in use)" } else { "" });
            if ui::menu_item(ui, if k == ThemeKind::Light { "sun" } else { "moon" }, &label) {
                acts.push(Act::Theme(k));
            }
        }
        ui.separator();
        if ui::menu_item(ui, "lightning", "Keyboard shortcuts") {
            acts.push(Act::Modal(Modal::Shortcuts));
        }
        if ui::menu_item(ui, "rust-gear", "Under the hood") {
            acts.push(Act::Modal(Modal::UnderTheHood));
        }
    });
}

fn account(ui: &mut Ui, st: &State, acts: &mut Vec<Act>) {
    let Some(me) = &st.me else { return };
    let initials: String = me
        .user
        .name
        .split_whitespace()
        .filter_map(|w| w.chars().next())
        .take(2)
        .collect::<String>()
        .to_uppercase();
    let (rect, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
    ui::paint_gradient(ui.painter(), rect, CornerRadius::same(14), resp.hovered());
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        if initials.is_empty() { "?" } else { &initials },
        theme::body(11.0),
        p().on_accent,
    );
    let resp = resp.on_hover_text(&me.user.name).on_hover_cursor(egui::CursorIcon::PointingHand);
    egui::Popup::menu(&resp).show(|ui| {
        ui.set_min_width(240.0);
        ui.label(RichText::new(&me.user.name).strong().color(p().text));
        if st.conn != Conn::Local && st.conn != Conn::Scratch {
            ui.label(RichText::new(&me.user.email).color(p().text_weak).small());
        }
        ui.label(RichText::new(where_label(st)).color(p().text_faint).small());
        ui.separator();
        if let Some(a) = ui::team::account_menu(ui, st) {
            acts.push(Act::Team(a));
        }
        if ui::menu_item(ui, "external-link", "Buy me a coffee") {
            ui.ctx().open_url(egui::OpenUrl::new_tab("https://buymeacoffee.com/njmsaikat"));
        }
        // a globe for moving to a server, not an X that reads as "close this menu"
        let (icon, text) = if st.servers.active == LOCAL || st.conn == Conn::Scratch {
            ("globe", "Switch to a team server")
        } else {
            ("export", "Sign out")
        };
        if ui::menu_item(ui, icon, text) {
            acts.push(Act::SignOut);
        }
    });
}
