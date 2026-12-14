//! The left side (port of crates/web/src/sidebar.rs): the icon rail (Collections, Environments,
//! History) and the panel next to it, with its "+" and "..." buttons, a filter box, the
//! collection tree (folders, method badges, saved examples, right-click menus, drag and drop),
//! the environment list and the request history. Clicking a collection or folder opens its
//! overview; Ctrl+click opens a request in a new tab.
use crate::state::{now_ms, ConfirmAction, Modal, Panel, State};
use crate::theme::{self, p};
use crate::ui;
use apiferry_core::ItemData;
use eframe::egui::{self, pos2, vec2, Align2, Color32, CornerRadius, Rect, Response, RichText, Sense, Stroke, Ui};
use std::collections::HashSet;

/// Something the person did in the sidebar; done after drawing.
enum Act {
    Open(String, bool),
    Toggle(String),
    /// Open a collection's or folder's overview (preview or for good), expanding it.
    Overview(String, bool),
    /// Show a saved example of a request (its index) in the request's tab.
    OpenExample(String, usize),
    DeleteExample(String, usize),
    Move {
        id: String,
        collection: String,
        parent: Option<String>,
        before: Option<String>,
    },
    AddRequest(String, Option<String>),
    AddFolder(String, Option<String>),
    Rename(&'static str, String, String),
    Duplicate(String),
    DuplicateCollection(String),
    Export(&'static str, String, String),
    Delete(ConfirmAction, String, String),
    Run(String, Option<String>),
    Import,
    OpenGlobals,
    NewCollection,
    NewEnv,
    OpenEnv(String),
    SetEnv(Option<String>),
    OpenHistory(usize),
    ClearHistory,
    Cookies,
    Team(ui::team::Act),
    /// Star or unstar a collection.
    Star(String),
}

/// Dragged sidebar item (its id).
#[derive(Clone)]
struct DragItem(String);

/// The narrow icon column on the far left.
pub fn rail(ui: &mut Ui, st: &mut State) {
    ui.vertical_centered(|ui| {
        ui.add_space(8.0);
        for (panel, icon, label) in [
            (Panel::Collections, "collection", "Collections"),
            (Panel::Environments, "env", "Environments"),
            (Panel::History, "history", "History"),
        ] {
            let on = st.panel == panel && !st.settings.sidebar_hidden && st.team.left.is_none() && !st.chat.open;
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
            ui::icon_at(
                ui,
                icon,
                Rect::from_center_size(pos2(rect.center().x, rect.min.y + 18.0), vec2(18.0, 18.0)),
                color,
            );
            ui.painter().text(
                pos2(rect.center().x, rect.min.y + 38.0),
                Align2::CENTER_CENTER,
                label,
                theme::body(9.5),
                color,
            );
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                if st.team.left.take().is_some() | std::mem::take(&mut st.chat.open) {
                    st.panel = panel;
                    st.settings.sidebar_hidden = false;
                } else if st.panel == panel {
                    st.settings.sidebar_hidden = !st.settings.sidebar_hidden;
                } else {
                    st.panel = panel;
                    st.settings.sidebar_hidden = false;
                }
                st.settings.save();
            }
        }
    });
    ui::team::rail(ui, st);
    ui::chat::rail(ui, st);
}

/// The panel: title row, filter, and the list of the chosen kind.
pub fn panel(ui: &mut Ui, st: &mut State) {
    if ui::team::left_panel(ui, st) || ui::chat::left_panel(ui, st) {
        return;
    }
    let mut acts = vec![];
    title_row(ui, st, &mut acts);
    ui.add_space(4.0);
    ui.add(
        egui::TextEdit::singleline(&mut st.filter)
            .hint_text(match st.panel {
                Panel::Collections => "Search collections",
                Panel::Environments => "Search environments",
                Panel::History => "Search history",
            })
            .desired_width(f32::INFINITY),
    );
    ui.add_space(6.0);
    egui::ScrollArea::vertical()
        .id_salt("side-scroll")
        .auto_shrink(false)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            match st.panel {
                Panel::Collections => collections(ui, st, &mut acts),
                Panel::Environments => environments(ui, st, &mut acts),
                Panel::History => history(ui, st, &mut acts),
            }
        });
    for a in acts {
        match a {
            Act::Import => ui::import::open(st),
            Act::Export(kind, id, name) => ui::filepick::open(
                ui.ctx(),
                ui::filepick::FilePick::save_file(
                    ui::filepick::Purpose::Export { kind, id },
                    "Export to a file",
                    &ui::filepick::export_name(kind, &name),
                ),
            ),
            a => run(st, a),
        }
    }
}

fn title_row(ui: &mut Ui, st: &State, acts: &mut Vec<Act>) {
    ui.horizontal(|ui| {
        ui.set_min_height(28.0);
        let title = match st.panel {
            Panel::Collections => "Collections",
            Panel::Environments => "Environments",
            Panel::History => "History",
        };
        ui.label(RichText::new(title).color(p().text).strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let more = ui::icon_button(ui, "more", "More");
            egui::Popup::menu(&more).show(|ui| match st.panel {
                Panel::History => {
                    if ui::menu_item(ui, "trash", "Clear all history") {
                        acts.push(Act::ClearHistory);
                    }
                }
                Panel::Collections => {
                    if ui::menu_item(ui, "plus", "New collection") {
                        acts.push(Act::NewCollection);
                    }
                    if ui::menu_item(ui, "cookie", "Cookies") {
                        acts.push(Act::Cookies);
                    }
                    if ui::menu_item(ui, "import", "Import...") {
                        acts.push(Act::Import);
                    }
                }
                Panel::Environments => {
                    if ui::menu_item(ui, "plus", "New environment") {
                        acts.push(Act::NewEnv);
                    }
                    if st.active_env.is_some() && ui::menu_item(ui, "close", "Use no environment") {
                        acts.push(Act::SetEnv(None));
                    }
                }
            });
            if st.panel == Panel::Collections && ui::icon_button(ui, "import", "Import (Ctrl+O)").clicked() {
                acts.push(Act::Import);
            }
            if st.panel != Panel::History
                && ui::icon_button(
                    ui,
                    "plus",
                    if st.panel == Panel::Collections {
                        "New collection"
                    } else {
                        "New environment"
                    },
                )
                .clicked()
            {
                acts.push(if st.panel == Panel::Collections {
                    Act::NewCollection
                } else {
                    Act::NewEnv
                });
            }
        });
    });
}

/// A full-width row; returns its rect and response. Painted background: selected or hovered.
fn row(ui: &mut Ui, selected: bool, drag: bool) -> (Rect, Response) {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, theme::ROW_H), if drag { Sense::click_and_drag() } else { Sense::click() });
    if selected {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), theme::alpha(p().accent, 0.14));
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), p().raised);
    }
    (rect, resp)
}

fn row_text(ui: &Ui, rect: Rect, x: f32, text: &str, color: Color32, italic: bool) {
    let mut font = theme::body(13.0);
    if italic {
        font.size = 12.5;
    }
    let clip = Rect::from_min_max(pos2(x, rect.min.y), pos2(rect.max.x - 28.0, rect.max.y));
    // a long name ends in … in the room there is, instead of being cut mid-letter
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(clip.width().max(1.0));
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let at = pos2(x, rect.center().y - galley.size().y / 2.0);
    ui.painter().with_clip_rect(clip).galley(at, galley, color);
}

fn chevron(ui: &Ui, x: f32, rect: Rect, open: bool) {
    ui::icon_at(
        ui,
        if open { "chevron-down" } else { "chevron-right" },
        Rect::from_center_size(pos2(x + 6.0, rect.center().y), vec2(12.0, 12.0)),
        p().text_faint,
    );
}

/// The "..." button that appears on a hovered row; it opens the same menu as a right click.
fn more_button(ui: &mut Ui, rect: Rect, id: egui::Id, show: bool) -> Option<Response> {
    let r = Rect::from_center_size(pos2(rect.max.x - 14.0, rect.center().y), vec2(22.0, 20.0));
    let resp = ui.interact(r, id, Sense::click());
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp));
    if show || open || resp.hovered() {
        if resp.hovered() {
            ui.painter().rect_filled(r, CornerRadius::same(theme::RADIUS_SM), p().border);
        }
        ui::icon_at(ui, "more", r.shrink(3.0), p().text_weak);
        return Some(resp);
    }
    None
}

/// The star left of a collection's "more" button: filled while starred (always shown), an
/// outline on hover to add one. True when clicked.
fn star_button(ui: &mut Ui, rect: Rect, id: &str, on: bool, row_hovered: bool) -> bool {
    let r = Rect::from_center_size(pos2(rect.max.x - 38.0, rect.center().y), vec2(20.0, 20.0));
    let resp = ui.interact(r, egui::Id::unique(("cstar", id)), Sense::click());
    if !(on || row_hovered || resp.hovered()) {
        return false;
    }
    let resp = resp.on_hover_text(if on {
        "Unstar (starred collections are listed first)"
    } else {
        "Star: list it first"
    });
    let c = r.center();
    let points: Vec<egui::Pos2> = (0..10)
        .map(|i| {
            let a = std::f32::consts::PI * (i as f32 / 5.0) - std::f32::consts::FRAC_PI_2;
            let rad = if i % 2 == 0 { 6.5 } else { 2.7 };
            pos2(c.x + rad * a.cos(), c.y + rad * a.sin())
        })
        .collect();
    let color = if on || resp.hovered() { p().text } else { p().text_faint };
    if on {
        // a star isn't convex: fill it as a pentagon plus its five points
        let inner: Vec<egui::Pos2> = points.iter().skip(1).step_by(2).copied().collect();
        ui.painter().add(egui::Shape::convex_polygon(inner.clone(), color, Stroke::NONE));
        for k in 0..5 {
            let tip = points[2 * k];
            let (a, b) = (points[(2 * k + 9) % 10], points[2 * k + 1]);
            ui.painter().add(egui::Shape::convex_polygon(vec![a, tip, b], color, Stroke::NONE));
        }
    } else {
        ui.painter().add(egui::Shape::closed_line(points, Stroke::new(1.2, color)));
    }
    resp.clicked()
}

/// Requests whose name or URL matches the filter, with their folders and collections.
fn visible_ids(st: &State) -> Option<HashSet<String>> {
    let q = st.filter.trim().to_lowercase();
    if q.is_empty() {
        return None;
    }
    let mut set = HashSet::new();
    for c in &st.collections {
        if c.name.to_lowercase().contains(&q) {
            set.insert(c.id.clone());
        }
    }
    for it in &st.items {
        let url = match &it.data {
            ItemData::Request(r) => r.url.to_lowercase(),
            ItemData::Folder(_) => String::new(),
        };
        if it.name.to_lowercase().contains(&q) || url.contains(&q) || set.contains(&it.collection_id) {
            set.insert(it.id.clone());
            set.insert(it.collection_id.clone());
            let mut cur = it.parent_id.clone();
            while let Some(pid) = cur {
                if !set.insert(pid.clone()) {
                    break;
                }
                cur = st.item(&pid).and_then(|i| i.parent_id.clone());
            }
        }
    }
    Some(set)
}

fn collections(ui: &mut Ui, st: &State, acts: &mut Vec<Act>) {
    if st.collections.is_empty() {
        if st.loading {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| ui.add(egui::Spinner::new().color(p().accent)));
            return;
        }
        if ui::empty_state(
            ui,
            "collection",
            "Create a collection for your requests",
            "A collection lets you group related requests and easily set common authorization, scripts, and variables.",
            Some("Create Collection"),
        ) {
            acts.push(Act::NewCollection);
        }
        return;
    }
    let visible = visible_ids(st);
    // starred collections first, each group in its usual order
    let starred = |id: &String| st.settings.starred.contains(id);
    let order = st
        .collections
        .iter()
        .filter(|c| starred(&c.id))
        .chain(st.collections.iter().filter(|c| !starred(&c.id)));
    for c in order {
        if visible.as_ref().is_some_and(|v| !v.contains(&c.id)) {
            continue;
        }
        let open = visible.is_some() || st.expanded.contains(&c.id);
        let (rect, resp) = row(ui, false, false);
        chevron(ui, rect.min.x + 6.0, rect, open);
        ui::icon_at(
            ui,
            "collection",
            Rect::from_center_size(pos2(rect.min.x + 30.0, rect.center().y), vec2(14.0, 14.0)),
            p().text_weak,
        );
        row_text(ui, rect, rect.min.x + 44.0, &c.name, p().text, false);
        let more = more_button(ui, rect, egui::Id::unique(("cmore", &c.id)), resp.hovered());
        if star_button(ui, rect, &c.id, starred(&c.id), resp.hovered()) {
            acts.push(Act::Star(c.id.clone()));
        }
        node_click(ui, &resp, rect.min.x + 20.0, &c.id, acts);
        drop_target(ui, &resp, rect, acts, |_, _| (c.id.clone(), None, None), true);
        let menu = |ui: &mut Ui, acts: &mut Vec<Act>| collection_menu(ui, acts, &c.id, &c.name);
        if let Some(m) = more {
            egui::Popup::menu(&m).show(|ui| menu(ui, acts));
        }
        resp.context_menu(|ui| menu(ui, acts));
        if open {
            let before = acts.len();
            children(ui, st, &format!("c:{}", c.id), 1, &c.id, acts, visible.as_ref());
            if acts.len() == before && st.children.get(&format!("c:{}", c.id)).is_none_or(|v| v.is_empty()) {
                ui.horizontal(|ui| {
                    ui.add_space(44.0);
                    ui.label(RichText::new("This collection is empty.").color(p().text_faint).small());
                    if ui::link(ui, "Add a request").clicked() {
                        acts.push(Act::AddRequest(c.id.clone(), None));
                    }
                });
            }
        }
    }
}

fn collection_menu(ui: &mut Ui, acts: &mut Vec<Act>, id: &str, name: &str) {
    if ui::menu_item(ui, "plus", "Add request") {
        acts.push(Act::AddRequest(id.into(), None));
    }
    if ui::menu_item(ui, "folder", "Add folder") {
        acts.push(Act::AddFolder(id.into(), None));
    }
    if ui::menu_item(ui, "runner", "Run collection") {
        acts.push(Act::Run(id.into(), None));
    }
    ui.separator();
    if ui::menu_item(ui, "edit", "Rename") {
        acts.push(Act::Rename("collection", id.into(), name.into()));
    }
    if ui::menu_item(ui, "copy", "Duplicate") {
        acts.push(Act::DuplicateCollection(id.into()));
    }
    if ui::menu_item(ui, "export", "Export") {
        acts.push(Act::Export("collection", id.into(), name.into()));
    }
    if let Some(a) = ui::team::collection_menu(ui, id) {
        acts.push(Act::Team(a));
    }
    ui.separator();
    if ui::menu_item(ui, "trash", "Delete") {
        acts.push(Act::Delete(
            ConfirmAction::DeleteCollection(id.into()),
            "Delete collection?".into(),
            format!("\"{name}\" and every request in it will be deleted for everyone in the workspace."),
        ));
    }
}

/// Highlight a drop over this row and turn a release into a move. `place(above, into)` says
/// where an item dropped here goes: (collection, parent, before).
fn drop_target(
    ui: &Ui,
    resp: &Response,
    rect: Rect,
    acts: &mut Vec<Act>,
    place: impl Fn(bool, bool) -> (String, Option<String>, Option<String>),
    container: bool,
) {
    let Some(pos) = ui.ctx().pointer_hover_pos() else { return };
    if resp.dnd_hover_payload::<DragItem>().is_some() {
        let above = pos.y < rect.center().y;
        if container {
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(theme::RADIUS_SM),
                Stroke::new(1.5, p().accent),
                egui::StrokeKind::Inside,
            );
        } else {
            let y = if above { rect.min.y } else { rect.max.y };
            ui.painter().hline(rect.x_range(), y, Stroke::new(2.0, p().accent));
        }
    }
    if let Some(dragged) = resp.dnd_release_payload::<DragItem>() {
        let above = pos.y < rect.center().y;
        let (collection, parent, before) = place(above, container);
        acts.push(Act::Move {
            id: dragged.0.clone(),
            collection,
            parent,
            before,
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn children(ui: &mut Ui, st: &State, key: &str, depth: usize, cid: &str, acts: &mut Vec<Act>, visible: Option<&HashSet<String>>) {
    let Some(list) = st.children.get(key) else { return };
    for &i in list {
        let it = &st.items[i];
        if visible.is_some_and(|v| !v.contains(&it.id)) {
            continue;
        }
        let x = 6.0 + depth as f32 * 14.0;
        let selected =
            st.selected.as_deref() == Some(it.id.as_str()) && st.active_tab().and_then(|t| t.item_id.as_deref()) == Some(it.id.as_str());
        let (rect, resp) = row(ui, selected, true);
        resp.dnd_set_drag_payload(DragItem(it.id.clone()));
        let x0 = rect.min.x + x;
        match &it.data {
            ItemData::Folder(_) => {
                let open = visible.is_some() || st.expanded.contains(&it.id);
                chevron(ui, x0, rect, open);
                ui::icon_at(
                    ui,
                    if open { "folder-open" } else { "folder" },
                    Rect::from_center_size(pos2(x0 + 24.0, rect.center().y), vec2(14.0, 14.0)),
                    p().text_weak,
                );
                row_text(ui, rect, x0 + 38.0, &it.name, p().text, false);
                node_click(ui, &resp, x0 + 14.0, &it.id, acts);
                let id = it.id.clone();
                drop_target(ui, &resp, rect, acts, |_, _| (cid.to_string(), Some(id.clone()), None), true);
                let more = more_button(ui, rect, egui::Id::unique(("imore", &it.id)), resp.hovered());
                let menu = |ui: &mut Ui, acts: &mut Vec<Act>| folder_menu(ui, acts, cid, &it.id, &it.name);
                if let Some(m) = more {
                    egui::Popup::menu(&m).show(|ui| menu(ui, acts));
                }
                resp.context_menu(|ui| menu(ui, acts));
                if open {
                    children(ui, st, &it.id, depth + 1, cid, acts, visible);
                }
            }
            ItemData::Request(r) => {
                let ex_open = !r.examples.is_empty() && st.expanded.contains(&format!("ex:{}", it.id));
                if !r.examples.is_empty() {
                    chevron(ui, x0 + 2.0, rect, ex_open);
                }
                let short = theme::method_short(&r.method);
                ui.painter().text(
                    pos2(x0 + 16.0, rect.center().y),
                    Align2::LEFT_CENTER,
                    short,
                    theme::mono(10.5),
                    theme::method_color(&r.method),
                );
                let preview = st.tabs.iter().any(|t| t.preview && t.item_id.as_deref() == Some(it.id.as_str()));
                row_text(
                    ui,
                    rect,
                    x0 + 58.0,
                    &it.name,
                    if selected {
                        p().text
                    } else {
                        theme::mix(p().text, p().text_weak, 0.25)
                    },
                    preview,
                );
                let on_chevron = !r.examples.is_empty() && resp.interact_pointer_pos().is_some_and(|p| p.x < x0 + 14.0);
                let ctrl = ui.input(|i| i.modifiers.command);
                if resp.clicked() && on_chevron {
                    acts.push(Act::Toggle(format!("ex:{}", it.id)));
                } else if resp.double_clicked() || resp.clicked() && ctrl {
                    acts.push(Act::Open(it.id.clone(), false));
                } else if resp.clicked() {
                    acts.push(Act::Open(it.id.clone(), true));
                }
                let (id, parent) = (it.id.clone(), it.parent_id.clone());
                let next = st.next_sibling(&it.id);
                drop_target(
                    ui,
                    &resp,
                    rect,
                    acts,
                    |above, _| (cid.to_string(), parent.clone(), if above { Some(id.clone()) } else { next.clone() }),
                    false,
                );
                let more = more_button(ui, rect, egui::Id::unique(("imore", &it.id)), resp.hovered());
                let menu = |ui: &mut Ui, acts: &mut Vec<Act>| request_menu(ui, acts, &it.id, &it.name);
                if let Some(m) = more {
                    egui::Popup::menu(&m).show(|ui| menu(ui, acts));
                }
                resp.context_menu(|ui| menu(ui, acts));
                if ex_open {
                    examples(ui, &it.id, &r.examples, x0, acts);
                }
            }
        }
    }
}

/// A click on a collection or folder row: the chevron folds it; elsewhere opens its overview
/// (a preview tab; double or Ctrl+click: for good) and unfolds it.
fn node_click(ui: &Ui, resp: &Response, chevron_end: f32, id: &str, acts: &mut Vec<Act>) {
    if !resp.clicked() && !resp.double_clicked() {
        return;
    }
    if resp.interact_pointer_pos().is_some_and(|p| p.x < chevron_end) {
        if resp.clicked() {
            acts.push(Act::Toggle(id.to_string()));
        }
        return;
    }
    let ctrl = ui.input(|i| i.modifiers.command);
    acts.push(Act::Overview(id.to_string(), !(resp.double_clicked() || ctrl)));
}

/// A request's saved examples, under it ("e.g." rows).
fn examples(ui: &mut Ui, id: &str, list: &[apiferry_core::Example], x0: f32, acts: &mut Vec<Act>) {
    for (i, ex) in list.iter().enumerate() {
        let (rect, resp) = row(ui, false, false);
        let x = rect.min.x.max(x0) + 16.0;
        ui.painter().text(
            pos2(x, rect.center().y),
            Align2::LEFT_CENTER,
            "e.g.",
            theme::mono(10.5),
            p().text_faint,
        );
        let name = if ex.name.is_empty() { "Example" } else { ex.name.as_str() };
        row_text(ui, rect, x + 36.0, name, p().text_weak, false);
        if ex.status > 0 {
            ui.painter().text(
                pos2(rect.max.x - 30.0, rect.center().y),
                Align2::RIGHT_CENTER,
                ex.status.to_string(),
                theme::mono(10.5),
                theme::status_color(ex.status),
            );
        }
        let resp = resp.on_hover_text("Show this example response");
        if resp.clicked() {
            acts.push(Act::OpenExample(id.to_string(), i));
        }
        resp.context_menu(|ui| {
            if ui::menu_item(ui, "eye", "Show example") {
                acts.push(Act::OpenExample(id.to_string(), i));
            }
            if ui::menu_item(ui, "trash", "Delete example") {
                acts.push(Act::DeleteExample(id.to_string(), i));
            }
        });
    }
}

/// Open the request and show one of its examples as the response.
fn open_example(st: &mut State, id: &str, i: usize) {
    st.open_item(id, false);
    let Some(key) = st.active else { return };
    let Some(t) = st.tab_mut(key) else { return };
    let Some(ex) = t.draft.examples.get(i).cloned() else { return };
    let r = apiferry_core::SendResponse {
        status: ex.status,
        status_text: ex.status_text,
        size: ex.body.len() as u64,
        headers: ex.headers,
        body: ex.body,
        ..Default::default()
    };
    let view = ui::response::BodyView::build(&r);
    t.resp_mode = view.default_mode(t.resp_mode);
    t.resp_section = crate::state::RespSection::Body;
    t.tests.clear();
    t.response = Some(crate::state::Resp::Done(Box::new(crate::state::Done {
        r,
        view,
        url: t.draft.url.clone(),
    })));
    let name = if ex.name.is_empty() { "Example".to_string() } else { ex.name };
    st.toast(format!("Showing the example \"{name}\""));
}

/// Remove an example from the request (in its tab; saving keeps the change).
fn delete_example(st: &mut State, id: &str, i: usize) {
    st.open_item(id, false);
    let Some(key) = st.active else { return };
    if let Some(t) = st.tab_mut(key) {
        if i < t.draft.examples.len() {
            t.draft.examples.remove(i);
            t.edited();
        }
    }
    st.toast("Example removed. Save the request (Ctrl+S) to keep the change.");
}

fn folder_menu(ui: &mut Ui, acts: &mut Vec<Act>, cid: &str, id: &str, name: &str) {
    if ui::menu_item(ui, "plus", "Add request") {
        acts.push(Act::AddRequest(cid.into(), Some(id.into())));
    }
    if ui::menu_item(ui, "folder", "Add folder") {
        acts.push(Act::AddFolder(cid.into(), Some(id.into())));
    }
    if ui::menu_item(ui, "runner", "Run folder") {
        acts.push(Act::Run(cid.into(), Some(id.into())));
    }
    ui.separator();
    if ui::menu_item(ui, "edit", "Rename") {
        acts.push(Act::Rename("item", id.into(), name.into()));
    }
    if ui::menu_item(ui, "copy", "Duplicate") {
        acts.push(Act::Duplicate(id.into()));
    }
    ui.separator();
    if ui::menu_item(ui, "trash", "Delete") {
        acts.push(Act::Delete(
            ConfirmAction::DeleteItem(id.into()),
            "Delete folder?".into(),
            format!("\"{name}\" and everything in it will be deleted for everyone in the workspace."),
        ));
    }
}

fn request_menu(ui: &mut Ui, acts: &mut Vec<Act>, id: &str, name: &str) {
    if ui::menu_item(ui, "external-link", "Open in tab") {
        acts.push(Act::Open(id.into(), false));
    }
    if ui::menu_item(ui, "edit", "Rename") {
        acts.push(Act::Rename("item", id.into(), name.into()));
    }
    if ui::menu_item(ui, "copy", "Duplicate") {
        acts.push(Act::Duplicate(id.into()));
    }
    ui.separator();
    if ui::menu_item(ui, "trash", "Delete") {
        acts.push(Act::Delete(
            ConfirmAction::DeleteItem(id.into()),
            "Delete request?".into(),
            format!("\"{name}\" will be deleted for everyone in the workspace."),
        ));
    }
}

fn environments(ui: &mut Ui, st: &State, acts: &mut Vec<Act>) {
    globals_row(ui, st, acts);
    if st.envs.is_empty() {
        if ui::empty_state(
            ui,
            "env",
            "You don't have any environments",
            "An environment is a set of variables that lets you switch the context of your requests.",
            Some("Create Environment"),
        ) {
            acts.push(Act::NewEnv);
        }
        return;
    }
    let q = st.filter.trim().to_lowercase();
    for e in st.envs.iter().filter(|e| q.is_empty() || e.name.to_lowercase().contains(&q)) {
        let active = st.active_env.as_deref() == Some(e.id.as_str());
        let open = st
            .active_tab()
            .is_some_and(|t| t.kind == crate::state::TabKind::Environment(e.id.clone()));
        let (rect, resp) = row(ui, open, false);
        let mark = Rect::from_center_size(pos2(rect.min.x + 14.0, rect.center().y), vec2(14.0, 14.0));
        if active {
            ui::icon_at(ui, "check", mark, p().ok);
        }
        row_text(ui, rect, rect.min.x + 30.0, &e.name, p().text, false);
        if resp.clicked() {
            acts.push(Act::OpenEnv(e.id.clone()));
        }
        let menu = |ui: &mut Ui, acts: &mut Vec<Act>| {
            if active {
                if ui::menu_item(ui, "close", "Stop using") {
                    acts.push(Act::SetEnv(None));
                }
            } else if ui::menu_item(ui, "check", "Set as active") {
                acts.push(Act::SetEnv(Some(e.id.clone())));
            }
            if ui::menu_item(ui, "edit", "Rename") {
                acts.push(Act::Rename("env", e.id.clone(), e.name.clone()));
            }
            if ui::menu_item(ui, "export", "Export") {
                acts.push(Act::Export("env", e.id.clone(), e.name.clone()));
            }
            ui.separator();
            if ui::menu_item(ui, "trash", "Delete") {
                acts.push(Act::Delete(
                    ConfirmAction::DeleteEnv(e.id.clone()),
                    "Delete environment?".into(),
                    format!("\"{}\" will be deleted for everyone in the workspace.", e.name),
                ));
            }
        };
        if let Some(m) = more_button(ui, rect, egui::Id::unique(("emore", &e.id)), resp.hovered()) {
            egui::Popup::menu(&m).show(|ui| menu(ui, acts));
        }
        resp.context_menu(|ui| menu(ui, acts));
    }
}

/// "Globals" above the environments, as in Postman.
fn globals_row(ui: &mut Ui, st: &State, acts: &mut Vec<Act>) {
    let open = st.active_tab().is_some_and(|t| t.kind == crate::state::TabKind::Globals);
    let (rect, resp) = row(ui, open, false);
    ui::icon_at(
        ui,
        "globe",
        Rect::from_center_size(pos2(rect.min.x + 14.0, rect.center().y), vec2(14.0, 14.0)),
        p().text_weak,
    );
    row_text(ui, rect, rect.min.x + 30.0, "Globals", p().text, false);
    if resp.on_hover_text("Variables for every request in this workspace").clicked() {
        acts.push(Act::OpenGlobals);
    }
    ui.add_space(4.0);
}

fn history(ui: &mut Ui, st: &State, acts: &mut Vec<Act>) {
    if st.history.is_empty() {
        ui::empty_state(ui, "history", "No history yet", "Requests you send show up here.", None);
        return;
    }
    let q = st.filter.trim().to_lowercase();
    let now = now_ms();
    let mut last_day = String::new();
    for (i, h) in st.history.iter().enumerate() {
        if !q.is_empty() && !h.req.url.to_lowercase().contains(&q) && !h.name.to_lowercase().contains(&q) {
            continue;
        }
        let day = ui::day_label(h.at, now);
        if day != last_day {
            ui.add_space(6.0);
            ui.label(RichText::new(&day).color(p().text_faint).small());
            ui.add_space(2.0);
            last_day = day;
        }
        let (rect, resp) = row(ui, false, false);
        ui.painter().text(
            pos2(rect.min.x + 8.0, rect.center().y),
            Align2::LEFT_CENTER,
            theme::method_short(&h.req.method),
            theme::mono(10.5),
            theme::method_color(&h.req.method),
        );
        let label = if h.req.url.is_empty() { &h.name } else { &h.req.url };
        row_text(ui, rect, rect.min.x + 50.0, label, p().text, false);
        if h.status > 0 {
            ui.painter().text(
                pos2(rect.max.x - 6.0, rect.center().y),
                Align2::RIGHT_CENTER,
                h.status.to_string(),
                theme::mono(10.5),
                theme::status_color(h.status),
            );
        }
        if resp.on_hover_text(&h.name).clicked() {
            acts.push(Act::OpenHistory(i));
        }
    }
}

fn run(st: &mut State, a: Act) {
    match a {
        Act::Open(id, preview) => st.open_item(&id, preview),
        Act::Overview(id, preview) => {
            st.expanded.insert(id.clone());
            st.selected = Some(id.clone());
            ui::collection::open(st, &id, preview);
        }
        Act::OpenExample(id, i) => open_example(st, &id, i),
        Act::DeleteExample(id, i) => delete_example(st, &id, i),
        Act::Cookies => ui::cookies::open(st),
        Act::Star(id) => {
            let s = &mut st.settings.starred;
            match s.iter().position(|x| *x == id) {
                Some(i) => {
                    s.remove(i);
                }
                None => s.push(id),
            }
            st.settings.save();
        }
        Act::Toggle(id) => {
            if !st.expanded.remove(&id) {
                st.expanded.insert(id);
            }
        }
        Act::Move {
            id,
            collection,
            parent,
            before,
        } => {
            if !st.can_edit() {
                return st.error("You can view this workspace but not change it.");
            }
            st.move_item(id, collection, parent, before)
        }
        Act::AddRequest(c, p) => st.add_item(&c, p, false),
        Act::AddFolder(c, p) => st.add_item(&c, p, true),
        Act::Rename(kind, id, name) => st.modal = Some(Modal::Rename { kind, id, name }),
        Act::Duplicate(id) => st.duplicate_item(&id),
        Act::DuplicateCollection(id) => st.duplicate_collection(&id),
        Act::Delete(action, title, body) => st.modal = Some(Modal::Confirm { title, body, action }),
        Act::Run(collection, folder) => crate::runner::open(st, &collection, folder.as_deref()),
        Act::OpenGlobals => ui::envtab::open_globals(st),
        Act::Import | Act::Export(..) => {} // handled in `panel`
        Act::NewCollection => {
            st.modal = Some(Modal::NewCollection {
                name: "New Collection".into(),
            })
        }
        Act::NewEnv => st.create_env(),
        Act::OpenEnv(id) => st.open_env_tab(&id),
        Act::SetEnv(e) => st.set_env(e),
        Act::OpenHistory(i) => st.open_history(i),
        Act::ClearHistory => st.clear_history(),
        Act::Team(a) => ui::team::run(st, a),
    }
}
