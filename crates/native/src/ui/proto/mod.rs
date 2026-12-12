//! Screens for requests that aren't plain HTTP (see `crate::proto`): WebSocket, Socket.IO, MQTT
//! and Server-Sent Events share one layout ([`socket`]), gRPC has its own ([`grpc`]), and GraphQL
//! requests get a query editor with a schema explorer inside the usual request view ([`graphql`]).
//! This file holds what they share: the New menu, the title and URL rows, the split between the
//! request and its messages, and the message log with its detail and connection info.
pub mod graphql;
pub mod grpc;
pub mod socket;

use crate::proto::{self, Dir, DirFilter, Kind, Msg, Session, Status};
use crate::state::{State, Tab};
use crate::theme::{self, p};
use crate::ui;
use crate::widgets::{self, Lang, VarState};
use apiferry_core::resolve::Vars;
use eframe::egui::{self, pos2, vec2, Color32, CornerRadius, Rect, RichText, Sense, Stroke, Ui};

/// What the New menu can make.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewItem {
    Http,
    GraphQl,
    Proto(Kind),
}

/// The New menu's entries (inside a popup). Returns the one clicked.
pub fn new_menu(ui: &mut Ui) -> Option<NewItem> {
    let mut picked = None;
    let mut entry = |ui: &mut Ui, item: NewItem, icon: &str, title: &str, hint: &str| {
        if new_entry(ui, icon, title, hint) {
            picked = Some(item);
        }
    };
    entry(ui, NewItem::Http, "http", "HTTP", "Create a basic HTTP request");
    entry(ui, NewItem::GraphQl, "share", "GraphQL", "Write queries with the schema at hand");
    for k in Kind::ALL {
        entry(ui, NewItem::Proto(k), k.icon(), k.label(), k.hint());
    }
    picked
}

/// A two-line menu entry: icon, title and a short description. True when clicked.
fn new_entry(ui: &mut Ui, icon: &str, title: &str, hint: &str) -> bool {
    // a fixed width: a popup's room is the whole screen, which would make the menu huge
    let (rect, resp) = ui.allocate_exact_size(vec2(290.0, 40.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), p().border);
    }
    let ic = Rect::from_center_size(pos2(rect.min.x + 16.0, rect.center().y), vec2(16.0, 16.0));
    ui::icon_at(ui, icon, ic, p().accent);
    let x = rect.min.x + 34.0;
    ui.painter().text(
        pos2(x, rect.min.y + 12.0),
        egui::Align2::LEFT_CENTER,
        title,
        theme::body(13.0),
        p().text,
    );
    ui.painter().text(
        pos2(x, rect.min.y + 28.0),
        egui::Align2::LEFT_CENTER,
        hint,
        theme::body(11.5),
        p().text_weak,
    );
    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        ui.close();
        true
    } else {
        false
    }
}

/// Open a new, unsaved tab of that kind.
pub fn open_new(st: &mut State, item: NewItem) {
    let (name, req) = match item {
        NewItem::Http => return st.new_request_tab(),
        NewItem::GraphQl => ("Untitled GraphQL".to_string(), proto::new_graphql()),
        NewItem::Proto(k) => (format!("Untitled {}", k.label()), k.new_request()),
    };
    st.new_request_tab();
    let Some(key) = st.active else { return };
    if let Some(t) = st.tab_mut(key) {
        t.name = name;
        t.draft = req.clone();
        t.saved = req;
        t.section = crate::state::ReqSection::Body;
    }
    st.persist_tabs();
}

/// Does this module draw tab `key` (instead of the HTTP request and response)?
pub fn owns(st: &State, key: u64) -> bool {
    st.tab(key).is_some_and(|t| Kind::of(&t.draft.method).is_some())
}

/// Draw a WebSocket, Socket.IO, MQTT, Server-Sent Events or gRPC tab.
pub fn show(ui: &mut Ui, st: &mut State, key: u64) {
    match st.tab(key).and_then(|t| Kind::of(&t.draft.method)) {
        Some(Kind::Grpc) => grpc::show(ui, st, key),
        Some(k) => socket::show(ui, st, key, k),
        None => {}
    }
}

/// What the title row asked for.
#[derive(Default)]
pub struct TitleAct {
    pub save: bool,
    pub save_as: bool,
}

/// Breadcrumbs, the name, and Save with "Save As..." (as on HTTP requests).
pub fn title_row(ui: &mut Ui, t: &Tab, crumbs: &[String], kind_label: &str) -> TitleAct {
    let mut act = TitleAct::default();
    ui.horizontal(|ui| {
        ui.set_min_height(30.0);
        // Long names end in … so Save stays in the row (room kept for it and the labels after)
        let keep = if t.item_id.is_none() { 360.0 } else { 270.0 };
        let crumb_w = ((ui.available_width() - keep) * 0.25).clamp(60.0, 200.0);
        for c in crumbs {
            ui::label_max(ui, RichText::new(c).color(p().text_weak), crumb_w);
            ui.label(RichText::new("/").color(p().text_faint));
        }
        ui::label_max(ui, RichText::new(&t.name).color(p().text).strong(), ui.available_width() - keep);
        ui.label(RichText::new(kind_label).color(p().text_faint).small());
        if t.item_id.is_none() {
            ui.label(RichText::new("not saved yet").color(p().text_faint).small());
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let r = CornerRadius {
                ne: theme::RADIUS,
                se: theme::RADIUS,
                nw: 0,
                sw: 0,
            };
            let more = ui::chevron_button(ui, p().raised, p().text_weak, r, 28.0);
            egui::Popup::menu(&more).show(|ui| {
                if ui::menu_item(ui, "save", "Save As...") {
                    act.save_as = true;
                }
            });
            let label = if t.saving { "Saving..." } else { "Save" };
            let save = ui.add(
                egui::Button::new(RichText::new(label).color(p().text))
                    .fill(p().raised)
                    .stroke(Stroke::new(1.0, p().border))
                    .corner_radius(CornerRadius {
                        nw: theme::RADIUS,
                        sw: theme::RADIUS,
                        ne: 0,
                        se: 0,
                    })
                    .min_size(vec2(64.0, 28.0)),
            );
            if save.on_hover_text("Save (Ctrl+S)").clicked() {
                act.save = true;
            }
        });
    });
    act
}

/// Run the title row's actions.
pub fn title_actions(st: &mut State, key: u64, act: TitleAct) {
    if act.save {
        st.save(key, false);
    }
    if act.save_as {
        st.ask_save_as(key);
    }
}

/// `{{variable}}` lookups for editors.
pub fn var_state(vars: &Vars) -> impl Fn(&str) -> VarState + '_ {
    move |name: &str| match vars.peek(name) {
        Some(v) => VarState::Defined(v.to_string()),
        None if vars.has(name) => VarState::Defined("(made up at send time)".into()),
        None => VarState::Undefined,
    }
}

/// What the URL row asked for.
#[derive(Default)]
pub struct UrlAct {
    /// Connect, Disconnect, Cancel or Invoke (by status).
    pub primary: bool,
    pub url_changed: bool,
}

/// The kind badge, the URL (locked while connected) and the main button.
pub fn url_row(ui: &mut Ui, t: &mut Tab, kind: Kind, status: Status, vars: &Vars, extra: impl FnOnce(&mut Ui, &mut Tab)) -> UrlAct {
    let lookup = var_state(vars);
    let mut act = UrlAct::default();
    let label = match (kind, status) {
        (Kind::Grpc, Status::Closed) => "Invoke",
        (Kind::Grpc, _) => "Cancel",
        (_, Status::Closed) => "Connect",
        (_, Status::Connecting) => "Cancel",
        (_, Status::Open) => "Disconnect",
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let h = 34.0;
        let btn_w = 112.0;
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width() - btn_w - 8.0, h), Sense::hover());
        ui.painter().rect_filled(rect, CornerRadius::same(theme::RADIUS), p().surface);
        ui::outline(ui, rect, p().border);
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(vec2(8.0, 0.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        child.label(RichText::new(kind.method()).font(theme::mono(12.5)).strong().color(p().accent2));
        child.add_space(6.0);
        let x = child.cursor().min.x;
        child.painter().vline(x, rect.y_range().shrink(6.0), Stroke::new(1.0, p().border));
        child.add_space(8.0);
        let before = child.cursor().min.x;
        extra(&mut child, t);
        let extra_w = child.cursor().min.x - before;
        let mut url = t.draft.url.clone();
        let font = theme::mono(13.0);
        let plain = p().text;
        let mut layouter =
            |ui: &Ui, text: &dyn egui::TextBuffer, _w: f32| widgets::code::var_line_galley(ui, text.as_str(), Some(&lookup), plain, &font);
        let locked = status != Status::Closed;
        let edit = child.add_enabled(
            !locked,
            egui::TextEdit::singleline(&mut url)
                .id(egui::Id::unique(("proto-url", t.key)))
                .hint_text(kind.url_hint())
                .frame(egui::Frame::NONE)
                .desired_width((rect.width() - 80.0 - extra_w).max(80.0))
                .layouter(&mut layouter),
        );
        if edit.changed() {
            t.draft.params = apiferry_core::resolve::params_from_url(&url, &t.draft.params);
            t.draft.url = url;
            t.edited();
            act.url_changed = true;
        }
        // A one-line edit may give up the focus on the Enter that should connect.
        if (edit.has_focus() || edit.lost_focus()) && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.command) {
            act.primary = true;
        }
        ui.add_space(8.0);
        let b = if status == Status::Closed {
            ui::accent_button(ui, label, btn_w)
        } else {
            ui.add(
                egui::Button::new(RichText::new(label).color(p().text))
                    .fill(p().raised)
                    .stroke(Stroke::new(1.0, p().border_strong))
                    .min_size(vec2(btn_w, 30.0)),
            )
        };
        if b.on_hover_text(if kind == Kind::Grpc {
            "Invoke (Ctrl+Enter)"
        } else {
            "Ctrl+Enter connects, then sends the message"
        })
        .clicked()
        {
            act.primary = true;
        }
    });
    act
}

/// The main button's action.
pub fn primary(st: &mut State, key: u64) {
    match st.proto.status(key) {
        Status::Closed => proto::connect(st, key),
        _ => proto::disconnect(st, key),
    }
}

/// Split `rect` into a top and a bottom part at `frac` (0.2..0.8), with a draggable line.
/// Returns (top, bottom); `frac` changes while dragging, and `true` when a drag ended.
pub fn split(ui: &mut Ui, rect: Rect, frac: &mut f32, id: egui::Id) -> (Rect, Rect, bool) {
    let first = (rect.height() * frac.clamp(0.2, 0.8)).round();
    let top = Rect::from_min_max(rect.min, pos2(rect.max.x, rect.min.y + first - 6.0));
    let handle = Rect::from_min_max(
        pos2(rect.min.x, rect.min.y + first - 6.0),
        pos2(rect.max.x, rect.min.y + first + 6.0),
    );
    let bottom = Rect::from_min_max(pos2(rect.min.x, rect.min.y + first + 6.0), rect.max);
    let drag = ui
        .interact(handle, id, Sense::drag())
        .on_hover_cursor(egui::CursorIcon::ResizeVertical);
    let line = if drag.hovered() || drag.dragged() { p().accent } else { p().border };
    ui.painter().hline(handle.x_range(), handle.center().y, Stroke::new(1.0, line));
    if drag.dragged() {
        *frac = ((first + drag.drag_delta().y) / rect.height().max(1.0)).clamp(0.2, 0.8);
    }
    (top, bottom, drag.drag_stopped())
}

/// A small coloured dot and the connection's state in words.
pub fn status_line(ui: &mut Ui, status: Status, kind: Kind) {
    let (c, text) = match (status, kind) {
        (Status::Open, _) => (p().ok, "Connected"),
        (Status::Connecting, Kind::Grpc) => (p().warn, "Waiting for the answer…"),
        (Status::Connecting, _) => (p().warn, "Connecting…"),
        (Status::Closed, Kind::Grpc) => (p().text_faint, ""),
        (Status::Closed, _) => (p().text_faint, "Not connected"),
    };
    if text.is_empty() {
        return;
    }
    let (r, _) = ui.allocate_exact_size(vec2(10.0, 16.0), Sense::hover());
    ui.painter().circle_filled(r.center(), 4.0, c);
    ui.label(RichText::new(text).color(p().text_weak).small());
}

/// A pill-style switch between a few panes.
pub fn pane_tabs(ui: &mut Ui, sel: &mut usize, labels: &[&str]) {
    for (i, l) in labels.iter().enumerate() {
        let on = *sel == i;
        let b = egui::Button::new(RichText::new(*l).color(if on { p().text } else { p().text_weak }).small())
            .fill(if on { p().raised } else { Color32::TRANSPARENT })
            .stroke(Stroke::NONE);
        if ui.add(b).clicked() {
            *sel = i;
        }
    }
}

/// The message log: search, direction filter, Clear, then the list (newest first, only visible
/// rows are drawn) and the selected message in full.
pub fn message_log(ui: &mut Ui, s: &mut Session, key: u64, empty_hint: &str) {
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut s.view.filter)
                .id_salt(("log-search", key))
                .hint_text("Search messages")
                .desired_width(200.0),
        );
        egui::ComboBox::from_id_salt(("log-dirs", key))
            .selected_text(match s.view.dirs {
                DirFilter::All => "All messages",
                DirFilter::Sent => "Sent",
                DirFilter::Received => "Received",
            })
            .width(130.0)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut s.view.dirs, DirFilter::All, "All messages");
                ui.selectable_value(&mut s.view.dirs, DirFilter::Sent, "Sent");
                ui.selectable_value(&mut s.view.dirs, DirFilter::Received, "Received");
            });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui::button(ui, "Clear").on_hover_text("Clear the messages").clicked() {
                s.log.clear();
                s.view.selected = None;
                s.view.detail = None;
            }
            let shown = s.log.len();
            let mut note = format!("{shown} message{}", if shown == 1 { "" } else { "s" });
            if s.log.dropped > 0 {
                note.push_str(&format!(" (only the last {} are kept)", proto::log::MAX_MESSAGES));
            }
            ui.label(RichText::new(note).color(p().text_faint).small());
        });
    });
    ui.add_space(4.0);
    if s.log.is_empty() {
        ui.add_space(20.0);
        ui::empty_state(ui, "ws", "No messages yet", empty_hint, None);
        return;
    }
    let ids = s.view.found(&s.log);
    let selected = s.view.selected.filter(|id| s.log.get(*id).is_some());
    let full = ui.available_rect_before_wrap();
    let list_h = if selected.is_some() {
        (full.height() * 0.5).max(80.0)
    } else {
        full.height()
    };
    let list_rect = Rect::from_min_size(full.min, vec2(full.width(), list_h));
    let mut list_ui = ui.new_child(egui::UiBuilder::new().max_rect(list_rect).id_salt(("log-list", key)));
    let first_at = s.log.iter().next().map(|m| m.at_ms).unwrap_or(0);
    let start = if s.info.opened_at > 0 { s.info.opened_at } else { first_at };
    let mut clicked = None;
    if ids.is_empty() {
        list_ui.label(RichText::new("No messages match.").color(p().text_faint));
    }
    egui::ScrollArea::vertical()
        .id_salt(("log-scroll", key))
        .auto_shrink(false)
        .max_height(list_h)
        .show_rows(&mut list_ui, ROW_H, ids.len(), |ui, range| {
            for id in &ids[range] {
                if let Some(m) = s.log.get(*id) {
                    if message_row(ui, m, selected == Some(*id), start).clicked() {
                        clicked = Some(*id);
                    }
                }
            }
        });
    if let Some(id) = clicked {
        s.view.selected = if selected == Some(id) { None } else { Some(id) };
    }
    let Some(id) = s.view.selected else { return };
    let Some(m) = s.log.get(id) else { return };
    if s.view.detail.as_ref().map(|d| d.0) != Some(id) {
        s.view.detail = Some((id, m.body.full()));
    }
    let detail_rect = Rect::from_min_max(pos2(full.min.x, full.min.y + list_h + 6.0), full.max);
    let mut d = ui.new_child(egui::UiBuilder::new().max_rect(detail_rect).id_salt(("log-detail", key)));
    d.painter()
        .hline(detail_rect.x_range(), detail_rect.min.y - 3.0, Stroke::new(1.0, p().border));
    let text = s.view.detail.as_ref().map(|x| x.1.as_str()).unwrap_or("");
    let mut close = false;
    d.horizontal(|ui| {
        let what = match m.dir {
            Dir::Sent => "Sent",
            Dir::Received => "Received",
            Dir::Info => "Note",
            Dir::Error => "Error",
        };
        ui.label(RichText::new(what).color(p().text).strong());
        if !m.label.is_empty() {
            ui.label(RichText::new(&m.label).font(theme::mono(12.0)).color(p().accent2));
        }
        ui.label(
            RichText::new(format!("{} · {}", ui::human_size(m.body.len() as u64), utc_stamp(m.at_ms)))
                .color(p().text_weak)
                .small(),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui::icon_button(ui, "close", "Close").clicked() {
                close = true;
            }
            if ui::icon_button(ui, "copy", "Copy the message").clicked() {
                ui.ctx().copy_text(m.body.raw());
            }
        });
    });
    let lang = if proto::log::pretty(&m.body.raw()).is_some() {
        Lang::Json
    } else {
        Lang::Text
    };
    widgets::view_large(&mut d, ("log-view", key, id), text, lang);
    if close {
        s.view.selected = None;
    }
}

const ROW_H: f32 = 26.0;

/// One line of the log.
fn message_row(ui: &mut Ui, m: &Msg, selected: bool, start_ms: u64) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let painter = ui.painter();
    if selected {
        painter.rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), theme::alpha(p().accent, 0.12));
    } else if resp.hovered() {
        painter.rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), p().raised);
    }
    let cy = rect.center().y;
    dir_mark(painter, pos2(rect.min.x + 12.0, cy), m.dir);
    let mut x = rect.min.x + 26.0;
    if !m.label.is_empty() {
        let g = painter.layout_no_wrap(m.label.chars().take(40).collect(), theme::mono(11.5), p().accent2);
        let chip = Rect::from_min_size(pos2(x, cy - 9.0), vec2(g.size().x + 10.0, 18.0));
        painter.rect_filled(chip, CornerRadius::same(theme::RADIUS_SM), theme::alpha(p().accent2, 0.14));
        painter.galley(pos2(x + 5.0, cy - g.size().y / 2.0), g, p().accent2);
        x = chip.max.x + 8.0;
    }
    let right = format!("{}   {}", ui::human_size(m.body.len() as u64), since(m.at_ms, start_ms));
    let rg = painter.layout_no_wrap(right, theme::mono(11.0), p().text_faint);
    let rx = rect.max.x - rg.size().x - 8.0;
    painter.galley(pos2(rx, cy - rg.size().y / 2.0), rg, p().text_faint);
    let color = match m.dir {
        Dir::Error => p().err,
        Dir::Info => p().text_weak,
        _ => p().text,
    };
    let text_rect = Rect::from_min_max(pos2(x, rect.min.y), pos2(rx - 12.0, rect.max.y));
    let preview = if m.body.is_empty() {
        "(empty)".to_string()
    } else {
        m.body.preview(160)
    };
    painter
        .with_clip_rect(text_rect)
        .text(pos2(x, cy), egui::Align2::LEFT_CENTER, preview, theme::mono(12.0), color);
    resp.on_hover_text(utc_stamp(m.at_ms))
}

/// Up arrow (sent, cyan), down arrow (received, violet), a dot (note) or a ring (error).
fn dir_mark(painter: &egui::Painter, c: egui::Pos2, dir: Dir) {
    match dir {
        Dir::Sent | Dir::Received => {
            let (col, s) = if dir == Dir::Sent { (p().accent, -1.0) } else { (p().accent2, 1.0) };
            let stroke = Stroke::new(1.6, col);
            painter.line_segment([pos2(c.x, c.y - 5.0 * s), pos2(c.x, c.y + 5.0 * s)], stroke);
            painter.line_segment([pos2(c.x - 4.0, c.y + 1.0 * s), pos2(c.x, c.y + 5.0 * s)], stroke);
            painter.line_segment([pos2(c.x + 4.0, c.y + 1.0 * s), pos2(c.x, c.y + 5.0 * s)], stroke);
        }
        Dir::Info => {
            painter.circle_filled(c, 2.5, p().text_faint);
        }
        Dir::Error => {
            painter.circle_stroke(c, 5.0, Stroke::new(1.4, p().err));
            painter.line_segment([pos2(c.x, c.y - 2.5), pos2(c.x, c.y + 0.5)], Stroke::new(1.4, p().err));
            painter.circle_filled(pos2(c.x, c.y + 2.5), 0.8, p().err);
        }
    }
}

/// Time since the connection started: "+0.532 s", "+1:02.3".
pub fn since(at_ms: u64, start_ms: u64) -> String {
    let d = at_ms.saturating_sub(start_ms);
    if d < 60_000 {
        format!("+{}.{:03} s", d / 1000, d % 1000)
    } else {
        format!("+{}:{:02}.{}", d / 60_000, (d / 1000) % 60, (d % 1000) / 100)
    }
}

/// "2026-12-11 16:02:03.123 UTC" for unix ms.
pub fn utc_stamp(ms: u64) -> String {
    let secs = ms / 1000;
    let (h, m, s) = ((secs / 3600) % 24, (secs / 60) % 60, secs % 60);
    // days since 1970-01-01 to a civil date (Howard Hinnant's algorithm)
    let z = (secs / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year}-{month:02}-{day:02} {h:02}:{m:02}:{s:02}.{:03} UTC", ms % 1000)
}

/// "Connection info": address, state, times, counts and the handshake's headers.
pub fn connection_info(ui: &mut Ui, s: &Session, key: u64, kind: Kind) {
    let i = &s.info;
    egui::ScrollArea::vertical()
        .id_salt(("conn-info", key))
        .auto_shrink(false)
        .show(ui, |ui| {
            egui::Grid::new(("conn-grid", key))
                .num_columns(2)
                .spacing([24.0, 6.0])
                .show(ui, |ui| {
                    let mut row = |k: &str, v: String| {
                        ui.label(RichText::new(k).color(p().text_weak));
                        ui.label(RichText::new(v).font(theme::mono(12.5)).color(p().text));
                        ui.end_row();
                    };
                    row("Address", if i.url.is_empty() { "-".into() } else { i.url.clone() });
                    row(
                        "State",
                        match s.status {
                            Status::Open => "Connected",
                            Status::Connecting => "Connecting",
                            Status::Closed => "Not connected",
                        }
                        .into(),
                    );
                    if i.status > 0 && kind != Kind::Mqtt {
                        row("Handshake answer", i.status.to_string());
                    }
                    if i.opened_at > 0 {
                        row("Connected at", utc_stamp(i.opened_at));
                        let end = if s.status == Status::Open {
                            crate::state::now_ms()
                        } else {
                            i.closed_at.max(i.opened_at)
                        };
                        row("Connected for", since(end, i.opened_at).trim_start_matches('+').to_string());
                    }
                    row("Sent", format!("{} messages, {}", i.sent.0, ui::human_size(i.sent.1)));
                    row("Received", format!("{} messages, {}", i.received.0, ui::human_size(i.received.1)));
                });
            if !i.headers.is_empty() {
                ui.add_space(10.0);
                ui.label(
                    RichText::new(if kind == Kind::Mqtt { "Session" } else { "Handshake headers" })
                        .color(p().text)
                        .strong(),
                );
                header_grid(ui, ("conn-headers", key), &i.headers);
            }
        });
}

/// Name/value pairs as a two-column grid.
pub fn header_grid(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, pairs: &[(String, String)]) {
    egui::Grid::new(id)
        .num_columns(2)
        .spacing([24.0, 4.0])
        .striped(true)
        .show(ui, |ui| {
            for (k, v) in pairs {
                ui.label(RichText::new(k).font(theme::mono(12.0)).color(p().text_weak));
                ui.add(egui::Label::new(RichText::new(v).font(theme::mono(12.0)).color(p().text)).wrap());
                ui.end_row();
            }
        });
}

/// "Check SSL certificates": the app's setting, on or off. True when changed.
pub fn ssl_setting(ui: &mut Ui, key: u64, v: &mut Option<bool>) -> bool {
    let shown = match v {
        None => "Use app setting",
        Some(true) => "On",
        Some(false) => "Off",
    };
    let mut changed = false;
    ui.label(RichText::new("Check SSL certificates").color(p().text_weak));
    egui::ComboBox::from_id_salt(("proto-ssl", key))
        .selected_text(shown)
        .width(150.0)
        .show_ui(ui, |ui| {
            for (val, text) in [(None, "Use app setting"), (Some(true), "On"), (Some(false), "Off")] {
                if ui.selectable_label(*v == val, text).clicked() && *v != val {
                    *v = val;
                    changed = true;
                }
            }
        });
    ui.end_row();
    changed
}

/// A labelled one-line text field in a settings grid. True when changed.
pub fn grid_field(ui: &mut Ui, label: &str, hint: &str, value: &mut String, secret: bool) -> bool {
    ui.label(RichText::new(label).color(p().text_weak));
    let r = if secret {
        ui::secret_edit(ui, label, value, 320.0, hint, Some(theme::mono(12.5)))
    } else {
        ui.add(
            egui::TextEdit::singleline(value)
                .hint_text(hint)
                .desired_width(320.0)
                .font(theme::mono(12.5)),
        )
    };
    ui.end_row();
    r.changed()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_read_well() {
        assert_eq!(since(1_532, 1_000), "+0.532 s");
        assert_eq!(since(62_300, 0), "+1:02.3");
        assert_eq!(since(5, 10), "+0.000 s");
        assert_eq!(utc_stamp(0), "1970-01-01 00:00:00.000 UTC");
        assert_eq!(utc_stamp(1_700_000_000_123), "2023-11-14 22:13:20.123 UTC");
        assert_eq!(utc_stamp(951_782_400_000), "2000-02-29 00:00:00.000 UTC");
    }
}
