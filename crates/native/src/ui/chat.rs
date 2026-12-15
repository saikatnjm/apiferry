//! The Chat view: a rail entry with the unread count, the channel and direct message list in
//! the sidebar, and the conversation in the work area (day separators, messages grouped by
//! author, `@mentions` highlighted, request cards that open with a click, Enter to send).
//! Only the messages on screen are laid out; the rest keep their measured height.
mod list;

use crate::chat::{self, View};
use crate::state::State;
use crate::team;
use crate::theme::{self, p};
use crate::ui;
use crate::ui::team::badge;
use apiferry_core::{ChatCard, ChatMessage};
use eframe::egui::text::{CCursor, CCursorRange, LayoutJob, TextFormat};
use eframe::egui::{self, pos2, vec2, Align, Align2, CornerRadius, Key, Rect, RichText, Sense, Stroke, Ui, UiBuilder};
use std::time::{Duration, Instant};

/// Messages of one person within this many seconds read as one group.
const GROUP_S: i64 = 300;

/// What was clicked; done after drawing.
enum Do {
    Select(String),
    Dm(String),
    Create(String),
    Rename(String, String),
    Archive(String),
    Send,
    SaveEdit,
    Delete(i64),
    Older,
    Newest,
    Open(ChatCard),
    Attach(std::path::PathBuf),
    /// "Create snippet" with this text, for the open channel (its id and name).
    NewSnippet(String, String, String),
    FetchSnippet(String),
    OpenSnippet(String),
    Search,
    /// Show this message of this channel.
    Jump(String, i64),
    Pin(i64, bool),
}

/// The rail entry under the others, with the unread count (a team workspace only).
pub fn rail(ui: &mut Ui, st: &mut State) {
    chat::workspace_changed(st);
    if st.team.left.is_some() {
        st.chat.open = false;
    }
    if !chat::shown(st) {
        st.chat.open = false;
        return;
    }
    chat::ensure_unread(st);
    let on = st.chat.open;
    ui.vertical_centered(|ui| {
        let (rect, resp) = ui.allocate_exact_size(vec2(theme::RAIL_W - 6.0, 50.0), Sense::click());
        if on || resp.hovered() {
            ui.painter().rect_filled(
                rect.shrink2(vec2(4.0, 2.0)),
                CornerRadius::same(theme::RADIUS),
                if on { p().raised } else { p().surface },
            );
        }
        if on {
            ui.painter().rect_filled(
                Rect::from_min_size(pos2(rect.min.x, rect.min.y + 12.0), vec2(2.0, 26.0)),
                1.0,
                p().accent,
            );
        }
        let color = if on { p().accent } else { p().text_weak };
        let icon = Rect::from_center_size(pos2(rect.center().x, rect.min.y + 18.0), vec2(18.0, 18.0));
        ui::icon_at(ui, "comment", icon, color);
        ui.painter().text(
            pos2(rect.center().x, rect.min.y + 38.0),
            Align2::CENTER_CENTER,
            "Chat",
            theme::body(9.5),
            color,
        );
        // here: this workspace's chats; in a personal workspace: all of them
        let [n, m] = if chat::available(st) {
            chat::unread_here(st)
        } else {
            let teams = st.me.as_ref().map(|m| m.workspaces.iter().filter(|w| !w.personal()));
            teams
                .into_iter()
                .flatten()
                .filter_map(|w| st.chat.unread.get(&w.id))
                .fold([0, 0], |a, u| [a[0] + u[0], a[1] + u[1]])
        };
        if n > 0 {
            badge(ui, icon.right_top() + vec2(4.0, 0.0), n);
        }
        let tip = match (n, m) {
            (0, _) => "Chat with your team".to_string(),
            (n, 0) => format!("Chat: {n} unread"),
            (n, m) => format!("Chat: {n} unread, {m} mention you"),
        };
        if resp.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            chat::toggle(st);
        }
    });
}

/// Chat in a personal workspace: each team workspace, with its unread count, to switch to.
fn pick_workspace(ui: &mut Ui, st: &mut State) {
    heading(ui, "Chats", None, || {});
    ui.label(
        RichText::new("Chat happens in team workspaces. Pick one:")
            .color(p().text_weak)
            .small(),
    );
    ui.add_space(6.0);
    let list: Vec<(String, String)> = st
        .me
        .as_ref()
        .map(|m| {
            m.workspaces
                .iter()
                .filter(|w| !w.personal())
                .map(|w| (w.id.clone(), w.name.clone()))
                .collect()
        })
        .unwrap_or_default();
    let mut go = None;
    for (id, name) in &list {
        let [n, _] = st.chat.unread.get(id).copied().unwrap_or_default();
        let w = ui.available_width();
        let (rect, resp) = ui.allocate_exact_size(vec2(w, 34.0), Sense::click());
        if resp.hovered() {
            ui.painter().rect_filled(rect, CornerRadius::same(theme::RADIUS), p().surface);
        }
        ui::icon_at(
            ui,
            "users",
            Rect::from_center_size(pos2(rect.min.x + 16.0, rect.center().y), vec2(14.0, 14.0)),
            p().text_weak,
        );
        ui.painter().text(
            pos2(rect.min.x + 32.0, rect.center().y),
            Align2::LEFT_CENTER,
            name,
            theme::body(13.0),
            p().text,
        );
        if n > 0 {
            badge(ui, pos2(rect.max.x - 20.0, rect.center().y - 8.0), n);
        }
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            go = Some(id.clone());
        }
    }
    if let Some(id) = go {
        st.switch_workspace(id);
        st.chat.open = true;
    }
}

/// One line of the chat list: a channel or a person (with or without a conversation yet).
struct Entry {
    /// The channel to open; None: a person with no direct message yet.
    channel: Option<String>,
    person: Option<String>,
    title: String,
    preview: String,
    at: i64,
    unread: i64,
    mentions: i64,
    /// A team channel (rename / archive menu).
    named: bool,
}

/// The chat list in the sidebar, newest conversation first (like a phone's messenger): channels
/// and people together, each with its last message, time and unread count. False when Chat isn't
/// open (the sidebar draws its own).
pub fn left_panel(ui: &mut Ui, st: &mut State) -> bool {
    if !st.chat.open {
        return false;
    }
    if !chat::available(st) {
        pick_workspace(ui, st);
        return true;
    }
    chat::sync(st);
    let me = team::my_id(st);
    let can_edit = st.can_edit();
    let Some(mut v) = st.chat.view.take() else { return true };
    let mut todo = vec![];
    heading(ui, "Chats", can_edit.then_some("New channel"), || {
        v.new_channel = Some(String::new());
        v.rename = None;
    });
    ui.add(
        egui::TextEdit::singleline(&mut v.search)
            .hint_text("Search chats")
            .desired_width(f32::INFINITY),
    );
    ui.add_space(6.0);
    if !ui::team::loaded(ui, &v.channels) {
        st.chat.view = Some(v);
        return true;
    }
    // a new or renamed channel's name, above the list
    if v.new_channel.is_some() {
        name_box(ui, &mut v, &mut todo);
        ui.add_space(4.0);
    }
    list::draw(ui, &mut v, &me, can_edit, &mut todo);
    st.chat.view = Some(v);
    run(st, todo);
    true
}

/// A round picture: a person's initials, or `#` for a channel.
fn round(painter: &egui::Painter, at: egui::Pos2, r: f32, name: &str, channel: bool) {
    let (fill, text) = if channel {
        (theme::alpha(p().accent, 0.22), "#".to_string())
    } else {
        (theme::alpha(name_color(name), 0.30), initials(name))
    };
    painter.circle_filled(at, r, fill);
    painter.text(at, Align2::CENTER_CENTER, text, theme::body(r * 0.8), p().text);
}

/// A steady color per name (the sender's name in channels, avatars).
pub(crate) fn name_color(name: &str) -> egui::Color32 {
    let h = name.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b)));
    let pal = p();
    [pal.accent, pal.accent2, pal.ok, pal.warn, pal.post, pal.put, pal.patch, pal.get][h as usize % 8]
}

/// A chat list row: picture, name and time, last message and unread count.
fn chat_row(ui: &mut Ui, e: &Entry, on: bool, now: i64) -> egui::Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 58.0), Sense::click());
    let painter = ui.painter();
    if on || resp.hovered() {
        painter.rect_filled(rect, CornerRadius::same(theme::RADIUS), if on { p().raised } else { p().surface });
    }
    let name = e.title.trim_start_matches("# ");
    round(painter, pos2(rect.min.x + 26.0, rect.center().y), 19.0, name, e.person.is_none());
    let x = rect.min.x + 54.0;
    let right = rect.max.x - 10.0;
    let unread = e.unread > 0;
    // first line: name, time
    let time = if e.at > 0 {
        crate::localtime::short(e.at, now)
    } else {
        String::new()
    };
    let time_g = painter.layout_no_wrap(time, theme::body(11.0), if unread { p().accent } else { p().text_faint });
    let tw = time_g.size().x;
    painter.galley(pos2(right - tw, rect.min.y + 12.0), time_g, p().text_faint);
    let title_font = if unread { theme::body(13.5) } else { theme::body(13.0) };
    painter
        .with_clip_rect(Rect::from_min_max(pos2(x, rect.min.y), pos2(right - tw - 8.0, rect.max.y)))
        .text(
            pos2(x, rect.min.y + 18.0),
            Align2::LEFT_CENTER,
            &e.title,
            title_font,
            if unread || on { p().text } else { p().text_weak },
        );
    // second line: last message, unread count
    let badge_w = if unread { 30.0 } else { 0.0 };
    let preview = if e.preview.is_empty() {
        if e.channel.is_some() {
            "No messages yet".to_string()
        } else {
            "Say hello".to_string()
        }
    } else {
        e.preview.clone()
    };
    painter
        .with_clip_rect(Rect::from_min_max(pos2(x, rect.min.y), pos2(right - badge_w, rect.max.y)))
        .text(
            pos2(x, rect.min.y + 39.0),
            Align2::LEFT_CENTER,
            preview,
            theme::body(12.0),
            if unread { p().text_weak } else { p().text_faint },
        );
    if unread {
        let at = pos2(right - 10.0, rect.min.y + 39.0);
        if e.mentions > 0 {
            painter.text(at - vec2(20.0, 0.0), Align2::CENTER_CENTER, "@", theme::body(12.0), p().accent);
        }
        badge(ui, at, e.unread);
    }
    let tip = match (e.unread, e.mentions) {
        (0, _) => String::new(),
        (n, 0) => format!("{n} unread"),
        (n, m) => format!("{n} unread, {m} mention you"),
    };
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if tip.is_empty() {
        resp
    } else {
        resp.on_hover_text(tip)
    }
}

fn heading(ui: &mut Ui, text: &str, add: Option<&str>, on_add: impl FnOnce()) {
    ui.horizontal(|ui| {
        ui.set_min_height(24.0);
        ui.label(RichText::new(text).small().strong().color(p().text_faint));
        if let Some(tip) = add {
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if ui::icon_button(ui, "plus", tip).clicked() {
                    on_add();
                }
            });
        }
    });
}

/// The box for a new channel's name (or a new name). Enter makes it, Esc cancels.
fn name_box(ui: &mut Ui, v: &mut View, todo: &mut Vec<Do>) {
    let Some(name) = v.new_channel.as_mut() else { return };
    let r = ui.add(
        egui::TextEdit::singleline(name)
            .hint_text("channel-name, then Enter")
            .desired_width(f32::INFINITY),
    );
    if !r.has_focus() && !r.lost_focus() {
        r.request_focus();
    }
    if r.lost_focus() {
        if ui.input(|i| i.key_pressed(Key::Enter)) && !name.trim().is_empty() {
            let n = name.trim().to_string();
            todo.push(match v.rename.take() {
                Some(id) => Do::Rename(id, n),
                None => Do::Create(n),
            });
        }
        v.new_channel = None;
        v.rename = None;
    }
}

fn initials(name: &str) -> String {
    let s: String = name
        .split_whitespace()
        .filter_map(|w| w.chars().next())
        .take(2)
        .collect::<String>()
        .to_uppercase();
    if s.is_empty() {
        "?".into()
    } else {
        s
    }
}

/// The conversation in the work area. False when Chat isn't open.
pub fn center(ui: &mut Ui, st: &mut State) -> bool {
    if !st.chat.open {
        return false;
    }
    ui.painter().rect_filled(ui.max_rect(), 0.0, p().surface);
    let Some(mut v) = st.chat.view.take() else {
        ui.add_space(60.0);
        ui::empty_state(
            ui,
            "comment",
            "Chat is for teams",
            "Open a team workspace on a team server to talk with your teammates here.",
            None,
        );
        return true;
    };
    let mut todo = vec![];
    let rect = ui.max_rect().shrink2(vec2(16.0, 8.0));
    let mut inner = ui.new_child(UiBuilder::new().max_rect(rect));
    conversation(&mut inner, st, &mut v, &mut todo);
    st.chat.view = Some(v);
    run(st, todo);
    true
}

fn channel_title(v: &View, me: &str) -> (String, bool) {
    let Some(c) = v.current.as_ref().and_then(|id| v.channels.ready()?.iter().find(|c| &c.id == id)) else {
        return (String::new(), false);
    };
    if c.members.is_empty() {
        return (format!("# {}", c.name), c.archived);
    }
    let other = c.members.iter().find(|m| *m != me).unwrap_or(&c.members[0]);
    let name = v
        .people
        .iter()
        .find(|(id, _)| id == other)
        .map(|(_, n)| n.clone())
        .unwrap_or_else(|| "Direct message".into());
    (name, false)
}

fn conversation(ui: &mut Ui, st: &State, v: &mut View, todo: &mut Vec<Do>) {
    let me = team::my_id(st);
    let manage = team::my_ws_role(st).is_some_and(|r| r.can_manage());
    if v.current.is_none() {
        ui.add_space(60.0);
        if ui::team::loaded(ui, &v.channels) {
            ui::empty_state(ui, "comment", "Pick a channel", "Choose a channel or a person on the left.", None);
        }
        return;
    }
    let (title, archived) = channel_title(v, &me);
    let dm = v
        .current
        .as_ref()
        .and_then(|id| v.channels.ready()?.iter().find(|c| &c.id == id))
        .is_some_and(|c| !c.members.is_empty());
    ui.horizontal(|ui| {
        ui.set_min_height(44.0);
        let (r, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
        round(ui.painter(), r.center(), 17.0, title.trim_start_matches("# "), !dm);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(3.0);
            ui.label(RichText::new(title.trim_start_matches("# ")).size(15.0).strong().color(p().text));
            let note = if archived {
                "archived: read only".to_string()
            } else if dm {
                "only the two of you see this".to_string()
            } else {
                format!("channel · {} people in the team", v.people.len())
            };
            ui.label(RichText::new(note).color(p().text_faint).small());
        });
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            if v.no_extras {
                return; // an older team server: no search or pins there
            }
            // Ctrl+F (Cmd+F on a Mac) opens the search, or puts the cursor back in it
            if ui.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, Key::F))) {
                v.find.open = true;
                v.find.focus = true;
                v.pins_open = false;
            }
            let n = v.pins.len();
            let label = if n > 0 { format!("📌 {n}") } else { "📌".to_string() };
            let pins = ui
                .add(
                    egui::Button::new(RichText::new(label).color(p().text_weak))
                        .selected(v.pins_open)
                        .frame(v.pins_open),
                )
                .on_hover_text("Pinned messages")
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if pins.clicked() {
                v.pins_open = !v.pins_open;
                v.find.open = false;
            }
            if crate::icons::icon_button(ui, "search", "Search messages (Ctrl+F)", v.find.open).clicked() {
                v.find.open = !v.find.open;
                v.find.focus = v.find.open;
                v.pins_open = false;
            }
        });
    });
    ui.separator();
    // the composer stays at the bottom, the messages scroll above it
    egui::Panel::bottom("chat-composer")
        .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(0, 6)))
        .show(ui, |ui| {
            if archived {
                ui::team::hint(ui, "This channel is archived. Its messages stay readable.");
            } else {
                composer(ui, st, v, &title, todo);
            }
        });
    let peer_read = v
        .current
        .as_ref()
        .and_then(|id| v.channels.ready()?.iter().find(|c| &c.id == id))
        .map(|c| c.peer_read)
        .unwrap_or(0);
    if v.find.open {
        find_bar(ui, v, &me, todo);
    } else if v.pins_open {
        pins_panel(ui, v, &me, todo);
    }
    messages(ui, v, &me, manage && !dm, dm, peer_read, &st.extras.snippets, todo);
}

/// A chat's name: `# channel`, or the other person of a direct message.
fn chat_name(v: &View, id: &str, me: &str) -> String {
    let Some(c) = v.channels.ready().and_then(|l| l.iter().find(|c| c.id == id)) else {
        return String::new();
    };
    if c.members.is_empty() {
        return format!("# {}", c.name);
    }
    let other = c.members.iter().find(|m| *m != me).unwrap_or(&c.members[0]);
    v.people
        .iter()
        .find(|(p, _)| p == other)
        .map(|(_, n)| n.clone())
        .unwrap_or_else(|| "Direct message".into())
}

/// `text` as one line with the matches of `q` highlighted.
fn hit_job(text: &str, ranges: &[(usize, usize)]) -> LayoutJob {
    let plain = TextFormat::simple(theme::body(12.0), p().text_weak);
    let hit = TextFormat {
        color: p().text,
        background: theme::alpha(p().accent, 0.30),
        ..plain.clone()
    };
    let mut job = LayoutJob::default();
    let mut at = 0;
    for &(a, b) in ranges {
        job.append(&text[at..a], 0.0, plain.clone());
        job.append(&text[a..b], 0.0, hit.clone());
        at = b;
    }
    job.append(&text[at..], 0.0, plain);
    job.wrap.max_rows = 1;
    job.wrap.max_width = f32::INFINITY;
    job
}

/// One line of a result or a pin: "who · when" above the excerpt. `trail` leaves room at the right.
fn hit_row(ui: &mut Ui, top: &str, text: &str, ranges: &[(usize, usize)], trail: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(theme::RADIUS), p().raised);
    }
    let clip = Rect::from_min_max(rect.min + vec2(8.0, 0.0), pos2(rect.max.x - trail, rect.max.y));
    let painter = ui.painter().with_clip_rect(clip);
    painter.text(
        pos2(rect.min.x + 8.0, rect.min.y + 14.0),
        Align2::LEFT_CENTER,
        top,
        theme::body(11.0),
        p().text_faint,
    );
    let g = painter.layout_job(hit_job(text, ranges));
    painter.galley(pos2(rect.min.x + 8.0, rect.min.y + 26.0), g, p().text_weak);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The search row and its results, above the messages.
fn find_bar(ui: &mut Ui, v: &mut View, me: &str, todo: &mut Vec<Do>) {
    if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
        v.find.open = false;
        return;
    }
    let mut close = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let r = ui.add(
            egui::TextEdit::singleline(&mut v.find.text)
                .hint_text("Search messages")
                .char_limit(100)
                .desired_width((ui.available_width() - 190.0).max(100.0)),
        );
        if std::mem::take(&mut v.find.focus) {
            r.request_focus();
        }
        if r.changed() {
            v.find.changed = Some(Instant::now());
        }
        if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            todo.push(Do::Search);
        }
        for (all, label) in [(false, "This chat"), (true, "All chats")] {
            if ui.add(egui::Button::selectable(v.find.all == all, label)).clicked() && v.find.all != all {
                v.find.all = all;
                todo.push(Do::Search);
            }
        }
        close = ui::icon_button(ui, "close", "Close search (Esc)").clicked();
    });
    if let Some(t) = v.find.changed {
        let left = chat::SEARCH_WAIT.saturating_sub(t.elapsed());
        if left.is_zero() {
            todo.push(Do::Search);
        } else {
            ui.ctx().request_repaint_after(left);
        }
    }
    let q = v.find.text.trim().to_string();
    let note = if q.chars().count() < 2 {
        Some("Type at least 2 characters.")
    } else if v.find.busy {
        Some("Searching…")
    } else if v.find.searched && v.find.results.is_empty() {
        Some("No messages found.")
    } else {
        None
    };
    if let Some(n) = note {
        ui.label(RichText::new(n).small().color(p().text_faint));
    } else {
        let mut jump = None;
        egui::ScrollArea::vertical()
            .id_salt("chat-find")
            .max_height(230.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for m in &v.find.results {
                    let src = if m.body.to_lowercase().contains(&q.to_lowercase()) {
                        m.body.as_str()
                    } else {
                        m.card.as_ref().map_or(m.body.as_str(), |c| c.name.as_str())
                    };
                    let (text, ranges) = chat::excerpt(src, &q, 110);
                    let top = format!(
                        "{} · {} · {}",
                        chat_name(v, &m.channel_id, me),
                        m.user_name,
                        crate::localtime::short(m.at, team::now_s())
                    );
                    if hit_row(ui, &top, &text, &ranges, 8.0).clicked() {
                        jump = Some((m.channel_id.clone(), m.id));
                    }
                }
            });
        if let Some((ch, id)) = jump {
            todo.push(Do::Jump(ch, id));
        }
    }
    ui.separator();
    if close {
        v.find.open = false;
    }
}

/// The "Pinned" list of the open channel, above the messages.
fn pins_panel(ui: &mut Ui, v: &mut View, me: &str, todo: &mut Vec<Do>) {
    if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
        v.pins_open = false;
        return;
    }
    let mut close = false;
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!("Pinned ({})", v.pins.len()))
                .small()
                .strong()
                .color(p().text_faint),
        );
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            close = ui::icon_button(ui, "close", "Close (Esc)").clicked();
        });
    });
    if v.pins.is_empty() {
        ui.label(
            RichText::new("Nothing pinned yet. Hover a message and press Pin.")
                .small()
                .color(p().text_faint),
        );
    }
    egui::ScrollArea::vertical()
        .id_salt("chat-pins")
        .max_height(230.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for pin in &v.pins {
                let m = &pin.message;
                let top = format!("{} · {} · pinned by {}", chat_name(v, &m.channel_id, me), m.user_name, pin.by);
                let (text, ranges) = chat::excerpt(&chat::preview(m), "", 110);
                let r = hit_row(ui, &top, &text, &ranges, 60.0);
                let un = Rect::from_min_size(pos2(r.rect.max.x - 56.0, r.rect.min.y + 8.0), vec2(50.0, 28.0));
                let un_r = ui.interact(un, egui::Id::unique(("unpin", m.id)), Sense::click());
                ui.painter().text(
                    un.center(),
                    Align2::CENTER_CENTER,
                    "Unpin",
                    theme::body(11.5),
                    if un_r.hovered() { p().accent2 } else { p().accent },
                );
                if un_r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    todo.push(Do::Pin(m.id, false));
                } else if r.clicked() {
                    todo.push(Do::Jump(m.channel_id.clone(), m.id));
                }
            }
        });
    ui.separator();
    if close {
        v.pins_open = false;
    }
}

/// How a message is drawn: its place in the conversation.
struct Place<'a> {
    new_day: bool,
    /// The first of a run of messages by one person.
    head: bool,
    /// "N unread messages" goes above it.
    divider: Option<i64>,
    me: &'a str,
    my_name: &'a str,
    names: &'a [String],
    manage: bool,
    dm: bool,
    peer_read: i64,
    snips: &'a crate::snippet::Snippets,
}

#[allow(clippy::too_many_arguments)]
fn messages(
    ui: &mut Ui,
    v: &mut View,
    me: &str,
    manage: bool,
    dm: bool,
    peer_read: i64,
    snips: &crate::snippet::Snippets,
    todo: &mut Vec<Do>,
) {
    let w = ui.available_width();
    if (w - v.width).abs() > 1.0 {
        v.width = w;
        v.heights.clear();
    }
    let to_bottom = std::mem::take(&mut v.to_bottom);
    let anchor = v.anchor.take();
    let goto = v.goto.take().map(|(id, n)| {
        if n > 1 {
            v.goto = Some((id, n - 1));
        }
        id
    });
    if let Some((_, t)) = v.flash {
        if t.elapsed() >= chat::FLASH {
            v.flash = None;
        } else {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
    }
    let names: Vec<String> = v.people.iter().map(|(_, n)| n.clone()).collect();
    let my_name = v.people.iter().find(|(id, _)| id == me).map(|(_, n)| n.clone()).unwrap_or_default();
    // to the bottom: the last message is drawn and scrolled to below. (A huge scroll offset here
    // pushed every position to about -1e38, and the layout's sizes became NaN: nothing showed.)
    let area = egui::ScrollArea::vertical()
        .id_salt(("chat-msgs", v.current.clone()))
        .auto_shrink([false, false])
        .stick_to_bottom(true);
    let out = area.show_viewport(ui, |ui, view| {
        let origin = ui.max_rect().min;
        let mut y = 0.0;
        // the top: older messages, or the start of the channel
        let top_h = 44.0;
        let top = Rect::from_min_size(origin, vec2(w, top_h));
        if v.more {
            let text = if v.loading {
                "Loading older messages…"
            } else {
                "Scroll up for older messages"
            };
            ui.painter()
                .text(top.center(), Align2::CENTER_CENTER, text, theme::body(12.0), p().text_faint);
            if view.min.y < top_h && !v.loading {
                todo.push(Do::Older);
            }
        } else if !v.loading {
            let text = if v.msgs.is_empty() {
                "No messages yet. Say hello."
            } else {
                "This is the start of the conversation."
            };
            ui.painter()
                .text(top.center(), Align2::CENTER_CENTER, text, theme::body(12.0), p().text_faint);
        }
        y += top_h;
        let n = v.msgs.len();
        for i in 0..n {
            let m = &v.msgs[i];
            let prev = i.checked_sub(1).map(|j| &v.msgs[j]);
            let new_day = prev.is_none_or(|q| crate::localtime::day(q.at) != crate::localtime::day(m.at));
            let head = new_day || prev.is_none_or(|q| q.user_id != m.user_id || m.at - q.at > GROUP_S);
            let divider = v
                .divider
                .filter(|(after, _)| m.id > *after && prev.is_none_or(|q| q.id <= *after))
                .map(|(_, n)| n);
            let guess = if head { 50.0 } else { 40.0 }
                + if new_day { 30.0 } else { 0.0 }
                + if divider.is_some() { 30.0 } else { 0.0 }
                + if m.card.is_some() { 56.0 } else { 0.0 };
            let h = v.heights.get(&m.id).copied().unwrap_or(guess);
            let force = (to_bottom && i + 1 == n) || anchor == Some(m.id) || goto == Some(m.id);
            let on_screen = y + h >= view.min.y - 200.0 && y <= view.max.y + 200.0;
            if on_screen || force {
                let r = Rect::from_min_size(pos2(origin.x, origin.y + y), vec2(w, 4000.0));
                let mut child = ui.new_child(UiBuilder::new().max_rect(r).id_salt(("chat-msg", m.id)));
                let id = m.id;
                let place = Place {
                    new_day,
                    head,
                    divider,
                    me,
                    my_name: &my_name,
                    names: &names,
                    manage,
                    dm,
                    peer_read,
                    snips,
                };
                draw_message(&mut child, v, i, &place, todo);
                let used = child.min_rect().height() + 2.0;
                v.heights.insert(id, used);
                let drawn = Rect::from_min_size(r.min, vec2(w, used));
                if anchor == Some(id) {
                    ui.scroll_to_rect(drawn, Some(Align::TOP));
                } else if goto == Some(id) {
                    ui.scroll_to_rect(drawn, Some(Align::Center));
                    ui.ctx().request_repaint();
                } else if to_bottom && i + 1 == n {
                    ui.scroll_to_rect(drawn, Some(Align::BOTTOM));
                }
                y += used;
            } else {
                y += h;
            }
        }
        if v.newer {
            let r = Rect::from_min_size(pos2(origin.x, origin.y + y), vec2(w, 36.0));
            let mut child = ui.new_child(UiBuilder::new().max_rect(r));
            child.vertical_centered(|ui| {
                if ui::link(ui, "Show the newest messages").clicked() {
                    todo.push(Do::Newest);
                }
            });
            y += 36.0;
        }
        ui.allocate_rect(Rect::from_min_size(origin, vec2(w, y + 6.0)), Sense::hover());
    });
    // a message that is being scrolled to counts as at the bottom
    v.away = !to_bottom && out.state.clamped_offset().y + out.inner_rect.height() < out.content_size.y - 40.0;
    if !v.away {
        v.unseen = false;
    } else if v.unseen {
        let g = ui
            .painter()
            .layout_no_wrap("New messages ↓".into(), theme::body(12.0), p().on_accent);
        let pill = Rect::from_center_size(
            pos2(out.inner_rect.center().x, out.inner_rect.max.y - 18.0),
            g.size() + vec2(24.0, 10.0),
        );
        let r = ui.interact(pill, ui.scope_id(), Sense::click());
        ui.painter().rect_filled(pill, 13.0, p().accent);
        ui.painter().galley(pill.center() - g.size() / 2.0, g, p().on_accent);
        if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            v.to_bottom = true;
            v.unseen = false;
            ui.ctx().request_repaint();
        }
    }
}

/// One message as a bubble: yours on the right, others' on the left (with their name and picture
/// in a channel), the time and, for yours in a direct message, ticks (✓ sent, ✓✓ read) inside.
fn draw_message(ui: &mut Ui, v: &mut View, i: usize, at: &Place, todo: &mut Vec<Do>) {
    let m: ChatMessage = v.msgs[i].clone();
    let w = ui.available_width();
    if at.new_day {
        ui.add_space(6.0);
        let (r, _) = ui.allocate_exact_size(vec2(w, 22.0), Sense::hover());
        let g = ui
            .painter()
            .layout_no_wrap(crate::localtime::day_name(m.at, team::now_s()), theme::body(11.0), p().text_weak);
        let pill = Rect::from_center_size(r.center(), g.size() + vec2(20.0, 8.0));
        ui.painter().rect_filled(pill, 11.0, p().raised);
        ui.painter().galley(pill.center() - g.size() / 2.0, g, p().text_weak);
        ui.add_space(2.0);
    }
    if let Some(n) = at.divider {
        ui.add_space(6.0);
        let (r, _) = ui.allocate_exact_size(vec2(w, 22.0), Sense::hover());
        ui.painter().rect_filled(r, 0.0, theme::alpha(p().accent, 0.10));
        ui.painter().text(
            r.center(),
            Align2::CENTER_CENTER,
            format!("{n} unread message{}", if n == 1 { "" } else { "s" }),
            theme::body(11.5),
            p().accent,
        );
    }
    ui.add_space(if at.head { 6.0 } else { 2.0 });
    let mine = m.user_id == at.me;
    let pic = !at.dm && !mine;
    let maxw = (w * 0.68).clamp(200.0, 560.0);
    let row = Rect::from_min_size(ui.cursor().min, vec2(w, 30.0));
    let hovered = ui.rect_contains_pointer(row.expand2(vec2(0.0, 10.0)));
    let layout = if mine {
        egui::Layout::right_to_left(Align::Min)
    } else {
        egui::Layout::left_to_right(Align::Min)
    };
    ui.with_layout(layout, |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if pic {
            let (r, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
            if at.head {
                round(ui.painter(), r.center(), 14.0, &m.user_name, false);
            }
        }
        // the bubble, with a pointed corner on the first of a run
        let tail = if at.head { 3 } else { 12 };
        let radius = if mine {
            CornerRadius {
                nw: 12,
                ne: tail,
                sw: 12,
                se: 12,
            }
        } else {
            CornerRadius {
                nw: tail,
                ne: 12,
                sw: 12,
                se: 12,
            }
        };
        let flash = v.flash.is_some_and(|(id, _)| id == m.id);
        let fill = if flash {
            theme::alpha(p().accent, 0.5)
        } else if mine {
            mine_fill()
        } else {
            p().raised
        };
        let edited = m.edited_at > 0;
        let pinned = v.pins.iter().any(|x| x.message.id == m.id);
        let foot = format!(
            "{}{}{}",
            if pinned { "📌 " } else { "" },
            if edited { "edited  " } else { "" },
            crate::localtime::clock(m.at)
        );
        let foot_g = ui.painter().layout_no_wrap(foot, theme::body(10.5), p().text_faint);
        let ticks_w = if mine { 18.0 } else { 0.0 };
        // the bubble fits its content: the text's width when laid out, the card, the name, the time
        let inner_max = maxw - 20.0;
        let editing = v.editing.as_ref().is_some_and(|(id, _)| *id == m.id);
        let body_w = if m.body.is_empty() {
            0.0
        } else {
            let mut job = body_job(&m.body, at.names, at.my_name);
            job.wrap.max_width = inner_max;
            ui.painter().layout_job(job).size().x
        };
        let name_w = if pic && at.head {
            ui.painter()
                .layout_no_wrap(m.user_name.clone(), theme::body(11.0), p().text)
                .size()
                .x
        } else {
            0.0
        };
        let snippet = m.card.as_ref().is_some_and(|c| c.kind == "snippet");
        let card_w = match &m.card {
            Some(_) if snippet => inner_max.min(520.0),
            Some(_) => inner_max.min(280.0),
            None => 0.0,
        };
        let content_w = if editing {
            inner_max
        } else {
            (body_w.max(name_w).max(card_w).max(foot_g.size().x + ticks_w + 8.0).min(inner_max) + 1.0).ceil()
        };
        let mut cancel = false;
        let bubble = egui::Frame::new()
            .fill(fill)
            .corner_radius(radius)
            .inner_margin(egui::Margin {
                left: 10,
                right: 10,
                top: 6,
                bottom: 5,
            })
            .show(ui, |ui| {
                ui.set_max_width(content_w);
                ui.with_layout(egui::Layout::top_down(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    if pic && at.head {
                        ui.label(RichText::new(&m.user_name).small().strong().color(name_color(&m.user_name)));
                    }
                    match &mut v.editing {
                        Some((id, text)) if *id == m.id => {
                            ui.add(egui::TextEdit::multiline(text).desired_rows(2).desired_width(maxw - 20.0));
                            ui.horizontal(|ui| {
                                if ui::team::accent_if(ui, !text.trim().is_empty(), "Save") {
                                    todo.push(Do::SaveEdit);
                                }
                                cancel = ui::button(ui, "Cancel").clicked();
                            });
                        }
                        _ => {
                            if !m.body.is_empty() {
                                ui.add(egui::Label::new(body_job(&m.body, at.names, at.my_name)).wrap());
                            }
                        }
                    }
                    match &m.card {
                        Some(c) if c.kind == "snippet" => {
                            let got = at.snips.cache.get(&c.id);
                            if got.is_none() {
                                todo.push(Do::FetchSnippet(c.id.clone()));
                            }
                            if ui::snippet::card(ui, c, got, card_w) {
                                todo.push(Do::OpenSnippet(c.id.clone()));
                            }
                        }
                        Some(c) if card(ui, c, m.id).clicked() => {
                            todo.push(Do::Open(c.clone()));
                        }
                        Some(_) => {}
                        None => {}
                    }
                    // room for the time (and ticks) at the bottom right
                    ui.allocate_exact_size(vec2(foot_g.size().x + ticks_w, 12.0), Sense::hover());
                });
            });
        let r = bubble.response.rect;
        let foot_at = pos2(r.max.x - 10.0 - ticks_w - foot_g.size().x, r.max.y - 5.0 - foot_g.size().y);
        ui.painter().galley(foot_at, foot_g, p().text_faint);
        if mine {
            let seen = at.dm && at.peer_read >= m.id;
            let tip = pos2(r.max.x - 10.0 - 14.0, r.max.y - 8.5);
            ticks(ui.painter(), tip, at.dm, seen);
            let what = if seen {
                "Read"
            } else if at.dm {
                "Sent"
            } else {
                "Sent to the channel"
            };
            ui.interact(
                Rect::from_min_size(tip - vec2(2.0, 8.0), vec2(18.0, 10.0)),
                egui::Id::unique(("chat-ticks", m.id)),
                Sense::hover(),
            )
            .on_hover_text(what);
        }
        if cancel {
            v.editing = None;
        }
        // actions beside the bubble on hover
        let can_delete = mine || at.manage;
        let copy_id = egui::Id::unique(("chat-copy", m.id));
        let copied = ui::copied(ui, copy_id);
        #[cfg(feature = "shots")]
        let copied = copied || SHOT_COPIED.load(std::sync::atomic::Ordering::Relaxed) == m.id;
        if (hovered || copied || v.deleting == Some(m.id)) && v.editing.is_none() {
            ui.add_space(2.0);
            let (t, c) = if copied { ("Copied", p().ok) } else { ("Copy", p().text_weak) };
            let r = ui.add(egui::Button::new(RichText::new(t).color(c).small()).frame(false));
            ui::copy_clicked(ui, copy_id, &r, || m.body.clone());
            let pin_label = if pinned { "Unpin" } else { "Pin" };
            if !v.no_extras
                && ui
                    .add(egui::Button::new(RichText::new(pin_label).color(p().text_weak).small()).frame(false))
                    .clicked()
            {
                todo.push(Do::Pin(m.id, !pinned));
            }
            let label = if v.deleting == Some(m.id) {
                "Delete for everyone?"
            } else {
                "Delete"
            };
            if can_delete
                && ui
                    .add(egui::Button::new(RichText::new(label).color(p().err).small()).frame(false))
                    .clicked()
            {
                if v.deleting == Some(m.id) {
                    todo.push(Do::Delete(m.id));
                    v.deleting = None;
                } else {
                    v.deleting = Some(m.id);
                }
            }
            if mine
                && ui
                    .add(egui::Button::new(RichText::new("Edit").color(p().accent).small()).frame(false))
                    .clicked()
            {
                v.editing = Some((m.id, m.body.clone()));
            }
        }
    });
}

/// Your bubbles: the accent, softly.
fn mine_fill() -> egui::Color32 {
    let pal = p();
    let a = if pal.dark { 0.30 } else { 0.18 };
    theme::alpha(pal.accent, a)
}

/// ✓ (sent) or ✓✓ (a direct message: read when `seen`), drawn as strokes so no font is needed.
fn ticks(painter: &egui::Painter, at: egui::Pos2, dm: bool, seen: bool) {
    let color = if seen { p().accent } else { p().text_faint };
    let stroke = Stroke::new(1.4, color);
    let check = |x: f32| {
        painter.line_segment([pos2(x, at.y - 2.5), pos2(x + 2.5, at.y)], stroke);
        painter.line_segment([pos2(x + 2.5, at.y), pos2(x + 7.5, at.y - 6.0)], stroke);
    };
    check(at.x);
    if dm && seen {
        check(at.x + 4.5);
    }
}

/// A message's text with `@Name`s of the workspace's people highlighted (yours stronger).
fn body_job(body: &str, names: &[String], my_name: &str) -> LayoutJob {
    let plain = TextFormat::simple(theme::body(13.5), p().text);
    let mut job = LayoutJob::default();
    let mut rest = body;
    while let Some(at) = rest.find('@') {
        let after = &rest[at + 1..];
        let hit = names
            .iter()
            .filter(|n| !n.is_empty() && after.starts_with(n.as_str()))
            .max_by_key(|n| n.len());
        let Some(name) = hit else {
            job.append(&rest[..at + 1], 0.0, plain.clone());
            rest = after;
            continue;
        };
        job.append(&rest[..at], 0.0, plain.clone());
        let you = name == my_name;
        let fmt = TextFormat {
            color: if you { p().text } else { p().accent },
            background: theme::alpha(if you { p().warn } else { p().accent }, 0.18),
            ..TextFormat::simple(theme::body(13.5), p().accent)
        };
        job.append(&format!("@{name}"), 0.0, fmt);
        rest = &after[name.len()..];
    }
    job.append(rest, 0.0, plain);
    job
}

/// A request, folder, collection or environment attached to a message.
fn card(ui: &mut Ui, c: &ChatCard, key: i64) -> egui::Response {
    let r = egui::Frame::new()
        .fill(p().panel)
        .stroke(Stroke::new(1.0, p().border))
        .corner_radius(CornerRadius::same(theme::RADIUS))
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_max_width(380.0);
            ui.horizontal(|ui| {
                match c.kind.as_str() {
                    "request" => {
                        ui.label(
                            RichText::new(theme::method_short(&c.method))
                                .font(theme::mono(11.0))
                                .color(theme::method_color(&c.method)),
                        );
                    }
                    "collection" => {
                        crate::icons::icon(ui, "collection", 14.0, p().text_weak);
                    }
                    "environment" => {
                        crate::icons::icon(ui, "env", 14.0, p().text_weak);
                    }
                    "file" => {
                        crate::icons::icon(ui, "file", 18.0, p().accent);
                    }
                    _ => {
                        crate::icons::icon(ui, "folder", 14.0, p().text_weak);
                    }
                }
                ui.vertical(|ui| {
                    ui.label(RichText::new(&c.name).strong().color(p().text));
                    let kind = match c.kind.as_str() {
                        "request" => "Request".to_string(),
                        "collection" => "Collection".to_string(),
                        "environment" => "Environment".to_string(),
                        "file" => crate::chat::size_label(c.size),
                        _ => "Folder".to_string(),
                    };
                    ui.label(RichText::new(format!("{kind} · click to open")).small().color(p().text_faint));
                });
            });
        })
        .response;
    let r = ui.interact(r.rect, egui::Id::unique(("chat-card", key)), Sense::click());
    if r.hovered() {
        ui.painter().rect_stroke(
            r.rect,
            CornerRadius::same(theme::RADIUS),
            Stroke::new(1.0, p().accent),
            egui::StrokeKind::Inside,
        );
    }
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// `@` suggestions for the end of the draft: (id, name) of matching people (not you).
fn suggest(draft: &str, people: &[(String, String)], me: &str) -> Vec<(String, String)> {
    let Some(at) = draft.rfind('@') else { return vec![] };
    if at > 0 && !draft[..at].ends_with(char::is_whitespace) {
        return vec![];
    }
    let q = draft[at + 1..].to_lowercase();
    if q.contains('\n') || q.chars().count() > 30 {
        return vec![];
    }
    people
        .iter()
        .filter(|(id, n)| id != me && n.to_lowercase().starts_with(&q) && n.len() > q.len())
        .take(6)
        .cloned()
        .collect()
}

/// Emoji for the picker: a fixed set the bundled emoji font draws.
const EMOJI: &[&str] = &[
    "😀", "😂", "😊", "😍", "😉", "😎", "🤔", "😅", "😢", "😡", "😴", "🙃", "👍", "👎", "👏", "🙏", "🙌", "💪", "👌", "👋", "🤝", "👀",
    "🔥", "✅", "❌", "⚠", "🎉", "🚀", "💡", "📌", "📎", "⏰", "☕", "❤", "💯", "🐛", "📦", "🔒", "🔑", "📝", "📅", "⭐",
];

fn composer(ui: &mut Ui, st: &State, v: &mut View, title: &str, todo: &mut Vec<Do>) {
    let me = team::my_id(st);
    let id = egui::Id::unique("chat-composer-text");
    let file_pick = egui::Id::unique("chat-attach-file");
    if let Some(path) = ui::filepick::take(ui.ctx(), file_pick) {
        todo.push(Do::Attach(path));
    }
    let focused = ui.memory(|m| m.has_focus(id));
    let sugg = if focused { suggest(&v.draft, &v.people, &me) } else { vec![] };
    let mut picked: Option<(String, String)> = None;
    if focused {
        if !sugg.is_empty() {
            v.pick = v.pick.min(sugg.len() - 1);
            if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::ArrowDown)) {
                v.pick = (v.pick + 1) % sugg.len();
            }
            if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::ArrowUp)) {
                v.pick = (v.pick + sugg.len() - 1) % sugg.len();
            }
            if ui.input_mut(|i| {
                i.consume_key(egui::Modifiers::NONE, Key::Tab) || (!i.modifiers.shift && i.consume_key(egui::Modifiers::NONE, Key::Enter))
            }) {
                picked = sugg.get(v.pick).cloned();
            }
        } else if ui.input_mut(|i| !i.modifiers.shift && !i.modifiers.command && i.consume_key(egui::Modifiers::NONE, Key::Enter)) {
            todo.push(Do::Send);
        }
    }
    // suggestions sit above the box
    if !sugg.is_empty() {
        egui::Frame::new()
            .fill(p().raised)
            .stroke(Stroke::new(1.0, p().border))
            .corner_radius(CornerRadius::same(theme::RADIUS))
            .inner_margin(4)
            .show(ui, |ui| {
                for (k, (pid, name)) in sugg.iter().enumerate() {
                    let r = ui.add(egui::Button::selectable(k == v.pick, format!("@{name}")).frame_when_inactive(false));
                    if r.clicked() {
                        picked = Some((pid.clone(), name.clone()));
                    }
                }
            });
    }
    if let Some((pid, name)) = picked {
        if let Some(at) = v.draft.rfind('@') {
            v.draft.truncate(at);
            v.draft.push_str(&format!("@{name} "));
            if !v.mentions.contains(&pid) {
                v.mentions.push(pid);
            }
            v.pick = 0;
            let ctx = ui.ctx().clone();
            if let Some(mut s) = egui::text_edit::TextEditState::load(&ctx, id) {
                s.cursor
                    .set_char_range(Some(CCursorRange::one(CCursor::new(v.draft.chars().count()))));
                s.store(&ctx, id);
            }
        }
    }
    // what goes with the message: a file, request, collection or environment
    if v.uploading || v.card.is_some() {
        egui::Frame::new()
            .fill(p().raised)
            .corner_radius(CornerRadius::same(theme::RADIUS))
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if v.uploading {
                        ui.spinner();
                        ui.label(RichText::new("Uploading…").color(p().text_weak).small());
                    } else if let Some(c) = v.card.clone() {
                        let icon = if c.kind == "file" { "paperclip" } else { "send" };
                        crate::icons::icon(ui, icon, 14.0, p().accent);
                        let label = match c.kind.as_str() {
                            "file" => format!("{} ({})", c.name, crate::chat::size_label(c.size)),
                            _ if !c.method.is_empty() => format!("{} {}", c.method, c.name),
                            _ => c.name.clone(),
                        };
                        ui.label(RichText::new(label).color(p().text).small());
                        if ui::icon_button(ui, "close", "Remove").clicked() {
                            v.card = None;
                        }
                    }
                });
            });
        ui.add_space(4.0);
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        // emoji
        let smile = ui::icon_button(ui, "smile", "Emoji");
        egui::Popup::menu(&smile)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                egui::Grid::new("chat-emoji").spacing(vec2(2.0, 2.0)).show(ui, |ui| {
                    for (k, e) in EMOJI.iter().enumerate() {
                        let b = egui::Button::new(RichText::new(*e).size(18.0))
                            .frame(false)
                            .min_size(vec2(30.0, 30.0));
                        if ui.add(b).clicked() {
                            v.draft.push_str(e);
                            v.focus = true;
                        }
                        if k % 9 == 8 {
                            ui.end_row();
                        }
                    }
                });
            });
        // attach
        let clip = ui::icon_button(ui, "paperclip", "Attach a file, request, collection or environment");
        let pop = egui::Popup::menu(&clip);
        #[cfg(feature = "shots")]
        let pop = if SHOT_ATTACH.load(std::sync::atomic::Ordering::Relaxed) {
            pop.open(true)
        } else {
            pop
        };
        pop.show(|ui| {
            ui.set_max_height(320.0);
            ui.set_width(300.0);
            if ui::menu_item_detail(ui, "code", "Text snippet", "code, a log, a response") {
                if let Some(ch) = v.current.clone() {
                    todo.push(Do::NewSnippet(ch, title.to_string(), std::mem::take(&mut v.draft)));
                }
            }
            if ui::menu_item_detail(ui, "file", "File", "up to 10 MB") {
                ui::filepick::open(
                    ui.ctx(),
                    ui::filepick::FilePick::open_file(ui::filepick::Purpose::Field(file_pick), "Attach a file", &[]),
                );
            }
            let reqs: Vec<_> = st.tabs.iter().filter_map(|t| t.item_id.as_ref().and_then(|i| st.item(i))).collect();
            let many = reqs.len() + st.collections.len() + st.envs.len() > 8;
            if reqs.len() + st.collections.len() + st.envs.len() > 0 {
                ui.separator();
            }
            if many {
                ui.add(
                    egui::TextEdit::singleline(&mut v.attach_q)
                        .hint_text("Find a request, collection or environment")
                        .desired_width(284.0),
                );
            }
            let q = v.attach_q.trim().to_lowercase();
            let hit = |name: &str| q.is_empty() || name.to_lowercase().contains(&q);
            egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                let reqs: Vec<_> = reqs.iter().filter(|it| hit(&it.name)).collect();
                if !reqs.is_empty() {
                    ui::menu_heading(ui, "Open requests");
                }
                for it in reqs {
                    if ui::menu_item(ui, "send", &it.name) {
                        v.card = Some(item_card(it));
                    }
                }
                let cols: Vec<_> = st.collections.iter().filter(|c| hit(&c.name)).collect();
                if !cols.is_empty() {
                    ui::menu_heading(ui, "Collections");
                }
                for c in cols {
                    if ui::menu_item(ui, "collection", &c.name) {
                        v.card = Some(ChatCard {
                            kind: "collection".into(),
                            id: c.id.clone(),
                            name: c.name.clone(),
                            ..Default::default()
                        });
                    }
                }
                let envs: Vec<_> = st.envs.iter().filter(|e| hit(&e.name)).collect();
                if !envs.is_empty() {
                    ui::menu_heading(ui, "Environments");
                }
                for e in envs {
                    if ui::menu_item(ui, "env", &e.name) {
                        v.card = Some(ChatCard {
                            kind: "environment".into(),
                            id: e.id.clone(),
                            name: e.name.clone(),
                            ..Default::default()
                        });
                    }
                }
            });
        });
        // the message box, rounded, then the round send button
        let can = (!v.draft.trim().is_empty() || v.card.is_some()) && !v.uploading;
        let box_w = (ui.available_width() - 48.0).max(120.0);
        egui::Frame::new()
            .fill(p().raised)
            .stroke(Stroke::new(1.0, p().border))
            .corner_radius(CornerRadius::same(18))
            .inner_margin(egui::Margin::symmetric(12, 7))
            .show(ui, |ui| {
                let r = ui.add(
                    egui::TextEdit::multiline(&mut v.draft)
                        .id(id)
                        .frame(egui::Frame::NONE)
                        .hint_text(format!("Message {}", title.trim_start_matches("# ")))
                        .desired_rows(1)
                        .desired_width(box_w - 24.0),
                );
                if std::mem::take(&mut v.focus) {
                    r.request_focus();
                }
            });
        let (r, resp) = ui.allocate_exact_size(vec2(38.0, 38.0), if can { Sense::click() } else { Sense::hover() });
        let fill = if !can {
            theme::alpha(p().accent, 0.35)
        } else if resp.hovered() {
            p().accent2
        } else {
            p().accent
        };
        ui.painter().circle_filled(r.center(), 19.0, fill);
        ui::icon_at(
            ui,
            "send",
            Rect::from_center_size(r.center() + vec2(-1.0, 1.0), vec2(17.0, 17.0)),
            p().on_accent,
        );
        if resp
            .on_hover_text("Send (Enter). Shift+Enter: new line, @: mention")
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            todo.push(Do::Send);
        }
    });
}

/// The card for a saved request or folder.
pub fn item_card(it: &apiferry_core::Item) -> ChatCard {
    let method = match &it.data {
        apiferry_core::ItemData::Request(r) => r.method.clone(),
        _ => String::new(),
    };
    ChatCard {
        kind: if method.is_empty() { "folder" } else { "request" }.into(),
        id: it.id.clone(),
        name: it.name.clone(),
        method,
        ..Default::default()
    }
}

fn open_card(st: &mut State, c: ChatCard) {
    let ok = match c.kind.as_str() {
        "collection" if st.collection(&c.id).is_some() => {
            ui::collection::open(st, &c.id, false);
            true
        }
        "environment" if st.env(&c.id).is_some() => {
            st.open_env_tab(&c.id);
            true
        }
        "folder" if st.item(&c.id).is_some() => {
            ui::collection::open(st, &c.id, false);
            true
        }
        "request" if st.item(&c.id).is_some() => {
            st.open_item(&c.id, false);
            if let Some(it) = st.item(&c.id).cloned() {
                st.expand_to(&it);
            }
            true
        }
        _ => false,
    };
    if ok {
        st.chat.open = false;
    } else {
        st.error("That isn't in this workspace any more.");
    }
}

fn run(st: &mut State, todo: Vec<Do>) {
    for d in todo {
        match d {
            Do::Select(id) => chat::select(st, &id),
            Do::Dm(user) => chat::create(st, None, Some(user)),
            Do::Create(name) => chat::create(st, Some(name), None),
            Do::Rename(id, name) => chat::change(st, &id, Some(name), None),
            Do::Archive(id) => chat::change(st, &id, None, Some(true)),
            Do::Send => chat::send(st),
            Do::SaveEdit => chat::save_edit(st),
            Do::Delete(id) => chat::delete(st, id),
            Do::Older => {
                let first = st.chat.view.as_ref().and_then(|v| v.msgs.first()).map(|m| m.id);
                if first.is_some() {
                    chat::load_page(st, first);
                }
            }
            Do::Newest => {
                if let Some(id) = st.chat.view.as_ref().and_then(|v| v.current.clone()) {
                    chat::select(st, &id);
                }
            }
            Do::Open(c) if c.kind == "file" => chat::open_file(st, c),
            Do::Open(c) => open_card(st, c),
            Do::Attach(path) => chat::attach_file(st, path),
            Do::NewSnippet(ch, to, body) => crate::snippet::start(st, ch, to, body),
            Do::FetchSnippet(id) => crate::snippet::fetch(st, &id),
            Do::OpenSnippet(id) => crate::snippet::open(st, id),
            Do::Search => chat::search(st),
            Do::Jump(ch, id) => chat::jump(st, &ch, id),
            Do::Pin(id, on) => chat::pin(st, id, on),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::state::State;
    use apiferry_core::{Auth, Collection, Item, ItemData, RequestData};
    use eframe::egui::{Context, RawInput};

    /// A state with one collection and request, using a temp config and data folder.
    pub(crate) fn state() -> State {
        let dir = std::env::temp_dir().join(format!("apiferry-native-test-{}", std::process::id()));
        std::env::set_var("APIFERRY_NATIVE_CONFIG", &dir);
        std::env::set_var("APIFERRY_NATIVE_DATA", &dir);
        let mut st = State::new(crate::net::Net::default(), vec![]);
        st.workspace_id = Some("w".into());
        st.collections.push(Collection {
            id: "c".into(),
            workspace_id: "w".into(),
            name: "Pets".into(),
            description: String::new(),
            auth: Auth::None,
            variables: vec![],
            pre_request_script: String::new(),
            test_script: String::new(),
            rev: 1,
            updated_by: String::new(),
            updated_at: 0,
        });
        st.items.push(Item {
            id: "r".into(),
            collection_id: "c".into(),
            parent_id: None,
            name: "List pets".into(),
            sort: 1.0,
            data: ItemData::Request(RequestData {
                method: "POST".into(),
                url: "https://h.test/pets".into(),
                ..Default::default()
            }),
            rev: 1,
            updated_by: String::new(),
            updated_at: 0,
        });
        st.reindex();
        st
    }

    fn msg(id: i64, who: &str, name: &str, at: i64, body: &str) -> ChatMessage {
        ChatMessage {
            id,
            channel_id: "g".into(),
            user_id: who.into(),
            user_name: name.into(),
            body: body.into(),
            at,
            ..Default::default()
        }
    }

    fn frames(st: &mut State, mut f: impl FnMut(&mut Ui, &mut State)) -> usize {
        let ctx = Context::default();
        crate::theme::apply(&ctx, crate::theme::ThemeKind::Dark);
        let mut drawn = 0;
        for _ in 0..3 {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 800.0))),
                ..Default::default()
            };
            let out = ctx.run_ui(input, |ui| f(ui, st));
            drawn += out.shapes.len();
            out.drop_without_applying_deltas();
        }
        drawn
    }

    #[test]
    fn the_chat_view_draws_channels_messages_cards_and_emoji() {
        let mut st = crate::chat::tests::chat_state();
        st.chat.open = true;
        let day = 86_400 * 20_000;
        if let Some(v) = st.chat.view.as_deref_mut() {
            v.msgs = vec![
                msg(1, "bo", "Bo", day, "Morning @Me Myself, the login changed"),
                msg(2, "bo", "Bo", day + 30, "second line, grouped 🚀 ✅ 中文"),
                ChatMessage {
                    card: Some(ChatCard {
                        kind: "request".into(),
                        id: "r".into(),
                        name: "List pets".into(),
                        method: "POST".into(),
                        ..Default::default()
                    }),
                    ..msg(3, "me", "Me Myself", day + 86_400, "I changed this request.")
                },
            ];
            v.channels.ready_mut().unwrap()[1].unread = 4;
            v.channels.ready_mut().unwrap()[1].mentions = 1;
            v.draft = "hey @B".into();
        }
        let drawn = frames(&mut st, |ui, st| {
            egui::Panel::left("l").show(ui, |ui| assert!(left_panel(ui, st)));
            egui::CentralPanel::no_frame().show(ui, |ui| assert!(center(ui, st)));
        });
        assert!(drawn > 50, "{drawn}");
        let v = st.chat.view.as_ref().unwrap();
        assert_eq!(v.heights.len(), 3, "every message on screen was measured");
        assert!(v.heights.values().all(|h| *h > 10.0));
    }

    #[test]
    fn only_messages_near_the_screen_are_laid_out() {
        let mut st = crate::chat::tests::chat_state();
        st.chat.open = true;
        if let Some(v) = st.chat.view.as_deref_mut() {
            v.msgs = (1..=200)
                .map(|i| msg(i, if i % 3 == 0 { "me" } else { "bo" }, "Bo", 1000 + i * 400, "a line of chat"))
                .collect();
        }
        frames(&mut st, |ui, st| {
            egui::CentralPanel::no_frame().show(ui, |ui| {
                center(ui, st);
            });
        });
        let measured = st.chat.view.as_ref().unwrap().heights.len();
        assert!(measured > 0 && measured < 100, "{measured} of 200 were laid out");
    }

    #[test]
    fn opening_at_the_bottom_still_draws_every_message() {
        // a huge scroll offset made every size NaN in release builds: nothing was drawn
        let mut st = crate::chat::tests::chat_state();
        st.chat.open = true;
        if let Some(v) = st.chat.view.as_deref_mut() {
            v.msgs = (1..=4)
                .map(|i| msg(i, if i % 2 == 0 { "u1" } else { "u2" }, "Ann", 1_797_139_861 + i * 30, "hello"))
                .collect();
            v.to_bottom = true;
        }
        frames(&mut st, |ui, st| {
            center(ui, st);
        });
        let v = st.chat.view.as_ref().unwrap();
        assert_eq!(v.heights.len(), 4);
        assert!(v.heights.values().all(|h| h.is_finite() && *h > 10.0), "{:?}", v.heights);
    }

    #[test]
    fn chat_stays_out_of_the_way_until_opened() {
        let mut st = state();
        assert!(st.chat.view.is_none() && !st.chat.open);
        frames(&mut st, |ui, st| {
            assert!(!left_panel(ui, st));
            assert!(!center(ui, st));
            rail(ui, st); // personal/local: no entry, nothing loaded
        });
        assert!(st.chat.view.is_none() && st.chat.unread.is_empty());
    }

    #[test]
    fn at_suggestions_and_highlights() {
        let people = vec![("a".to_string(), "Ann Lee".to_string()), ("b".to_string(), "Bo".to_string())];
        assert_eq!(suggest("hi @an", &people, "b"), vec![people[0].clone()]);
        assert!(suggest("mail me@an", &people, "b").is_empty());
        assert!(suggest("hi @Ann Lee ", &people, "b").is_empty());
        let job = body_job("@Ann Lee and @Bo, email x@y", &["Ann Lee".into(), "Bo".into()], "Bo");
        assert_eq!(job.text, "@Ann Lee and @Bo, email x@y");
        assert_eq!(
            job.sections
                .iter()
                .filter(|s| s.format.background != egui::Color32::TRANSPARENT)
                .count(),
            2
        );
    }
}

/// The shots build shows this message's Copy as just used (set by a screenshot step).
#[cfg(feature = "shots")]
pub static SHOT_COPIED: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

/// The shots build shows the attach menu open (set by a screenshot step).
#[cfg(feature = "shots")]
pub static SHOT_ATTACH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
