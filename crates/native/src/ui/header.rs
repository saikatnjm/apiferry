//! The top bar: the Apiferry mark and the workspace switcher (workspaces, then where they live:
//! this computer or a team server), search across requests (Ctrl+K), settings and the account.
use crate::persist::LOCAL;
use crate::state::{host_of, Conn, Modal, State};
use crate::theme::{self, p};
use crate::ui;
use apiferry_core::ItemData;
use eframe::egui::{self, pos2, vec2, Align2, CornerRadius, Rect, RichText, Sense, Ui};

enum Act {
    Workspace(String),
    Local,
    Server(String),
    AddServer,
    Host,
    StopHost,
    SignOut,
    Open(String),
    Modal(Modal),
    Team(ui::team::Act),
}

/// Draw the bar.
pub fn show(ui: &mut Ui, st: &mut State) {
    let mut acts = vec![];
    crate::team::ensure_crew(st);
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
            settings_menu(ui, &mut acts);
            ui::team::bell(ui, st);
            if crate::icons::icon_button(ui, "refresh", "Refresh (F5)", false).clicked() {
                st.refresh();
            }
            update_button(ui, st);
            hosting_chip(ui, st, &mut acts);
            ui.add_space(4.0);
            crew(ui, st, &mut acts);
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
            Act::Host => crate::host::start(st, false),
            Act::StopHost => crate::host::stop(st),
            Act::SignOut => st.sign_out(),
            Act::Open(id) => {
                st.open_item(&id, false);
                if let Some(it) = st.item(&id).cloned() {
                    st.expand_to(&it);
                }
            }
            Act::Modal(m) => st.modal = Some(m),
            Act::Team(a) => ui::team::run(st, a),
        }
    }
}

/// The open workspace's team, as in Postman: the first people's pictures overlapping, "+N" for
/// the rest, and Invite for those who can add people. Both open the team's settings.
fn crew(ui: &mut Ui, st: &State, acts: &mut Vec<Act>) {
    let Some((tid, list)) = st.team.crew.as_ref().and_then(|(t, l)| Some((t, l.ready()?))) else {
        return;
    };
    if list.is_empty() {
        return;
    }
    let team_name = st
        .me
        .as_ref()
        .and_then(|m| m.teams.iter().find(|t| &t.id == tid))
        .map_or("this team", |t| t.name.as_str());
    let open = || Act::Team(ui::team::Act::TeamSettings(tid.clone()));
    let invite = || Act::Team(ui::team::Act::TeamInvite(tid.clone()));
    // right to left: Invite first, then the pictures to its left
    if crate::team::my_team_role(st, tid).is_some_and(|r| r.can_manage()) {
        if ui::accent_button(ui, "Invite", 64.0)
            .on_hover_text(format!("Add people to {team_name}"))
            .clicked()
        {
            acts.push(invite());
        }
        ui.add_space(6.0);
    }
    const SHOWN: usize = 3;
    let (r, step) = (11.0, 15.0);
    let shown = list.len().min(SHOWN);
    let more = list.len() - shown;
    let more_text = format!("+{more}");
    let more_w = if more > 0 { 8.0 + 7.0 * more_text.len() as f32 } else { 0.0 };
    let size = vec2(2.0 * r + step * (shown - 1) as f32 + more_w, 2.0 * r + 2.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let painter = ui.painter();
    for (i, m) in list.iter().take(shown).enumerate() {
        let at = pos2(rect.left() + r + step * i as f32, rect.center().y);
        painter.circle(at, r, person_color(&m.name), egui::Stroke::new(2.0, p().bg));
        let initials: String = m
            .name
            .split_whitespace()
            .filter_map(|w| w.chars().next())
            .take(2)
            .collect::<String>()
            .to_uppercase();
        painter.text(at, Align2::CENTER_CENTER, initials, theme::body(9.5), p().text);
    }
    if more > 0 {
        let at = pos2(rect.right() - more_w / 2.0 + 2.0, rect.center().y);
        painter.text(at, Align2::CENTER_CENTER, more_text, theme::body(11.5), p().text_weak);
    }
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_ui(|ui| {
        let n = list.len();
        ui.label(RichText::new(format!("{n} {} in {team_name}", if n == 1 { "person" } else { "people" })).strong());
        for m in list.iter().take(12) {
            ui.label(
                RichText::new(format!("{}  ·  {}", m.name, crate::team::role_label(m.role)))
                    .small()
                    .color(p().text_weak),
            );
        }
        if n > 12 {
            ui.label(RichText::new(format!("and {} more", n - 12)).small().color(p().text_faint));
        }
        ui.label(RichText::new("Click to see everyone").small().color(p().text_faint));
    });
    if resp.clicked() {
        acts.push(open());
    }
}

/// A steady colour per name (as in chat).
pub(crate) fn person_color(name: &str) -> egui::Color32 {
    theme::alpha(super::chat::name_color(name), 0.55)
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
    let qid = egui::Id::unique("ws-switcher-query");
    let shown = egui::Popup::menu(&btn)
        .width(SWITCHER_W)
        // typing in the search box must not close it; a pick closes it below
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_min_width(SWITCHER_W - 16.0);
            ui.set_max_width(SWITCHER_W - 16.0);
            let Some(me) = &st.me else { return };
            if let Some(id) = workspace_list(ui, st, me, qid) {
                acts.push(Act::Workspace(id));
                ui.close();
            }
            let before = acts.len();
            team_and_servers(ui, st, acts);
            if acts.len() > before {
                ui.close();
            }
        });
    if shown.is_none() {
        // closed: the next opening starts with an empty search
        ui.data_mut(|d| d.remove::<String>(qid));
    }
}

const SWITCHER_W: f32 = 320.0;

/// Postman's switcher: a search box, then Recent, Personal and one group per team, each a
/// compact row with a tick on the open workspace. Long lists scroll instead of filling the screen.
/// Returns the workspace picked (click, or Enter for the first match).
fn workspace_list(ui: &mut Ui, st: &State, me: &apiferry_core::Me, qid: egui::Id) -> Option<String> {
    let mut q = ui.data_mut(|d| d.get_temp::<String>(qid)).unwrap_or_default();
    let edit = ui.add(
        egui::TextEdit::singleline(&mut q)
            .hint_text("Search workspaces")
            .desired_width(f32::INFINITY)
            .margin(vec2(26.0, 4.0)),
    );
    ui::icon_at(
        ui,
        "search",
        Rect::from_center_size(pos2(edit.rect.min.x + 13.0, edit.rect.center().y), vec2(12.0, 12.0)),
        p().text_faint,
    );
    if ui.data_mut(|d| d.get_temp::<String>(qid)).is_none() {
        edit.request_focus(); // just opened: type to filter at once
    }
    let needle = q.trim().to_lowercase();
    ui.data_mut(|d| d.insert_temp(qid, q));

    let team_name = |w: &apiferry_core::WorkspaceInfo| {
        w.team_id
            .as_ref()
            .and_then(|t| me.teams.iter().find(|x| &x.id == t))
            .map(|t| t.name.as_str())
    };
    let hit = |w: &apiferry_core::WorkspaceInfo| {
        needle.is_empty() || w.name.to_lowercase().contains(&needle) || team_name(w).is_some_and(|t| t.to_lowercase().contains(&needle))
    };
    let by_name = |a: &&apiferry_core::WorkspaceInfo, b: &&apiferry_core::WorkspaceInfo| a.name.to_lowercase().cmp(&b.name.to_lowercase());

    // (group title, workspaces) in the order they are shown
    let mut groups: Vec<(String, Vec<&apiferry_core::WorkspaceInfo>)> = vec![];
    if needle.is_empty() {
        let recent: Vec<_> = st
            .settings
            .recent_workspaces
            .get(&st.conn.key())
            .into_iter()
            .flatten()
            .filter(|id| st.workspace_id.as_deref() != Some(id.as_str()))
            .filter_map(|id| me.workspaces.iter().find(|w| &w.id == id))
            .take(3)
            .collect();
        if !recent.is_empty() {
            groups.push(("Recent".into(), recent));
        }
    }
    let mut personal: Vec<_> = me.workspaces.iter().filter(|w| w.team_id.is_none() && hit(w)).collect();
    personal.sort_by(by_name);
    if !personal.is_empty() {
        groups.push(("Personal".into(), personal));
    }
    for t in &me.teams {
        let mut ws: Vec<_> = me
            .workspaces
            .iter()
            .filter(|w| w.team_id.as_deref() == Some(t.id.as_str()) && hit(w))
            .collect();
        ws.sort_by(by_name);
        if !ws.is_empty() {
            groups.push((t.name.clone(), ws));
        }
    }

    let mut picked = None;
    if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !needle.is_empty() {
        picked = groups.iter().flat_map(|g| g.1.iter()).next().map(|w| w.id.clone());
    }
    let max_h = (ui.ctx().content_rect().height() - 260.0).clamp(160.0, 380.0);
    egui::ScrollArea::vertical()
        .max_height(max_h)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            if groups.is_empty() {
                ui.add_space(6.0);
                ui.label(RichText::new("No workspaces match").color(p().text_faint));
                ui.add_space(6.0);
            }
            for (title, ws) in &groups {
                ui.add_space(4.0);
                ui.label(RichText::new(title.to_uppercase()).color(p().text_faint).size(10.5));
                for w in ws {
                    let on = st.workspace_id.as_deref() == Some(w.id.as_str());
                    let icon = if w.team_id.is_some() { "users" } else { "user" };
                    // under Recent, say where it lives; elsewhere the group title says it
                    let hint = (title == "Recent").then(|| team_name(w).unwrap_or("Personal"));
                    if workspace_row(ui, icon, &w.name, hint, on) && !on {
                        picked = Some(w.id.clone());
                    }
                }
            }
        });
    picked
}

/// One compact row: icon, name (cut short to fit), an optional faint hint, a tick when open.
fn workspace_row(ui: &mut Ui, icon: &str, name: &str, hint: Option<&str>, on: bool) -> bool {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 24.0), Sense::click());
    if on {
        ui.painter().rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), p().selection);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), p().border);
    }
    ui::icon_at(
        ui,
        icon,
        Rect::from_center_size(pos2(rect.min.x + 13.0, rect.center().y), vec2(13.0, 13.0)),
        if on { p().accent } else { p().text_weak },
    );
    let max_chars = if hint.is_some() { 26 } else { 36 };
    let name_g = ui
        .painter()
        .layout_no_wrap(ui::shorten(name, max_chars), theme::body(13.0), p().text);
    let name_w = name_g.size().x;
    ui.painter()
        .galley(pos2(rect.min.x + 28.0, rect.center().y - name_g.size().y / 2.0), name_g, p().text);
    if let Some(h) = hint {
        ui.painter().text(
            pos2(rect.min.x + 28.0 + name_w + 8.0, rect.center().y),
            Align2::LEFT_CENTER,
            ui::shorten(h, 14),
            theme::body(11.5),
            p().text_faint,
        );
    }
    if on {
        ui::icon_at(
            ui,
            "check",
            Rect::from_center_size(pos2(rect.max.x - 12.0, rect.center().y), vec2(13.0, 13.0)),
            p().accent,
        );
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(name).clicked()
}

/// Below the list: new workspace / team, workspace settings, teams, then where you are working.
fn team_and_servers(ui: &mut Ui, st: &State, acts: &mut Vec<Act>) {
    {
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
        if st.hosting.is_none() && ui::menu_item(ui, "users", "Host a team on this PC") {
            acts.push(Act::Host);
        }
    }
}

/// While this PC hosts a team: a small "Hosting" chip with the address to share, so it is never
/// forgotten (teammates lose the connection when this app closes).
fn hosting_chip(ui: &mut Ui, st: &State, acts: &mut Vec<Act>) {
    let Some(addr) = crate::host::team_address(st) else { return };
    let r = ui.add(
        egui::Button::new(RichText::new("Hosting").small().color(p().accent))
            .fill(theme::alpha(p().accent, 0.12))
            .corner_radius(10),
    );
    let r = r.on_hover_text(format!(
        "This PC hosts your team at {addr}. It works while this PC is on and Apiferry is open."
    ));
    egui::Popup::menu(&r).show(|ui| {
        ui.set_min_width(260.0);
        ui.label(RichText::new("Your team connects to").color(p().text_weak).small());
        ui.label(RichText::new(&addr).font(theme::mono(13.0)).color(p().text));
        if ui::menu_item(ui, "copy", "Copy address") {
            ui.ctx().copy_text(addr.clone());
        }
        ui.label(
            RichText::new("Works while this PC is on and Apiferry is open. Invite people from the team's Members & invites.")
                .small()
                .color(p().text_faint),
        );
        ui.separator();
        if ui::menu_item(ui, "trash", "Stop hosting") {
            acts.push(Act::StopHost);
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

fn settings_menu(ui: &mut Ui, acts: &mut Vec<Act>) {
    let btn = ui::icon_button(ui, "settings", "Settings");
    egui::Popup::menu(&btn).show(|ui| {
        ui.set_min_width(220.0);
        if ui::menu_item(ui, "settings", "Settings") {
            acts.push(Act::Modal(Modal::Settings));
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
        if ui::menu_item_tint(ui, "star", "Star on GitHub", p().warn) {
            ui.ctx().open_url(egui::OpenUrl::new_tab(ui::STAR_URL));
        }
        if ui::menu_item(ui, "coffee", "Buy me a coffee") {
            ui.ctx().open_url(egui::OpenUrl::new_tab(ui::COFFEE_URL));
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

/// "Update to x.y.z" when the team server is newer; "Restart to update" once installed.
fn update_button(ui: &mut Ui, st: &mut State) {
    use crate::update::Update;
    match st.update.clone() {
        Update::None => {}
        Update::Available(v) => {
            let b = ui::accent_button(ui, &format!("Update to {v}"), 0.0)
                .on_hover_text("Your team server runs a newer Apiferry. Installs it in the background: your tabs and data stay.");
            if b.clicked() {
                crate::update::start(st, ui.ctx());
            }
        }
        Update::Running(v) => {
            ui.spinner();
            ui.label(RichText::new(format!("Updating to {v}…")).color(p().text_weak).small());
        }
        Update::Done(_) => {
            if ui::accent_button(ui, "Restart to update", 0.0).clicked() {
                crate::update::restart(st, ui.ctx());
            }
        }
    }
}
