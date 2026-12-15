//! The team screens (ports of crates/web/src/collab.rs, updates.rs, specsync.rs, tools.rs and
//! the team dialogs of modals.rs): the right context bar and its panels, the notifications
//! bell, the Mock servers and Monitors lists, and the dialogs for workspaces, teams, the
//! account, versions, forks, share links, mock servers, monitors and collection roles.
//!
//! The shared screens call in through a few entry points: [`bell`], [`workspace_menu`],
//! [`account_menu`], [`collection_menu`], [`rail`], [`left_panel`], [`right`] and [`dialogs`].
//! Menus return an [`Act`] that the caller hands to [`run`] after drawing.
mod account;
mod admin;
mod collection;
mod left;
mod people;
mod side;

pub use left::{left_panel, rail};
pub use side::right;

use crate::state::State;
use crate::team::{self, Dialog, SideKind};
use crate::theme::{self, p};
use crate::ui;
use eframe::egui::{self, pos2, vec2, Align2, Rect, RichText, Sense, Stroke, Ui};

/// Something chosen in a team menu, done after drawing.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// Create a workspace (in this team, or personal).
    NewWorkspace(Option<String>),
    NewTeam,
    WorkspaceSettings(String),
    TeamSettings(String),
    /// The team page, on its Invite tab.
    TeamInvite(String),
    Account,
    /// Account, scrolled to its AI tools part (the bottom bar's AI chip).
    Connect,
    /// Server admin (people, password resets, server switches).
    Admin,
    /// Open a side panel, about a collection or the open request.
    Side(SideKind, Option<String>),
    Fork(String),
    ForkStatus(String),
    Share(String),
    Mock(String),
    Monitor(String),
    Roles(String),
}

/// Do what a team menu asked.
pub fn run(st: &mut State, a: Act) {
    use team::*;
    let d = match a {
        Act::NewWorkspace(t) => Dialog::NewWorkspace(NewWorkspaceDlg {
            team: t,
            ..Default::default()
        }),
        Act::NewTeam => Dialog::NewTeam(String::new()),
        Act::WorkspaceSettings(id) => workspace_dialog(st, &id),
        Act::TeamSettings(id) => team_dialog(st, &id),
        Act::TeamInvite(id) => {
            let mut d = team_dialog(st, &id);
            if let Dialog::Team(t) = &mut d {
                t.tab = TeamTab::Invite;
            }
            d
        }
        Act::Account | Act::Connect => Dialog::Account(AccountDlg {
            name: st.me.as_ref().map(|m| m.user.name.clone()).unwrap_or_default(),
            focus: a == Act::Connect,
            ..Default::default()
        }),
        Act::Admin => return open_admin(st, AdminPage::People),
        Act::Side(kind, pinned) => return toggle_side(st, kind, pinned),
        Act::Fork(c) => {
            let name = st.collection(&c).map(|x| format!("{} (fork)", x.name)).unwrap_or_default();
            let spaces: Vec<String> = editable_workspaces(st).into_iter().map(|w| w.0).collect();
            let workspace = st
                .workspace_id
                .clone()
                .filter(|w| spaces.contains(w))
                .or_else(|| spaces.first().cloned());
            Dialog::Fork(ForkDlg {
                collection: c,
                name,
                workspace,
                busy: false,
            })
        }
        Act::ForkStatus(c) => Dialog::ForkStatus(ForkStatusDlg {
            collection: c,
            info: Load::Loading,
        }),
        Act::Share(c) => Dialog::Share(link_dlg(c)),
        Act::Mock(c) => Dialog::Mock(link_dlg(c)),
        Act::Monitor(c) => Dialog::Monitor(MonitorDlg {
            collection: c,
            mon: Load::Loading,
            every: 60,
            env: st.active_env.clone().unwrap_or_default(),
            busy: false,
        }),
        Act::Roles(c) => Dialog::Roles(RolesDlg {
            collection: c,
            members: Load::Loading,
            own: Default::default(),
        }),
    };
    open(st, d);
}

fn link_dlg(collection: String) -> team::LinkDlg {
    team::LinkDlg {
        collection,
        token: team::Load::Loading,
        busy: false,
    }
}

/// (id, name) of the workspaces the signed-in user can change.
pub(crate) fn editable_workspaces(st: &State) -> Vec<(String, String)> {
    st.me
        .as_ref()
        .map(|m| {
            m.workspaces
                .iter()
                .filter(|w| w.role.can_edit())
                .map(|w| (w.id.clone(), w.name.clone()))
                .collect()
        })
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------------------------
// header

/// The bell in the header: team updates and activity of the open workspace, with the unread
/// count. (The counts are asked once, then follow the live connection.)
pub fn bell(ui: &mut Ui, st: &mut State) {
    team::ensure_counts(st);
    // an account made with a temporary password chooses its own first
    if st.me.as_ref().is_some_and(|m| m.must_change) && st.team.dialog.is_none() {
        run(st, Act::Account);
    }
    let n = st.workspace_id.as_ref().and_then(|w| st.team.unread.get(w)).copied().unwrap_or(0);
    let on = st.team.side.as_ref().is_some_and(|s| s.kind == SideKind::Updates);
    let resp = crate::icons::icon_button(ui, "bell", "Notifications: team updates and activity", on);
    if n > 0 {
        badge(ui, resp.rect.right_top() + vec2(-6.0, 6.0), n);
    }
    if resp.clicked() {
        team::toggle_side(st, SideKind::Updates, None);
    }
}

/// A small count in a pill (unread updates, comments).
pub(crate) fn badge(ui: &Ui, at: egui::Pos2, n: i64) {
    let text = if n > 99 { "99+".to_string() } else { n.to_string() };
    let w = 8.0 + 6.0 * text.len() as f32;
    let r = Rect::from_center_size(at, vec2(w.max(16.0), 15.0));
    ui.painter().rect_filled(r, 8.0, p().accent2);
    ui.painter()
        .text(r.center(), Align2::CENTER_CENTER, text, theme::body(9.5), p().on_accent);
}

/// The team entries of the workspace switcher: new workspace or team, the open workspace's
/// settings, each team's members and invites.
pub fn workspace_menu(ui: &mut Ui, st: &State) -> Option<Act> {
    let mut out = None;
    let me = st.me.as_ref()?;
    ui.separator();
    if ui::menu_item(ui, "plus", "New workspace") {
        out = Some(Act::NewWorkspace(None));
    }
    if ui::menu_item(ui, "users", "Create team") {
        out = Some(Act::NewTeam);
    }
    if let Some(w) = st.workspace() {
        if ui::menu_item(ui, "settings", "Workspace settings") {
            out = Some(Act::WorkspaceSettings(w.id.clone()));
        }
    }
    if !me.teams.is_empty() {
        ui.label(RichText::new("Teams").color(p().text_faint).small());
        for t in &me.teams {
            let label = format!("{}   ({})", t.name, team::role_label(t.role));
            if ui::menu_item(ui, "users", &label) {
                out = Some(Act::TeamSettings(t.id.clone()));
            }
        }
    }
    out
}

/// The account entries of the user menu.
pub fn account_menu(ui: &mut Ui, st: &State) -> Option<Act> {
    let mut out = ui::menu_item(ui, "user", "Account and AI tools").then_some(Act::Account);
    if team::can_admin(st) {
        let n = st.team.reset_pending;
        let label = if n > 0 {
            format!("Server admin  ({n} waiting)")
        } else {
            "Server admin".into()
        };
        if ui::menu_item(ui, "settings", &label) {
            out = Some(Act::Admin);
        }
    }
    out
}

/// The team entries of a collection's menu in the sidebar.
pub fn collection_menu(ui: &mut Ui, id: &str) -> Option<Act> {
    let mut out = None;
    ui.separator();
    let id = id.to_string();
    let entries = [
        ("info", "Info", Act::Side(SideKind::Info, Some(id.clone()))),
        ("comment", "Comments", Act::Side(SideKind::Comments, Some(id.clone()))),
        ("history", "Changelog", Act::Side(SideKind::Changelog, Some(id.clone()))),
        ("share", "Share", Act::Share(id.clone())),
        ("fork", "Create a fork", Act::Fork(id.clone())),
        ("refresh", "Pull or merge changes", Act::ForkStatus(id.clone())),
        ("mock", "Mock server", Act::Mock(id.clone())),
        ("monitor", "Monitor", Act::Monitor(id.clone())),
        ("lock", "Roles", Act::Roles(id)),
    ];
    for (icon, label, act) in entries {
        if ui::menu_item(ui, icon, label) {
            out = Some(act);
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// dialogs

/// Work a dialog asks for, done once it is drawn (the dialog is back in place by then).
pub(crate) type Job = Box<dyn FnOnce(&mut State)>;

/// Draw the open team dialog and any question on top of it.
pub fn dialogs(ctx: &egui::Context, st: &mut State) {
    if let Some(text) = st.team.copy.take() {
        ctx.copy_text(text);
    }
    let mut todo: Vec<Job> = vec![];
    if let Some(mut d) = st.team.dialog.take() {
        let close = match &mut d {
            Dialog::NewWorkspace(x) => people::new_workspace(ctx, st, x, &mut todo),
            Dialog::NewTeam(name) => people::new_team(ctx, st, name, &mut todo),
            Dialog::Workspace(x) => people::workspace(ctx, st, x, &mut todo),
            Dialog::Team(x) => people::team(ctx, st, x, &mut todo),
            Dialog::Account(x) => account::show(ctx, st, x, &mut todo),
            Dialog::Admin(x) => admin::show(ctx, st, x, &mut todo),
            Dialog::Version(x) => collection::version(ctx, st, x, &mut todo),
            Dialog::Fork(x) => collection::fork(ctx, st, x, &mut todo),
            Dialog::ForkStatus(x) => collection::fork_status(ctx, st, x, &mut todo),
            Dialog::Merge(x) => collection::merge(ctx, st, x, &mut todo),
            Dialog::Share(x) => collection::share(ctx, st, x, &mut todo),
            Dialog::Mock(x) => collection::mock(ctx, st, x, &mut todo),
            Dialog::Monitor(x) => collection::monitor(ctx, st, x, &mut todo),
            Dialog::Roles(x) => collection::roles(ctx, st, x, &mut todo),
        };
        if !close {
            st.team.dialog = Some(d);
        }
    }
    for job in todo {
        job(st);
    }
    if let Some(ask) = &st.team.ask {
        if let Some(yes) = ask.confirm.show(ctx) {
            let then = ask.then.clone();
            st.team.ask = None;
            if yes {
                team::confirmed(st, then);
            }
        }
    }
}

/// A dialog frame: a title with a close button, then `body`. True when it should close
/// (the close button, Esc or a click outside; `keep` stops the latter two).
pub(crate) fn frame(ctx: &egui::Context, key: &str, title: &str, width: f32, keep: bool, body: impl FnOnce(&mut Ui)) -> bool {
    let mut close = false;
    let resp = egui::Modal::new(egui::Id::unique(("team-dialog", key)))
        .backdrop_color(egui::Color32::from_black_alpha(140))
        .show(ctx, |ui| {
            ui.set_width(width);
            let steady = egui::Id::unique(("team-dialog-steady", key));
            ui::steady_begin(ui, steady);
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).size(16.0).strong().color(p().text));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !keep && ui::icon_button(ui, "close", "Close").clicked() {
                        close = true;
                    }
                });
            });
            ui.add_space(8.0);
            let max = ctx.content_rect().height() * 0.75;
            let out = egui::ScrollArea::vertical()
                .id_salt(("team-dialog-body", key))
                .max_height(max)
                // grow with the content up to `max`, not just to the room the last frame left
                .min_scrolled_height(max)
                .auto_shrink([false, true])
                .show(ui, body);
            // the body grew (a reply came in): lay it out again now, as no other frame may follow
            let shown = out.inner_rect.height();
            if out.content_size.y > shown + 1.0 && shown < max - 1.0 {
                ctx.request_discard("team dialog grew");
            }
            ui::steady_end(ui, steady);
        });
    if resp.should_close() && !keep {
        close = true;
    }
    close
}

/// A small grey heading inside a dialog or panel.
pub(crate) fn section(ui: &mut Ui, text: &str) {
    ui.add_space(10.0);
    ui.label(RichText::new(text).strong().color(p().text_weak));
    ui.add_space(2.0);
}

/// A small dot: green when the AI tool was seen in the last 5 minutes, grey otherwise.
pub(crate) fn tool_dot(ui: &mut Ui, active: bool) {
    let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), egui::Sense::hover());
    ui.painter()
        .circle_filled(r.center(), 3.5, if active { p().ok } else { p().text_faint });
}

/// A short explanation in weak, wrapping text.
pub(crate) fn hint(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).color(p().text_faint).small()).wrap());
}

/// A button for things that can't be undone (red text).
pub(crate) fn danger_button(ui: &mut Ui, text: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(text).color(p().err))
            .fill(p().raised)
            .stroke(Stroke::new(1.0, theme::alpha(p().err, 0.5)))
            .min_size(vec2(0.0, 28.0)),
    )
}

/// A plain button that can be greyed out.
pub(crate) fn button_if(ui: &mut Ui, on: bool, text: &str) -> bool {
    ui.add_enabled_ui(on, |ui| ui::button(ui, text).clicked()).inner
}

/// The filled main button, greyed out (and inert) when `on` is false.
pub(crate) fn accent_if(ui: &mut Ui, on: bool, text: &str) -> bool {
    if on {
        return ui::accent_button(ui, text, 90.0).clicked();
    }
    ui.add_enabled(
        false,
        egui::Button::new(RichText::new(text).color(p().text_faint)).min_size(vec2(90.0, 30.0)),
    );
    false
}

/// "Loading…", or a load error, for a part that isn't there yet. True when ready.
pub(crate) fn loaded<T>(ui: &mut Ui, l: &team::Load<T>) -> bool {
    match l {
        team::Load::Loading => {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(14.0).color(p().accent));
                ui.label(RichText::new("Loading…").color(p().text_faint));
            });
            false
        }
        team::Load::Failed(e) => {
            ui.label(RichText::new(e).color(p().err));
            false
        }
        team::Load::Ready(_) => true,
    }
}

/// A role picker. Returns the new role when it changed.
pub(crate) fn role_combo(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    cur: apiferry_core::Role,
    roles: &[apiferry_core::Role],
    enabled: bool,
) -> Option<apiferry_core::Role> {
    let mut pick = None;
    ui.add_enabled_ui(enabled, |ui| {
        egui::ComboBox::from_id_salt(("role", id))
            .selected_text(team::role_label(cur))
            .width(110.0)
            .show_ui(ui, |ui| {
                for r in roles {
                    if ui
                        .selectable_label(*r == cur, team::role_label(*r))
                        .on_hover_text(team::role_hint(*r))
                        .clicked()
                        && *r != cur
                    {
                        pick = Some(*r);
                    }
                }
            });
    });
    pick
}

/// A read-only line of text to copy (a link, a token), with Copy. True when copied.
pub(crate) fn copy_line(ui: &mut Ui, text: &str) -> bool {
    ui.horizontal(|ui| {
        let mut t = text.to_string();
        ui.add(
            egui::TextEdit::singleline(&mut t)
                .font(theme::mono(12.0))
                .desired_width(ui.available_width() - 70.0),
        );
        if ui::button(ui, "Copy").clicked() {
            ui.ctx().copy_text(text.to_string());
            return true;
        }
        false
    })
    .inner
}

/// An avatar circle with initials, for comment and update authors.
pub(crate) fn avatar(ui: &mut Ui, name: &str) {
    let initials: String = name
        .split_whitespace()
        .filter_map(|w| w.chars().next())
        .take(2)
        .collect::<String>()
        .to_uppercase();
    let (rect, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 12.0, theme::alpha(p().accent2, 0.35));
    ui.painter().text(
        pos2(rect.center().x, rect.center().y),
        Align2::CENTER_CENTER,
        if initials.is_empty() { "?".to_string() } else { initials },
        theme::body(10.0),
        p().text,
    );
}

/// "Copy message for them": install link, server address and how to get in, ready to paste in
/// chat for someone new (see `apiferry_core::welcome`).
pub(crate) fn welcome_button(ui: &mut Ui, st: &State, team: Option<&str>, access: apiferry_core::welcome::Access, todo: &mut Vec<Job>) {
    let server = team::link_base(&st.net.base(), st.team.team_url.as_deref());
    if ui::button(ui, "Copy message for them")
        .on_hover_text("Where to download Apiferry, the server address and how to sign in, ready to paste in chat")
        .clicked()
    {
        ui.ctx().copy_text(apiferry_core::welcome::message(team, &server, access));
        todo.push(Box::new(|st| st.toast("Message copied")));
    }
}
