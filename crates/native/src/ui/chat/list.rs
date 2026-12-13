//! The chat list in the sidebar: **Channels**, a divider, then **Direct messages**, each newest
//! first under a header that folds (with its count, and the unread total while folded).
//! Made for hundreds of each: the rows have fixed heights, so only those on screen are drawn.
use super::{chat_row, Do, Entry};
use crate::chat::View;
use crate::theme::{self, p};
use crate::ui;
use apiferry_core::ChatChannel;
use eframe::egui::{self, pos2, vec2, Align2, Rect, Sense, Stroke, Ui, UiBuilder};
use std::collections::HashMap;

const HEAD_H: f32 = 30.0;
const ROW_H: f32 = 58.0;
const EMPTY_H: f32 = 28.0;

enum Row {
    /// Section 0 (channels) or 1 (direct messages): its title, how many, unread in it.
    Head(usize, &'static str, usize, i64),
    Item(usize, usize),
    /// Nothing in a section (or nothing matches the search).
    Empty(&'static str),
}

impl Row {
    fn height(&self) -> f32 {
        match self {
            Row::Head(..) => HEAD_H,
            Row::Item(..) => ROW_H,
            Row::Empty(_) => EMPTY_H,
        }
    }
}

/// Channels and people as list entries, each section sorted newest first (people you never
/// talked to after, by name).
fn entries(v: &View, me: &str) -> [Vec<Entry>; 2] {
    let list: &[ChatChannel] = v.channels.ready().map(|l| l.as_slice()).unwrap_or(&[]);
    let my_name = v.people.iter().find(|(p, _)| p == me).map(|(_, n)| n.as_str()).unwrap_or("");
    let line = |c: &ChatChannel| {
        if c.last_body.is_empty() {
            String::new()
        } else if c.last_user == my_name {
            format!("You: {}", c.last_body)
        } else if c.members.is_empty() {
            format!("{}: {}", c.last_user, c.last_body)
        } else {
            c.last_body.clone()
        }
    };
    let mut channels: Vec<Entry> = list
        .iter()
        .filter(|c| c.members.is_empty() && !c.archived)
        .map(|c| Entry {
            channel: Some(c.id.clone()),
            person: None,
            title: format!("# {}", c.name),
            preview: line(c),
            at: c.last_at,
            unread: c.unread,
            mentions: c.mentions,
            named: c.name != "general",
        })
        .collect();
    // each person's direct message, found once (not once per person per channel)
    let mut dm_of: HashMap<&str, &ChatChannel> = HashMap::new();
    for c in list.iter().filter(|c| !c.members.is_empty()) {
        if let Some(other) = c.members.iter().find(|m| *m != me) {
            dm_of.insert(other.as_str(), c);
        }
    }
    let mut dms: Vec<Entry> = v
        .people
        .iter()
        .filter(|(id, _)| id != me)
        .map(|(id, name)| {
            let dm = dm_of.get(id.as_str()).copied();
            Entry {
                channel: dm.map(|c| c.id.clone()),
                person: Some(id.clone()),
                title: name.clone(),
                preview: dm.map(line).unwrap_or_default(),
                at: dm.map(|c| c.last_at).unwrap_or(0),
                unread: dm.map(|c| c.unread).unwrap_or(0),
                mentions: dm.map(|c| c.mentions).unwrap_or(0),
                named: false,
            }
        })
        .collect();
    let order = |a: &Entry, b: &Entry| b.at.cmp(&a.at).then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
    channels.sort_by(order);
    dms.sort_by(order);
    [channels, dms]
}

/// Draw the list (the name box for a new or renamed channel goes above it).
pub(super) fn draw(ui: &mut Ui, v: &mut View, me: &str, can_edit: bool, todo: &mut Vec<Do>) {
    let fold_id = egui::Id::unique("chat-list-folded");
    let mut folded: [bool; 2] = ui.data(|d| d.get_temp(fold_id)).unwrap_or_default();
    let sections = entries(v, me);
    let q = v.search.trim().to_lowercase();
    let searching = !q.is_empty();
    let mut rows = vec![];
    for (s, (title, empty)) in [
        ("Channels", "No channels yet."),
        ("Direct messages", "Nobody else is in this team yet."),
    ]
    .into_iter()
    .enumerate()
    {
        let shown: Vec<usize> = (0..sections[s].len())
            .filter(|&i| !searching || sections[s][i].title.to_lowercase().contains(&q))
            .collect();
        let unread = sections[s].iter().map(|e| e.unread).sum();
        rows.push(Row::Head(s, title, sections[s].len(), unread));
        // a search shows what matches, folded or not
        if folded[s] && !searching {
            continue;
        }
        if shown.is_empty() {
            rows.push(Row::Empty(if searching { "No match." } else { empty }));
        }
        rows.extend(shown.into_iter().map(|i| Row::Item(s, i)));
    }
    let total: f32 = rows.iter().map(Row::height).sum();
    let now = crate::team::now_s();
    egui::ScrollArea::vertical()
        .id_salt("chat-left")
        .auto_shrink(false)
        .show_viewport(ui, |ui, view| {
            let w = ui.available_width();
            let origin = ui.max_rect().min;
            ui.allocate_space(vec2(w, total));
            let mut y = 0.0;
            for row in &rows {
                let h = row.height();
                let top = y;
                y += h;
                if top + h < view.min.y || top > view.max.y {
                    continue;
                }
                let rect = Rect::from_min_size(origin + vec2(0.0, top), vec2(w, h));
                ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| match *row {
                    Row::Head(s, title, n, unread) => {
                        if head(ui, s, title, n, unread, folded[s] && !searching) {
                            folded[s] = !folded[s];
                        }
                    }
                    Row::Empty(text) => {
                        ui.add_space(4.0);
                        ui::team::hint(ui, text);
                    }
                    Row::Item(s, i) => item(ui, v, &sections[s][i], now, can_edit, todo),
                });
            }
        });
    ui.data_mut(|d| d.insert_temp(fold_id, folded));
}

/// A section header: a divider above Direct messages, ▸/▾, the title, the count, and the unread
/// total while folded. True when clicked (fold or unfold).
fn head(ui: &mut Ui, s: usize, title: &str, n: usize, unread: i64, folded: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), HEAD_H), Sense::click());
    let painter = ui.painter();
    if s > 0 {
        let y = rect.min.y + 3.0;
        painter.line_segment([pos2(rect.min.x + 4.0, y), pos2(rect.max.x - 4.0, y)], Stroke::new(1.0, p().border));
    }
    let mid = rect.center().y + 2.0;
    let color = if resp.hovered() { p().text } else { p().text_weak };
    let icon = if folded { "chevron-right" } else { "chevron-down" };
    ui::icon_at(
        ui,
        icon,
        Rect::from_center_size(pos2(rect.min.x + 12.0, mid), vec2(12.0, 12.0)),
        color,
    );
    let g = ui.painter().layout_no_wrap(title.to_uppercase(), theme::body(11.0), color);
    let tw = g.size().x;
    ui.painter().galley(pos2(rect.min.x + 24.0, mid - g.size().y / 2.0), g, color);
    ui.painter().text(
        pos2(rect.min.x + 30.0 + tw, mid),
        Align2::LEFT_CENTER,
        n.to_string(),
        theme::body(11.0),
        p().text_faint,
    );
    if folded && unread > 0 {
        crate::ui::team::badge(ui, pos2(rect.max.x - 20.0, mid), unread);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(if folded { "Show" } else { "Hide" })
        .clicked()
}

/// One conversation row, with Rename / Archive on right-click for channels.
fn item(ui: &mut Ui, v: &mut View, e: &Entry, now: i64, can_edit: bool, todo: &mut Vec<Do>) {
    let on = e.channel.is_some() && v.current.as_deref() == e.channel.as_deref();
    let r = chat_row(ui, e, on, now);
    if r.clicked() {
        match (&e.channel, &e.person) {
            (Some(c), _) => todo.push(Do::Select(c.clone())),
            (None, Some(p)) => todo.push(Do::Dm(p.clone())),
            _ => {}
        }
    }
    if can_edit && e.named {
        let id = e.channel.clone().unwrap_or_default();
        r.context_menu(|ui| {
            if ui::menu_item(ui, "edit", "Rename") {
                v.rename = Some(id.clone());
                v.new_channel = Some(e.title.trim_start_matches("# ").to_string());
            }
            if ui::menu_item(ui, "trash", "Archive") {
                todo.push(Do::Archive(id.clone()));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::team::Load;

    #[test]
    fn hundreds_of_channels_and_people_sort_into_two_sections() {
        let mut v = View::default();
        let mut list = vec![];
        for i in 0..150 {
            list.push(ChatChannel {
                id: format!("c{i}"),
                name: format!("ch{i}"),
                last_at: i,
                ..Default::default()
            });
            list.push(ChatChannel {
                id: format!("d{i}"),
                members: vec!["me".into(), format!("p{i}")],
                last_at: 1000 + i,
                ..Default::default()
            });
        }
        v.channels = Load::Ready(list);
        v.people = (0..150).map(|i| (format!("p{i}"), format!("Person {i}"))).collect();
        v.people.push(("me".into(), "Me".into()));
        v.people.push(("new".into(), "Aaron New".into()));
        let [channels, dms] = entries(&v, "me");
        assert_eq!(channels.len(), 150);
        assert_eq!(channels[0].channel.as_deref(), Some("c149"), "newest channel first");
        assert_eq!(dms.len(), 151, "everyone but me");
        assert_eq!(dms[0].channel.as_deref(), Some("d149"), "newest conversation first");
        assert_eq!(dms[150].person.as_deref(), Some("new"), "never talked to: last");
    }
}
