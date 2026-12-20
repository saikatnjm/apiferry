//! The right side of the workbench: a thin bar of icons on request tabs (Info,
//! Comments, Changelog) and the panel they open. The header's bell opens the same panel with
//! the workspace's notifications (team updates and activity). Each panel loads when it opens,
//! follows the request in the open tab, and drops its lists when it closes.
use super::{avatar, badge, hint, loaded, Act};
use crate::state::{State, TabKind};
use crate::team::{self, Dialog, FeedTab, Line, Side, SideKind, Then, VersionDlg};
use crate::theme::{self, p};
use crate::ui;
use apiferry_core::{Comment, ItemData, Notice, Version};
use eframe::egui::{self, vec2, RichText, Sense, Ui};

/// What was clicked in the panel; done after drawing.
enum Do {
    Close,
    PostComment,
    SaveEdit,
    Ask(&'static str, String, &'static str, Then),
    Version(i64),
    PostNotice,
    Earlier(i64),
    Activity(Option<i64>),
    OpenItem(String),
    OpenEnv(String),
    OpenCollection(String),
    SwitchWs(String),
    NoticesOn,
    Team(Act),
}

/// The context bar (on request tabs) and the open side panel.
pub fn right(ui: &mut Ui, st: &mut State) {
    let on_request = st.active_tab().is_some_and(|t| t.kind == TabKind::Request);
    let fill = egui::Frame::new().fill(p().panel);
    if on_request {
        team::ensure_counts(st);
        egui::Panel::right("team-bar")
            .exact_size(40.0)
            .frame(fill.inner_margin(egui::Margin::symmetric(4, 8)))
            .show(ui, |ui| bar(ui, st));
    }
    if ui::rightbar::panel(ui, st) || st.team.side.is_none() {
        return;
    }
    team::sync_side(st);
    let frame = egui::Frame::new().fill(p().panel).inner_margin(egui::Margin {
        left: 12,
        right: 10,
        top: 8,
        bottom: 8,
    });
    egui::Panel::right("team-side")
        .resizable(true)
        .default_size(340.0)
        .size_range(280.0..=600.0)
        .frame(frame)
        .show(ui, |ui| panel(ui, st));
}

/// The icon column: Info, Comments (with how many), Changelog.
fn bar(ui: &mut Ui, st: &mut State) {
    let doc = st.active_tab().and_then(|t| t.item_id.clone());
    let count = doc.as_ref().and_then(|d| st.team.comment_counts.get(d)).copied().unwrap_or(0);
    ui.vertical_centered(|ui| {
        ui::rightbar::buttons(ui, st);
        for (kind, icon, tip) in [
            (SideKind::Info, "info", "Info: where it is, who saved it last"),
            (SideKind::Comments, "comment", "Comments"),
            (
                SideKind::Changelog,
                "history",
                "Changelog: who changed it and when; restore an earlier version",
            ),
        ] {
            let on = st.team.side.as_ref().is_some_and(|s| s.kind == kind && s.pinned.is_none());
            let r = crate::icons::icon_button(ui, icon, tip, on);
            if kind == SideKind::Comments && count > 0 {
                badge(ui, r.rect.right_top() + vec2(-4.0, 4.0), count);
            }
            if r.clicked() {
                st.extras.right = None;
                st.extras.code = None;
                team::toggle_side(st, kind, None);
            }
            ui.add_space(4.0);
        }
    });
}

fn panel(ui: &mut Ui, st: &mut State) {
    let Some(mut side) = st.team.side.take() else { return };
    let mut todo = vec![];
    head(ui, st, &side, &mut todo);
    ui.separator();
    match side.kind {
        SideKind::Info => info(ui, st, &side, &mut todo),
        SideKind::Comments => comments(ui, st, &mut side, &mut todo),
        SideKind::Changelog => changelog(ui, st, &side, &mut todo),
        SideKind::Updates => updates(ui, st, &mut side, &mut todo),
    }
    if st.team.side.is_none() {
        st.team.side = Some(side);
    }
    for d in todo {
        run(st, d);
    }
}

fn head(ui: &mut Ui, st: &State, side: &Side, todo: &mut Vec<Do>) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(side.kind.title()).strong().size(14.0).color(p().text));
        let about = match (&side.kind, &side.pinned) {
            (SideKind::Updates, _) => st.workspace().map(|w| w.name.clone()),
            (_, Some(c)) => st.collection(c).map(|c| c.name.clone()),
            _ => None,
        };
        if let Some(a) = about {
            ui.label(RichText::new(a).color(p().text_faint).small());
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui::icon_button(ui, "close", "Close").clicked() {
                todo.push(Do::Close);
            }
        });
    });
}

/// What to say when the panel has nothing to be about: an unsaved request, or no request
/// open. True when that is the case.
fn nothing(ui: &mut Ui, st: &State, side: &Side, what: &str) -> bool {
    if side.doc.is_some() {
        return false;
    }
    ui.add_space(12.0);
    let unsaved = st.active_tab().is_some_and(|t| t.kind == TabKind::Request);
    hint(
        ui,
        &if unsaved {
            format!("This request isn't saved yet. Save it into a collection to see its {what}.")
        } else {
            format!("Open a saved request to see its {what}.")
        },
    );
    true
}

// ---------------------------------------------------------------------------------------------
// info

fn info(ui: &mut Ui, st: &State, side: &Side, todo: &mut Vec<Do>) {
    if nothing(ui, st, side, "details") {
        return;
    }
    let Some(doc) = side.doc.as_deref() else { return };
    let now = team::now_s();
    let row = |ui: &mut Ui, k: &str, v: &str| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(k).color(p().text_faint));
            ui.label(RichText::new(v).color(p().text));
        });
    };
    if let Some(c) = st.collection(doc) {
        ui.label(RichText::new(&c.name).strong().color(p().text));
        if !c.description.trim().is_empty() {
            let d: String = c.description.chars().take(400).collect();
            ui.add(egui::Label::new(RichText::new(d).color(p().text_weak)).wrap());
        }
        ui.add_space(6.0);
        let (mut reqs, mut folders) = (0, 0);
        for it in st.items.iter().filter(|i| i.collection_id == c.id) {
            match it.data {
                ItemData::Request(_) => reqs += 1,
                ItemData::Folder(_) => folders += 1,
            }
        }
        row(ui, "Holds", &format!("{reqs} requests in {folders} folders"));
        if !c.updated_by.is_empty() {
            row(
                ui,
                "Last changed",
                &format!("by {}, {}", c.updated_by, team::ago(c.updated_at, now)),
            );
        }
        id_row(ui, doc);
        super::section(ui, "Fork");
        if loaded(ui, &side.fork) {
            if let Some(f) = side.fork.ready() {
                let text = match (&f.source_name, f.fork, f.source_gone) {
                    (_, true, true) => "A fork. The collection it came from was deleted.".to_string(),
                    (Some(n), true, _) => format!("Forked from \"{n}\"."),
                    (None, true, _) => "A fork of a collection in a workspace you can't open.".into(),
                    _ => "Not a fork.".into(),
                };
                hint(ui, &text);
                if f.forks > 0 {
                    hint(ui, &format!("{} forks were made from it.", f.forks));
                }
                ui.horizontal(|ui| {
                    if f.fork && !f.source_gone && ui::button(ui, "Pull or merge").clicked() {
                        todo.push(Do::Team(Act::ForkStatus(doc.into())));
                    }
                    if ui::button(ui, "Create a fork").clicked() {
                        todo.push(Do::Team(Act::Fork(doc.into())));
                    }
                });
            }
        }
        super::section(ui, "Share and run");
        ui.horizontal_wrapped(|ui| {
            for (label, act) in [
                ("Share", Act::Share(doc.into())),
                ("Mock server", Act::Mock(doc.into())),
                ("Monitor", Act::Monitor(doc.into())),
                ("Roles", Act::Roles(doc.into())),
            ] {
                if ui::button(ui, label).clicked() {
                    todo.push(Do::Team(act));
                }
            }
        });
        return;
    }
    let Some(it) = st.item(doc) else {
        hint(ui, "This isn't in the open workspace any more.");
        return;
    };
    ui.label(RichText::new(&it.name).strong().color(p().text));
    if let ItemData::Request(r) = &it.data {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(theme::method_short(&r.method))
                    .font(theme::mono(11.0))
                    .color(theme::method_color(&r.method)),
            );
            ui.add(egui::Label::new(RichText::new(&r.url).font(theme::mono(11.5)).color(p().text_weak)).wrap());
        });
        if !r.description.trim().is_empty() {
            ui.add_space(4.0);
            let d: String = r.description.chars().take(400).collect();
            ui.add(egui::Label::new(RichText::new(d).color(p().text_weak)).wrap());
        }
    }
    ui.add_space(6.0);
    let path = st.path_of(&it.id);
    if !path.is_empty() {
        row(ui, "In", &path.join(" / "));
    }
    if !it.updated_by.is_empty() {
        row(
            ui,
            "Last saved",
            &format!("by {}, {}", it.updated_by, team::ago(it.updated_at, now)),
        );
    }
    id_row(ui, doc);
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if ui::link(ui, "Comments").clicked() {
            todo.push(Do::Team(Act::Side(SideKind::Comments, None)));
        }
        if ui::link(ui, "Changelog").clicked() {
            todo.push(Do::Team(Act::Side(SideKind::Changelog, None)));
        }
    });
}

fn id_row(ui: &mut Ui, id: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("ID").color(p().text_faint));
        ui.label(RichText::new(id).font(theme::mono(11.0)).color(p().text_weak));
        ui::copy_icon(ui, ("id", id), "Copy the ID", || id.to_string());
    });
}

// ---------------------------------------------------------------------------------------------
// comments

fn comments(ui: &mut Ui, st: &State, side: &mut Side, todo: &mut Vec<Do>) {
    if nothing(ui, st, side, "comments") {
        return;
    }
    let me = team::my_id(st);
    let role = team::my_ws_role(st);
    // the composer stays at the bottom, the thread scrolls above it
    egui::Panel::bottom("comment-new")
        .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(0, 6)))
        .show(ui, |ui| {
            let r = ui.add(
                egui::TextEdit::multiline(&mut side.draft)
                    .hint_text("Add a comment (Ctrl+Enter to post)")
                    .desired_rows(3)
                    .desired_width(f32::INFINITY),
            );
            ui::owns_cmd_enter(ui, r.id);
            let send = r.has_focus() && ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Enter));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let can = !side.busy && !side.draft.trim().is_empty();
                if super::accent_if(ui, can, "Comment") || (send && can) {
                    todo.push(Do::PostComment);
                }
            });
        });
    egui::ScrollArea::vertical()
        .id_salt("comments")
        .auto_shrink([false, false])
        .stick_to_bottom(true)
        .show(ui, |ui| {
            if !loaded(ui, &side.comments.load) {
                return;
            }
            let list = side.comments.load.ready().map(Vec::as_slice).unwrap_or_default();
            if list.is_empty() {
                ui.add_space(12.0);
                hint(ui, "No comments yet. Ask a question or leave a note for the team.");
            }
            for c in list {
                comment(ui, c, &me, role, &mut side.editing, todo);
            }
        });
}

fn comment(ui: &mut Ui, c: &Comment, me: &str, role: Option<apiferry_core::Role>, editing: &mut Option<(i64, String)>, todo: &mut Vec<Do>) {
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        avatar(ui, &c.user_name);
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(&c.user_name).strong().color(p().text));
                let edited = if c.edited_at > 0 { " · edited" } else { "" };
                ui.label(
                    RichText::new(format!("{}{edited}", team::ago(c.at, team::now_s())))
                        .color(p().text_faint)
                        .small(),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if team::can_delete_comment(c, me, role) && ui::link(ui, "Delete").clicked() {
                        todo.push(Do::Ask(
                            "Delete comment?",
                            "The comment is removed for everyone.".into(),
                            "Delete",
                            Then::DeleteComment(c.id),
                        ));
                    }
                    if team::can_edit_comment(c, me) && editing.is_none() && ui::link(ui, "Edit").clicked() {
                        *editing = Some((c.id, c.body.clone()));
                    }
                });
            });
            let mut cancel = false;
            match editing {
                Some((id, text)) if *id == c.id => {
                    ui.add(egui::TextEdit::multiline(text).desired_rows(2).desired_width(f32::INFINITY));
                    ui.horizontal(|ui| {
                        if super::accent_if(ui, !text.trim().is_empty(), "Save") {
                            todo.push(Do::SaveEdit);
                        }
                        cancel = ui::button(ui, "Cancel").clicked();
                    });
                }
                _ => {
                    ui.add(egui::Label::new(RichText::new(&c.body).color(p().text)).wrap());
                }
            }
            if cancel {
                *editing = None;
            }
        });
    });
}

// ---------------------------------------------------------------------------------------------
// changelog

fn changelog(ui: &mut Ui, st: &State, side: &Side, todo: &mut Vec<Do>) {
    if nothing(ui, st, side, "changes") {
        return;
    }
    let editable = st.can_edit();
    egui::ScrollArea::vertical()
        .id_salt("changelog")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if !loaded(ui, &side.history.load) {
                return;
            }
            let list = side.history.load.ready().map(Vec::as_slice).unwrap_or_default();
            if list.is_empty() {
                ui.add_space(12.0);
                hint(ui, "No changes recorded yet. Changes made from now on show here.");
            }
            for (i, v) in list.iter().enumerate() {
                let current = i == 0 && v.action != "delete";
                if version_row(ui, v, current, false) {
                    todo.push(Do::Version(v.id));
                }
            }
            ui.add_space(10.0);
            hint(
                ui,
                if editable {
                    "Click a change to compare it with now, or put it back. Edits by one person within 10 minutes count as one change; the last 50 are kept."
                } else {
                    "Click a change to compare it with now. Edits by one person within 10 minutes count as one change; the last 50 are kept."
                },
            );
        });
}

/// One change: who did what and when. True when clicked.
fn version_row(ui: &mut Ui, v: &Version, current: bool, with_name: bool) -> bool {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 40.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, 4.0, p().raised);
    }
    let icon = match v.kind.as_str() {
        "collection" => "collection",
        "folder" => "folder",
        "environment" => "env",
        _ => "http",
    };
    ui::icon_at(
        ui,
        icon,
        egui::Rect::from_center_size(egui::pos2(rect.min.x + 12.0, rect.min.y + 13.0), vec2(13.0, 13.0)),
        if v.action == "delete" { p().err } else { p().text_weak },
    );
    let mut text = format!("{} {}", v.by, team::verb(&v.action));
    if with_name {
        text = format!("{text} {}", v.name);
    }
    let painter = ui.painter().with_clip_rect(rect);
    painter.text(
        egui::pos2(rect.min.x + 26.0, rect.min.y + 13.0),
        egui::Align2::LEFT_CENTER,
        text,
        theme::body(12.5),
        p().text,
    );
    let mut when = team::ago(v.at, team::now_s());
    if current {
        when.push_str("  ·  current");
    }
    painter.text(
        egui::pos2(rect.min.x + 26.0, rect.min.y + 30.0),
        egui::Align2::LEFT_CENTER,
        when,
        theme::body(11.0),
        if current { p().accent } else { p().text_faint },
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(if v.action == "delete" {
            "Deleted: click to see it and restore it"
        } else {
            "Compare with now"
        })
        .clicked()
}

// ---------------------------------------------------------------------------------------------
// notifications: team updates and activity

fn updates(ui: &mut Ui, st: &State, side: &mut Side, todo: &mut Vec<Do>) {
    let Some(f) = side.feed.as_mut() else { return };
    ui.horizontal(|ui| {
        for (tab, label) in [(FeedTab::Updates, "Team updates"), (FeedTab::Activity, "Activity")] {
            if ui.selectable_label(f.tab == tab, label).clicked() && f.tab != tab {
                f.tab = tab;
                if tab == FeedTab::Activity && f.activity.load.ready().is_none() {
                    todo.push(Do::Activity(None));
                }
            }
        }
    });
    elsewhere(ui, st, todo);
    ui.add_space(4.0);
    match f.tab {
        FeedTab::Updates => team_updates(ui, st, f, todo),
        FeedTab::Activity => activity(ui, f, todo),
    }
}

/// Other workspaces with unread updates: one click away.
fn elsewhere(ui: &mut Ui, st: &State, todo: &mut Vec<Do>) {
    let Some(me) = &st.me else { return };
    let list: Vec<(&str, &str, i64)> = me
        .workspaces
        .iter()
        .filter(|w| Some(&w.id) != st.workspace_id.as_ref())
        .filter_map(|w| {
            st.team
                .unread
                .get(&w.id)
                .filter(|n| **n > 0)
                .map(|n| (w.id.as_str(), w.name.as_str(), *n))
        })
        .collect();
    if list.is_empty() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Unread in:").color(p().text_faint).small());
        for (id, name, n) in list {
            if ui::link(ui, &format!("{name} ({n})")).clicked() {
                todo.push(Do::SwitchWs(id.to_string()));
            }
        }
    });
}

fn team_updates(ui: &mut Ui, st: &State, f: &mut team::Feed, todo: &mut Vec<Do>) {
    let Some(me) = &st.me else { return };
    if !me.notices {
        ui.add_space(12.0);
        hint(
            ui,
            "Team updates are switched off on this server. When they are on, everyone in a workspace can post \"I changed this\" notes about requests, and the bell shows what is new.",
        );
        if me.user.is_admin {
            ui.add_space(6.0);
            if ui::button(ui, "Switch team updates on").clicked() {
                todo.push(Do::NoticesOn);
            }
        } else {
            hint(ui, "The server's admin can switch them on.");
        }
        return;
    }
    let open_req = st.active_tab().and_then(|t| t.item_id.clone()).filter(|id| st.item(id).is_some());
    egui::Panel::bottom("notice-new")
        .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(0, 6)))
        .show(ui, |ui| {
            match f.attach.as_ref().and_then(|id| st.item(id)) {
                Some(it) => {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("About: {}", team::item_label(it))).color(p().accent).small());
                        if ui::icon_button(ui, "close", "Don't attach").clicked() {
                            f.attach = None;
                        }
                    });
                }
                None => {
                    if let Some(id) = open_req {
                        if ui::link(ui, "Attach the open request").clicked() {
                            f.attach = Some(id);
                        }
                    }
                }
            }
            let r = ui.add(
                egui::TextEdit::multiline(&mut f.draft)
                    .hint_text("Tell the team what changed (Ctrl+Enter to post)")
                    .desired_rows(2)
                    .desired_width(f32::INFINITY),
            );
            ui::owns_cmd_enter(ui, r.id);
            let send = r.has_focus() && ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Enter));
            ui.add_space(4.0);
            let can = !f.busy && (!f.draft.trim().is_empty() || f.attach.is_some());
            if super::accent_if(ui, can, "Post") || (send && can) {
                todo.push(Do::PostNotice);
            }
        });
    let mine = team::my_id(st);
    let manage = team::my_ws_role(st).is_some_and(|r| r.can_manage());
    egui::ScrollArea::vertical()
        .id_salt("notices")
        .auto_shrink([false, false])
        .stick_to_bottom(true)
        .show(ui, |ui| {
            if !loaded(ui, &f.notices) {
                return;
            }
            let list = f.notices.ready().map(Vec::as_slice).unwrap_or_default();
            if f.more {
                if let Some(first) = list.first() {
                    if ui::link(ui, "Show earlier").clicked() {
                        todo.push(Do::Earlier(first.id));
                    }
                }
            }
            if list.is_empty() {
                ui.add_space(12.0);
                hint(
                    ui,
                    if st.workspace().is_some_and(|w| w.personal()) {
                        "This is a personal workspace: only you see what is posted here. Team workspaces have a feed everyone in them sees."
                    } else {
                        "Nothing yet. Changed an API? Tell the team here, and attach the request so they can open it with one click."
                    },
                );
            }
            for n in list {
                notice(ui, st, n, n.user_id == mine || manage, todo);
            }
        });
}

fn notice(ui: &mut Ui, st: &State, n: &Notice, can_delete: bool, todo: &mut Vec<Do>) {
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        avatar(ui, &n.user_name);
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(&n.user_name).strong().color(p().text));
                ui.label(RichText::new(team::ago(n.at, team::now_s())).color(p().text_faint).small());
                if can_delete {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui::link(ui, "Delete").clicked() {
                            todo.push(Do::Ask(
                                "Delete this update?",
                                "It is removed for everyone in the workspace.".into(),
                                "Delete",
                                Then::DeleteNotice(n.id),
                            ));
                        }
                    });
                }
            });
            if let Some(id) = &n.item_id {
                let exists = st.item(id).is_some();
                let label = if n.item_label.is_empty() { "the request" } else { &n.item_label };
                if exists {
                    if ui::link(ui, label).on_hover_text("Open it").clicked() {
                        todo.push(Do::OpenItem(id.clone()));
                    }
                } else {
                    ui.label(RichText::new(format!("{label} (deleted)")).color(p().text_faint));
                }
            }
            if !n.body.is_empty() {
                ui.add(egui::Label::new(RichText::new(&n.body).color(p().text)).wrap());
            }
        });
    });
}

fn activity(ui: &mut Ui, f: &mut team::Feed, todo: &mut Vec<Do>) {
    egui::ScrollArea::vertical()
        .id_salt("activity")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if !loaded(ui, &f.activity.load) {
                return;
            }
            let list = f.activity.load.ready().map(Vec::as_slice).unwrap_or_default();
            if list.is_empty() {
                ui.add_space(12.0);
                hint(ui, "Nothing has changed in this workspace yet.");
            }
            for v in list {
                if version_row(ui, v, false, true) {
                    todo.push(match (v.action.as_str(), v.kind.as_str()) {
                        ("delete", _) => Do::Version(v.id),
                        (_, "collection") => Do::OpenCollection(v.doc_id.clone()),
                        (_, "environment") => Do::OpenEnv(v.doc_id.clone()),
                        _ => Do::OpenItem(v.doc_id.clone()),
                    });
                }
            }
            if f.activity_more {
                if let Some(last) = list.last() {
                    if ui::link(ui, "Load more").clicked() {
                        todo.push(Do::Activity(Some(last.id)));
                    }
                }
            }
        });
}

fn run(st: &mut State, d: Do) {
    match d {
        Do::Close => st.team.side = None,
        Do::PostComment => team::post_comment(st),
        Do::SaveEdit => team::save_comment_edit(st),
        Do::Ask(title, msg, button, then) => st.team.ask(title, msg, button, then),
        Do::Version(id) => team::open(st, Dialog::Version(VersionDlg::new(id))),
        Do::PostNotice => team::post_notice(st),
        Do::Earlier(id) => team::load_notices(st, Some(id)),
        Do::Activity(before) => team::load_activity(st, before),
        Do::OpenItem(id) => {
            if st.item(&id).is_some() {
                st.open_item(&id, false);
                if let Some(it) = st.item(&id).cloned() {
                    st.expand_to(&it);
                }
            } else {
                st.toast("That request is no longer in this workspace.");
            }
        }
        Do::OpenEnv(id) => {
            if st.env(&id).is_some() {
                st.open_env_tab(&id);
            }
        }
        Do::OpenCollection(id) => {
            if st.collection(&id).is_some() {
                st.panel = crate::state::Panel::Collections;
                st.team.left = None;
                st.expanded.insert(id);
            }
        }
        Do::SwitchWs(id) => st.switch_workspace(id),
        Do::NoticesOn => st.net.call::<serde_json::Value>(
            crate::net::Method::Put,
            "/admin/settings",
            Some(serde_json::json!({ "notices": true })),
            |st, res| match res {
                Ok(_) => {
                    if let Some(me) = st.me.as_mut() {
                        me.notices = true;
                    }
                    if let Some(f) = st.team.side.as_mut().and_then(|s| s.feed.as_mut()) {
                        f.ws.clear(); // reload on the next frame
                    }
                }
                Err(e) => st.error(e.msg),
            },
        ),
        Do::Team(a) => super::run(st, a),
    }
}

/// The diff lines of a version, coloured: what it held (red, "-") and what is there now
/// (green, "+"). Only the rows in view are laid out.
pub(crate) fn diff_view(ui: &mut Ui, lines: &[(Line, String)]) {
    let row_h = 17.0;
    let font = theme::mono(12.0);
    // show_rows counts rows with the item gap, so it is 0 before the call, not inside it
    let gap = ui.spacing().item_spacing.y;
    ui.spacing_mut().item_spacing.y = 0.0;
    egui::ScrollArea::both()
        .id_salt("version-diff")
        .max_height(420.0)
        .auto_shrink([false, true])
        .show_rows(ui, row_h, lines.len(), |ui, range| {
            for (tag, text) in &lines[range] {
                let (mark, color, bg) = match tag {
                    Line::Same => (' ', p().text_weak, None),
                    Line::Gone => ('-', p().err, Some(theme::alpha(p().err, 0.10))),
                    Line::Added => ('+', p().ok, Some(theme::alpha(p().ok, 0.10))),
                };
                let galley = ui.fonts_mut(|f| f.layout_no_wrap(format!("{mark} {text}"), font.clone(), color));
                let w = (galley.size().x + 8.0).max(ui.available_width());
                let (rect, _) = ui.allocate_exact_size(vec2(w, row_h), Sense::hover());
                if let Some(bg) = bg {
                    ui.painter().rect_filled(rect, 0.0, bg);
                }
                let at = egui::pos2(rect.min.x + 4.0, rect.center().y - galley.size().y / 2.0);
                ui.painter().galley(at, galley, color);
            }
        });
    ui.spacing_mut().item_spacing.y = gap;
}
