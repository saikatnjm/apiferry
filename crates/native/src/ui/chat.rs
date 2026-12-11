//! The Chat view: a rail entry with the unread count, the channel and direct message list in
//! the sidebar, and the conversation in the work area (day separators, messages grouped by
//! author, `@mentions` highlighted, request cards that open with a click, Enter to send).
//! Only the messages on screen are laid out; the rest keep their measured height.
use crate::chat::{self, View};
use crate::state::State;
use crate::team;
use crate::theme::{self, p};
use crate::ui;
use crate::ui::team::{avatar, badge};
use apiferry_core::{ChatCard, ChatChannel, ChatMessage};
use eframe::egui::text::{CCursor, CCursorRange, LayoutJob, TextFormat};
use eframe::egui::{self, pos2, vec2, Align, Align2, CornerRadius, Key, Rect, RichText, Sense, Stroke, Ui, UiBuilder};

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
}

/// The rail entry under the others, with the unread count (a team workspace only).
pub fn rail(ui: &mut Ui, st: &mut State) {
    chat::workspace_changed(st);
    if st.team.left.is_some() {
        st.chat.open = false;
    }
    if !chat::available(st) {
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
        let [n, m] = chat::unread_here(st);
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

/// The channel list in the sidebar. False when Chat isn't open (the sidebar draws its own).
pub fn left_panel(ui: &mut Ui, st: &mut State) -> bool {
    if !st.chat.open {
        return false;
    }
    chat::sync(st);
    let me = team::my_id(st);
    let can_edit = st.can_edit();
    let ws_name = st.workspace().map(|w| w.name.clone()).unwrap_or_default();
    let Some(mut v) = st.chat.view.take() else { return true };
    let mut todo = vec![];
    ui.horizontal(|ui| {
        ui.set_min_height(28.0);
        ui.label(RichText::new("Chat").color(p().text).strong());
        ui.label(RichText::new(ws_name).color(p().text_faint).small());
    });
    ui.add_space(4.0);
    egui::ScrollArea::vertical().id_salt("chat-left").auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        if !ui::team::loaded(ui, &v.channels) {
            return;
        }
        heading(ui, "Channels", can_edit.then_some("New channel"), || {
            v.new_channel = Some(String::new());
            v.rename = None;
        });
        let list: Vec<ChatChannel> = v.channels.ready().cloned().unwrap_or_default();
        for c in list.iter().filter(|c| c.members.is_empty() && !c.archived) {
            if v.rename.as_deref() == Some(c.id.as_str()) {
                name_box(ui, &mut v, &mut todo);
                continue;
            }
            let r = row(
                ui,
                &format!("# {}", c.name),
                None,
                v.current.as_ref() == Some(&c.id),
                c.unread,
                c.mentions,
            );
            if r.clicked() {
                todo.push(Do::Select(c.id.clone()));
            }
            if can_edit && c.name != "general" {
                r.context_menu(|ui| {
                    if ui::menu_item(ui, "edit", "Rename") {
                        v.rename = Some(c.id.clone());
                        v.new_channel = Some(c.name.clone());
                    }
                    if ui::menu_item(ui, "trash", "Archive") {
                        todo.push(Do::Archive(c.id.clone()));
                    }
                });
            }
        }
        if v.new_channel.is_some() && v.rename.is_none() {
            name_box(ui, &mut v, &mut todo);
        }
        ui.add_space(10.0);
        heading(ui, "Direct messages", None, || {});
        let people: Vec<(String, String)> = v.people.iter().filter(|(id, _)| *id != me).cloned().collect();
        if people.is_empty() {
            ui::team::hint(ui, "Nobody else is in this workspace yet.");
        }
        for (id, name) in people {
            let dm = list.iter().find(|c| c.members.contains(&id));
            let (n, m) = dm.map(|c| (c.unread, c.mentions)).unwrap_or_default();
            let on = dm.is_some_and(|c| v.current.as_ref() == Some(&c.id));
            if row(ui, &name, Some(&name), on, n, m).clicked() {
                todo.push(match dm {
                    Some(c) => Do::Select(c.id.clone()),
                    None => Do::Dm(id.clone()),
                });
            }
        }
    });
    st.chat.view = Some(v);
    run(st, todo);
    true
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

/// A channel or person row: selected bar, name (bold when unread), count.
fn row(ui: &mut Ui, label: &str, person: Option<&str>, on: bool, unread: i64, mentions: i64) -> egui::Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 28.0), Sense::click());
    if on || resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(theme::RADIUS), if on { p().raised } else { p().surface });
    }
    if on {
        ui.painter().rect_filled(
            Rect::from_min_size(pos2(rect.min.x, rect.min.y + 6.0), vec2(2.0, 16.0)),
            1.0,
            p().accent,
        );
    }
    let mut x = rect.min.x + 10.0;
    if let Some(name) = person {
        let c = pos2(x + 8.0, rect.center().y);
        ui.painter().circle_filled(c, 9.0, theme::alpha(p().accent2, 0.35));
        ui.painter()
            .text(c, Align2::CENTER_CENTER, initials(name), theme::body(8.5), p().text);
        x += 24.0;
    }
    let color = if unread > 0 || on { p().text } else { p().text_weak };
    let clip = Rect::from_min_max(pos2(x, rect.min.y), pos2(rect.max.x - 34.0, rect.max.y));
    ui.painter()
        .with_clip_rect(clip)
        .text(pos2(x, rect.center().y), Align2::LEFT_CENTER, label, theme::body(13.0), color);
    if unread > 0 {
        let at = pos2(rect.max.x - 16.0, rect.center().y);
        if mentions > 0 {
            ui.painter().circle_filled(at - vec2(22.0, 0.0), 3.0, p().warn);
        }
        badge(ui, at, unread);
    }
    let tip = match (unread, mentions) {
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
        ui.set_min_height(34.0);
        ui.label(RichText::new(&title).size(15.0).strong().color(p().text));
        let note = if archived {
            "archived: read only"
        } else if dm {
            "only the two of you see this"
        } else {
            "everyone in this workspace sees this"
        };
        ui.label(RichText::new(note).color(p().text_faint).small());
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
    messages(ui, v, &me, manage && !dm, todo);
}

/// Day separator text for a unix time.
fn day(at: i64) -> String {
    ui::day_label(at as u64 * 1000, crate::state::now_ms()).replace("0 days ago", "Today")
}

fn messages(ui: &mut Ui, v: &mut View, me: &str, manage: bool, todo: &mut Vec<Do>) {
    let w = ui.available_width();
    if (w - v.width).abs() > 1.0 {
        v.width = w;
        v.heights.clear();
    }
    let to_bottom = std::mem::take(&mut v.to_bottom);
    let anchor = v.anchor.take();
    let names: Vec<String> = v.people.iter().map(|(_, n)| n.clone()).collect();
    let my_name = v.people.iter().find(|(id, _)| id == me).map(|(_, n)| n.clone()).unwrap_or_default();
    let mut area = egui::ScrollArea::vertical()
        .id_salt(("chat-msgs", v.current.clone()))
        .auto_shrink([false, false])
        .stick_to_bottom(true);
    if to_bottom {
        area = area.vertical_scroll_offset(f32::MAX / 4.0);
    }
    area.show_viewport(ui, |ui, view| {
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
            let new_day = prev.is_none_or(|q| q.at.div_euclid(86_400) != m.at.div_euclid(86_400));
            let head = new_day || prev.is_none_or(|q| q.user_id != m.user_id || m.at - q.at > GROUP_S || q.card.is_some());
            let guess = if head { 52.0 } else { 24.0 } + if new_day { 30.0 } else { 0.0 } + if m.card.is_some() { 56.0 } else { 0.0 };
            let h = v.heights.get(&m.id).copied().unwrap_or(guess);
            let force = (to_bottom && i + 1 == n) || anchor == Some(m.id);
            let on_screen = y + h >= view.min.y - 200.0 && y <= view.max.y + 200.0;
            if on_screen || force {
                let r = Rect::from_min_size(pos2(origin.x, origin.y + y), vec2(w, 4000.0));
                let mut child = ui.new_child(UiBuilder::new().max_rect(r).id_salt(("chat-msg", m.id)));
                let id = m.id;
                draw_message(&mut child, v, i, new_day, head, me, &my_name, &names, manage, todo);
                let used = child.min_rect().height() + 2.0;
                v.heights.insert(id, used);
                let drawn = Rect::from_min_size(r.min, vec2(w, used));
                if anchor == Some(id) {
                    ui.scroll_to_rect(drawn, Some(Align::TOP));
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
}

#[allow(clippy::too_many_arguments)]
fn draw_message(
    ui: &mut Ui,
    v: &mut View,
    i: usize,
    new_day: bool,
    head: bool,
    me: &str,
    my_name: &str,
    names: &[String],
    manage: bool,
    todo: &mut Vec<Do>,
) {
    let m: ChatMessage = v.msgs[i].clone();
    if new_day {
        ui.add_space(6.0);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
        let label = day(m.at);
        let tw = 9.0 * label.len() as f32 * 0.62 + 20.0;
        ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0, p().border));
        let pill = Rect::from_center_size(r.center(), vec2(tw, 18.0));
        ui.painter().rect_filled(pill, 9.0, p().surface);
        ui.painter()
            .rect_stroke(pill, 9.0, Stroke::new(1.0, p().border), egui::StrokeKind::Inside);
        ui.painter()
            .text(pill.center(), Align2::CENTER_CENTER, label, theme::body(11.0), p().text_weak);
        ui.add_space(4.0);
    }
    if head {
        ui.add_space(8.0);
    }
    let w = ui.available_width();
    let hover_rect = Rect::from_min_size(ui.cursor().min, vec2(w, 22.0));
    let hovered = ui.rect_contains_pointer(Rect::from_min_size(ui.cursor().min, vec2(w, if head { 44.0 } else { 22.0 })));
    let mine = m.user_id == me;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        if head {
            avatar(ui, &m.user_name);
        } else {
            ui.add_space(24.0);
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            if head {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&m.user_name).strong().color(p().text));
                    let edited = if m.edited_at > 0 { " · edited" } else { "" };
                    ui.label(
                        RichText::new(format!("{}{edited}", team::ago(m.at, team::now_s())))
                            .color(p().text_faint)
                            .small(),
                    )
                    .on_hover_text(team::date(m.at));
                });
            }
            let mut cancel = false;
            match &mut v.editing {
                Some((id, text)) if *id == m.id => {
                    ui.add(egui::TextEdit::multiline(text).desired_rows(2).desired_width(f32::INFINITY));
                    ui.horizontal(|ui| {
                        if ui::team::accent_if(ui, !text.trim().is_empty(), "Save") {
                            todo.push(Do::SaveEdit);
                        }
                        cancel = ui::button(ui, "Cancel").clicked();
                    });
                }
                _ => {
                    if !m.body.is_empty() {
                        ui.add(egui::Label::new(body_job(&m.body, names, my_name)).wrap());
                    }
                    if !head && m.edited_at > 0 && m.body.is_empty() {
                        ui.label(RichText::new("edited").color(p().text_faint).small());
                    }
                }
            }
            if cancel {
                v.editing = None;
            }
            if let Some(c) = &m.card {
                if card(ui, c, m.id).clicked() {
                    todo.push(Do::Open(c.clone()));
                }
            }
        });
    });
    // actions on hover, at the right of the first line
    let can_delete = mine || manage;
    if (hovered || v.deleting == Some(m.id)) && v.editing.is_none() && (mine || can_delete) {
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(hover_rect)
                .layout(egui::Layout::right_to_left(Align::Center)),
        );
        if can_delete {
            let label = if v.deleting == Some(m.id) {
                "Delete for everyone?"
            } else {
                "Delete"
            };
            if child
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
        }
        if mine
            && child
                .add(egui::Button::new(RichText::new("Edit").color(p().accent).small()).frame(false))
                .clicked()
        {
            v.editing = Some((m.id, m.body.clone()));
        }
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
            ui.set_max_width(420.0);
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
                    _ => {
                        crate::icons::icon(ui, "folder", 14.0, p().text_weak);
                    }
                }
                ui.vertical(|ui| {
                    ui.label(RichText::new(&c.name).strong().color(p().text));
                    let kind = match c.kind.as_str() {
                        "request" => "Request",
                        "collection" => "Collection",
                        "environment" => "Environment",
                        _ => "Folder",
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

fn composer(ui: &mut Ui, st: &State, v: &mut View, title: &str, todo: &mut Vec<Do>) {
    let me = team::my_id(st);
    let id = egui::Id::unique("chat-composer-text");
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
    if let Some(c) = v.card.clone() {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Attached:").color(p().text_faint).small());
            let label = if c.method.is_empty() {
                c.name.clone()
            } else {
                format!("{} {}", c.method, c.name)
            };
            ui.label(RichText::new(label).color(p().text).small());
            if ui::icon_button(ui, "close", "Remove").clicked() {
                v.card = None;
            }
        });
    }
    let r = ui.add(
        egui::TextEdit::multiline(&mut v.draft)
            .id(id)
            .hint_text(format!(
                "Message {title}   (Enter to send, Shift+Enter for a new line, @ to mention)"
            ))
            .desired_rows(2)
            .desired_width(f32::INFINITY),
    );
    if std::mem::take(&mut v.focus) {
        r.request_focus();
    }
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let attach = ui::icon_button(ui, "plus", "Attach a request, collection or environment");
        egui::Popup::menu(&attach).show(|ui| {
            ui.set_max_height(320.0);
            egui::ScrollArea::vertical().show(ui, |ui| {
                let mut any = false;
                for t in st.tabs.iter() {
                    let Some(it) = t.item_id.as_ref().and_then(|i| st.item(i)) else {
                        continue;
                    };
                    any = true;
                    if ui::menu_item(ui, "send", &format!("Request: {}", it.name)) {
                        v.card = Some(item_card(it));
                    }
                }
                for c in &st.collections {
                    any = true;
                    if ui::menu_item(ui, "collection", &format!("Collection: {}", c.name)) {
                        v.card = Some(ChatCard {
                            kind: "collection".into(),
                            id: c.id.clone(),
                            name: c.name.clone(),
                            method: String::new(),
                        });
                    }
                }
                for e in &st.envs {
                    any = true;
                    if ui::menu_item(ui, "env", &format!("Environment: {}", e.name)) {
                        v.card = Some(ChatCard {
                            kind: "environment".into(),
                            id: e.id.clone(),
                            name: e.name.clone(),
                            method: String::new(),
                        });
                    }
                }
                if !any {
                    ui.label(RichText::new("Nothing to attach yet").color(p().text_faint));
                }
            });
        });
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            let can = !v.draft.trim().is_empty() || v.card.is_some();
            if ui::team::accent_if(ui, can, "Send") && can {
                todo.push(Do::Send);
            }
        });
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
            Do::Open(c) => open_card(st, c),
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
        let dir = std::env::temp_dir().join(format!("apiferry-native-headless-{}", std::process::id()));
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
