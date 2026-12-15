//! Workspaces and teams (port of the team dialogs in crates/web/src/modals.rs): create a
//! workspace or team, a workspace's settings (name, who can see it, its people, move, delete)
//! and a team's (add people, invite links, members and roles, its workspaces, rename, delete).
use super::{accent_if, copy_line, danger_button, frame, hint, loaded, role_combo, section, Act, Job};
use crate::state::State;
use crate::team::{self, NewWorkspaceDlg, TeamDlg, TeamTab, Then, WorkspaceDlg, WsTab};
use crate::theme::p;
use crate::ui;
use apiferry_core::{Member, Role};
use eframe::egui::{self, RichText, Ui};
use serde_json::json;

/// "Create workspace": a name, personal or in a team, open to the team or private.
pub fn new_workspace(ctx: &egui::Context, st: &State, d: &mut NewWorkspaceDlg, todo: &mut Vec<Job>) -> bool {
    let teams: Vec<(String, String)> = st
        .me
        .as_ref()
        .map(|m| {
            m.teams
                .iter()
                .filter(|t| t.role.can_edit())
                .map(|t| (t.id.clone(), t.name.clone()))
                .collect()
        })
        .unwrap_or_default();
    frame(ctx, "new-ws", "Create workspace", 420.0, false, |ui| {
        ui.label(RichText::new("Workspace name").color(p().text_weak).small());
        let r = ui.add(
            egui::TextEdit::singleline(&mut d.name)
                .hint_text("e.g. Payments API")
                .desired_width(f32::INFINITY),
        );
        ui.add_space(8.0);
        ui.label(RichText::new("Who is it for").color(p().text_weak).small());
        let shown = d
            .team
            .as_ref()
            .and_then(|t| teams.iter().find(|x| &x.0 == t))
            .map(|t| format!("Team: {}", t.1))
            .unwrap_or_else(|| "Only me (personal)".into());
        egui::ComboBox::from_id_salt("new-ws-place")
            .selected_text(shown)
            .width(380.0)
            .show_ui(ui, |ui| {
                if ui.selectable_label(d.team.is_none(), "Only me (personal)").clicked() {
                    d.team = None;
                }
                for (id, name) in &teams {
                    if ui
                        .selectable_label(d.team.as_deref() == Some(id.as_str()), format!("Team: {name}"))
                        .clicked()
                    {
                        d.team = Some(id.clone());
                    }
                }
            });
        if d.team.is_some() {
            ui.checkbox(&mut d.private, "Private: only the people I add (and the team's admins)");
        }
        hint(
            ui,
            match (&d.team, d.private) {
                (None, _) => "Only you can see a personal workspace. You can move it into a team later.",
                (Some(_), true) => "Teammates see it only after you add them.",
                (Some(_), false) => "Everyone in the team sees it, with the role they have in the team.",
            },
        );
        ui.add_space(10.0);
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        ui::right_row(ui, |ui| {
            let ok = !d.name.trim().is_empty();
            if accent_if(ui, ok, "Create workspace") || (enter && ok) {
                let (n, t, p) = (d.name.clone(), d.team.clone(), d.private);
                todo.push(Box::new(move |st| team::create_workspace(st, n, t, p)));
            }
        });
    })
}

/// "Create team".
pub fn new_team(ctx: &egui::Context, _st: &State, name: &mut String, todo: &mut Vec<Job>) -> bool {
    frame(ctx, "new-team", "Create team", 420.0, false, |ui| {
        hint(
            ui,
            "A team is a group of people with shared workspaces: everything saved there reaches every member at once. It starts with one workspace; add more, or move your own workspaces into it, any time.",
        );
        ui.add_space(8.0);
        ui.label(RichText::new("Team name").color(p().text_weak).small());
        let r = ui.add(
            egui::TextEdit::singleline(name)
                .hint_text("e.g. Backend")
                .desired_width(f32::INFINITY),
        );
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        ui.add_space(10.0);
        ui::right_row(ui, |ui| {
            let ok = !name.trim().is_empty();
            if accent_if(ui, ok, "Create team") || (enter && ok) {
                let n = name.clone();
                todo.push(Box::new(move |st| {
                    st.team.dialog = None;
                    team::create_team(st, n)
                }));
            }
        });
    })
}

fn ask(todo: &mut Vec<Job>, title: &'static str, msg: String, button: &'static str, then: Then) {
    todo.push(Box::new(move |st| st.team.ask(title, msg, button, then)));
}

// ---------------------------------------------------------------------------------------------
// a workspace

/// A workspace's settings.
pub fn workspace(ctx: &egui::Context, st: &State, d: &mut WorkspaceDlg, todo: &mut Vec<Job>) -> bool {
    let ws = st.me.as_ref().and_then(|m| m.workspaces.iter().find(|w| w.id == d.id)).cloned();
    let title = ws.as_ref().map(|w| w.name.clone()).unwrap_or_else(|| d.name.clone());
    frame(ctx, "ws", &title, 600.0, false, |ui| {
        let Some(ws) = ws else {
            hint(ui, "You no longer have access to this workspace.");
            return;
        };
        let manage = ws.role.can_manage();
        let owner = ws.role == Role::Owner;
        let team_name = ws
            .team_id
            .as_ref()
            .and_then(|t| st.me.as_ref()?.teams.iter().find(|x| &x.id == t))
            .map(|x| x.name.clone());
        let place = match &team_name {
            None => "Personal workspace".to_string(),
            Some(t) => format!("In the team {t} · you are {}", team::role_label(ws.role).to_lowercase()),
        };
        ui.label(RichText::new(place).color(p().text_faint).small());
        ui.add_space(6.0);
        let mut tabs = vec![(WsTab::General, "General", 0)];
        if ws.team_id.is_some() {
            tabs.push((WsTab::People, "People", d.members.ready().map_or(0, Vec::len)));
        }
        if owner {
            tabs.push((
                WsTab::Manage,
                if ws.team_id.is_none() {
                    "Share or delete"
                } else {
                    "Move or delete"
                },
                0,
            ));
        }
        if !tabs.iter().any(|t| t.0 == d.tab) {
            d.tab = WsTab::General;
        }
        let items: Vec<_> = tabs.iter().map(|t| crate::widgets::TabItem::new(t.1).count(t.2)).collect();
        let mut sel = tabs.iter().position(|t| t.0 == d.tab).unwrap_or(0);
        if crate::widgets::sub_tabs(ui, &mut sel, &items).changed() {
            d.tab = tabs[sel].0;
        }
        ui.add_space(10.0);
        let id = d.id.clone();
        match d.tab {
            WsTab::General => {
                ui.label(RichText::new("Name").color(p().text_weak).small());
                ui.horizontal(|ui| {
                    ui.add_enabled(manage, egui::TextEdit::singleline(&mut d.name).desired_width(320.0));
                    let changed = d.name.trim() != ws.name;
                    if manage && super::button_if(ui, changed && !d.name.trim().is_empty(), "Save") {
                        let (id, n) = (id.clone(), d.name.trim().to_string());
                        todo.push(Box::new(move |st| {
                            team::update_workspace(st, &id, json!({ "name": n }), "Workspace renamed")
                        }));
                    }
                });
                ui.add_space(12.0);
                ui.label(RichText::new("Who can see it").color(p().text_weak).small());
                ui.add_space(2.0);
                match &team_name {
                    None => {
                        choice_card(
                            ui,
                            "lock",
                            "Only you",
                            "A personal workspace. Share it with a team from the next tab.",
                            true,
                            false,
                        );
                    }
                    Some(t) => {
                        let open = choice_card(
                            ui,
                            "users",
                            &format!("Everyone in {t}"),
                            "Each person has their team role here.",
                            !ws.private,
                            manage,
                        );
                        ui.add_space(6.0);
                        let private = choice_card(
                            ui,
                            "lock",
                            "Private",
                            "Only the people you add on the People tab, and the team's admins.",
                            ws.private,
                            manage,
                        );
                        if open && ws.private {
                            let id = id.clone();
                            todo.push(Box::new(move |st| {
                                team::update_workspace(st, &id, json!({ "private": false }), "Now open to the whole team")
                            }));
                        }
                        if private && !ws.private {
                            let id = id.clone();
                            todo.push(Box::new(move |st| {
                                team::update_workspace(st, &id, json!({ "private": true }), "Now private")
                            }));
                        }
                    }
                }
            }
            WsTab::People => people(ui, st, d, ws.role, ws.private, todo),
            WsTab::Manage => move_and_delete(ui, st, d, ws.team_id.as_deref(), todo),
        }
    })
}

/// A selectable option shown as a box: icon, title and a line of text; the chosen one is
/// outlined in the accent colour. True when clicked (and `enabled`).
fn choice_card(ui: &mut Ui, icon: &str, title: &str, text: &str, on: bool, enabled: bool) -> bool {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(
        egui::vec2(w, 52.0),
        if enabled { egui::Sense::click() } else { egui::Sense::hover() },
    );
    let pal = p();
    let hover = enabled && resp.hovered();
    let stroke = if on {
        egui::Stroke::new(1.5, pal.accent)
    } else {
        egui::Stroke::new(1.0, if hover { pal.border_strong } else { pal.border })
    };
    let painter = ui.painter();
    painter.rect(
        rect,
        crate::theme::RADIUS,
        if on { crate::theme::alpha(pal.accent, 0.08) } else { pal.surface },
        stroke,
        egui::StrokeKind::Inside,
    );
    let ir = egui::Rect::from_center_size(egui::pos2(rect.left() + 24.0, rect.center().y), egui::vec2(18.0, 18.0));
    ui::icon_at(ui, icon, ir, if on { pal.accent } else { pal.text_weak });
    let painter = ui.painter();
    painter.text(
        egui::pos2(rect.left() + 46.0, rect.center().y - 9.0),
        egui::Align2::LEFT_CENTER,
        title,
        crate::theme::body(13.0),
        pal.text,
    );
    painter.text(
        egui::pos2(rect.left() + 46.0, rect.center().y + 10.0),
        egui::Align2::LEFT_CENTER,
        text,
        crate::theme::body(11.5),
        pal.text_faint,
    );
    // a radio mark on the right
    let c = egui::pos2(rect.right() - 22.0, rect.center().y);
    painter.circle_stroke(c, 7.0, egui::Stroke::new(1.5, if on { pal.accent } else { pal.border_strong }));
    if on {
        painter.circle_filled(c, 3.5, pal.accent);
    }
    resp.on_hover_cursor(if enabled {
        egui::CursorIcon::PointingHand
    } else {
        egui::CursorIcon::Default
    })
    .clicked()
}

/// One person: picture, name (and "you"), email under it; `right` fills the right end.
fn person_row(ui: &mut Ui, m: &Member, is_me: bool, right: impl FnOnce(&mut Ui)) {
    let row = ui.horizontal(|ui| {
        ui.set_min_height(46.0);
        let (r, _) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), egui::Sense::hover());
        ui.painter()
            .circle_filled(r.center(), 16.0, crate::ui::header::person_color(&m.name));
        let initials: String = m
            .name
            .split_whitespace()
            .filter_map(|w| w.chars().next())
            .take(2)
            .collect::<String>()
            .to_uppercase();
        ui.painter().text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            initials,
            crate::theme::body(11.0),
            p().text,
        );
        ui.add_space(4.0);
        ui.vertical(|ui| {
            ui.add_space(5.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(&m.name).color(p().text).strong());
                if is_me {
                    ui.label(RichText::new("you").small().color(p().text_faint));
                }
            });
            ui.label(RichText::new(&m.email).small().color(p().text_faint));
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), right);
    });
    let rect = row.response.rect;
    ui.painter()
        .hline(rect.x_range(), rect.bottom() + 1.0, egui::Stroke::new(1.0, p().border));
    ui.add_space(2.0);
}

fn people(ui: &mut Ui, st: &State, d: &mut WorkspaceDlg, my: Role, private: bool, todo: &mut Vec<Job>) {
    hint(
        ui,
        if private {
            "Only these people can open this private workspace. New people join the team first (team page → Invite)."
        } else {
            "Everyone in the team is here with their team role. Give someone a higher role for this workspace only."
        },
    );
    ui.add_space(6.0);
    let manage = my.can_manage();
    let members = d.members.ready().cloned().unwrap_or_default();
    // teammates without their own role here yet
    let have: Vec<&str> = members.iter().filter(|m| !m.via_team).map(|m| m.user_id.as_str()).collect();
    let addable: Vec<Member> = d
        .teammates
        .iter()
        .filter(|m| !have.contains(&m.user_id.as_str()))
        .cloned()
        .collect();
    if manage && !addable.is_empty() {
        ui.horizontal(|ui| {
            let shown = d
                .add_user
                .as_ref()
                .and_then(|u| addable.iter().find(|m| &m.user_id == u))
                .map(|m| m.name.clone())
                .unwrap_or_else(|| "Choose a teammate…".into());
            egui::ComboBox::from_id_salt("ws-add-user")
                .selected_text(shown)
                .width(230.0)
                .show_ui(ui, |ui| {
                    for m in &addable {
                        let label = format!("{} ({})", m.name, m.email);
                        if ui
                            .selectable_label(d.add_user.as_deref() == Some(m.user_id.as_str()), label)
                            .clicked()
                        {
                            d.add_user = Some(m.user_id.clone());
                        }
                    }
                });
            if let Some(r) = role_combo(ui, "ws-add-role", d.add_role, &team::assignable(my), true) {
                d.add_role = r;
            }
            if accent_if(ui, d.add_user.is_some(), "Add") {
                if let Some(u) = d.add_user.take() {
                    let (ws, r) = (d.id.clone(), d.add_role);
                    todo.push(Box::new(move |st| team::set_workspace_member(st, &ws, &u, r, true)));
                }
            }
        });
        ui.add_space(6.0);
    }
    if !loaded(ui, &d.members) {
        return;
    }
    let me = team::my_id(st);
    for m in &members {
        let is_me = m.user_id == me;
        person_row(ui, m, is_me, |ui| {
            if !m.via_team && (manage || is_me) {
                let then = Then::RemoveWorkspaceMember {
                    ws: d.id.clone(),
                    user: m.user_id.clone(),
                };
                let msg = if private {
                    format!("{} will lose access to this private workspace.", m.name)
                } else {
                    format!("{} keeps their team role here; only the role given in this workspace goes.", m.name)
                };
                if ui::icon_button(ui, "trash", "Take away this role").clicked() {
                    ask(todo, "Take away this role?", msg, "Remove", then);
                }
            } else {
                ui.add_space(28.0);
            }
            let can = team::can_change_role(my, m.role);
            if can {
                if let Some(r) = role_combo(ui, ("ws", &m.user_id), m.role, &team::assignable(my), true) {
                    let (ws, u) = (d.id.clone(), m.user_id.clone());
                    todo.push(Box::new(move |st| team::set_workspace_member(st, &ws, &u, r, false)));
                }
            } else {
                ui.label(RichText::new(team::role_label(m.role)).color(p().text_weak));
            }
            if m.via_team {
                ui.label(RichText::new("from the team").color(p().text_faint).small());
            }
        });
    }
}

fn move_and_delete(ui: &mut Ui, st: &State, d: &mut WorkspaceDlg, team_id: Option<&str>, todo: &mut Vec<Job>) {
    let targets: Vec<(String, String)> = st
        .me
        .as_ref()
        .map(|m| {
            m.teams
                .iter()
                .filter(|t| t.role.can_edit() && Some(t.id.as_str()) != team_id)
                .map(|t| (t.id.clone(), t.name.clone()))
                .collect()
        })
        .unwrap_or_default();
    section(ui, if team_id.is_none() { "Share with a team" } else { "Move" });
    ui.horizontal(|ui| {
        let shown = match &d.move_to {
            None => "Move to…".to_string(),
            Some(None) => "Personal (only me)".into(),
            Some(Some(t)) => targets
                .iter()
                .find(|x| &x.0 == t)
                .map(|x| format!("Team: {}", x.1))
                .unwrap_or_default(),
        };
        egui::ComboBox::from_id_salt("ws-move")
            .selected_text(shown)
            .width(240.0)
            .show_ui(ui, |ui| {
                if team_id.is_some() && ui.selectable_label(d.move_to == Some(None), "Personal (only me)").clicked() {
                    d.move_to = Some(None);
                }
                for (id, name) in &targets {
                    if ui
                        .selectable_label(d.move_to.as_ref() == Some(&Some(id.clone())), format!("Team: {name}"))
                        .clicked()
                    {
                        d.move_to = Some(Some(id.clone()));
                    }
                }
            });
        if super::button_if(ui, d.move_to.is_some(), "Move") {
            let id = d.id.clone();
            match d.move_to.take() {
                Some(None) => ask(
                    todo,
                    "Make this workspace personal?",
                    "Everyone else loses access to it.".into(),
                    "Make personal",
                    Then::MakePersonal(id),
                ),
                Some(Some(t)) => ask(
                    todo,
                    "Move this workspace into the team?",
                    "Everyone in the team will see its collections and environments.".into(),
                    "Move",
                    Then::MoveToTeam(id, t),
                ),
                None => {}
            }
        }
    });
    hint(
        ui,
        match (team_id, targets.is_empty()) {
            (None, true) => "You aren't in a team yet. Create one from the workspace menu, then move this workspace into it.",
            (None, false) => "Everyone in that team will see this workspace, its collections and environments.",
            _ => "Collections and environments come along.",
        },
    );
    section(ui, "Delete");
    if danger_button(ui, "Delete workspace").clicked() {
        ask(
            todo,
            "Delete this workspace?",
            "All its collections and environments are deleted for everyone. This can't be undone.".into(),
            "Delete workspace",
            Then::DeleteWorkspace(d.id.clone()),
        );
    }
}

// ---------------------------------------------------------------------------------------------
// a team

/// A team's people, invite links, workspaces and settings.
pub fn team(ctx: &egui::Context, st: &State, d: &mut TeamDlg, todo: &mut Vec<Job>) -> bool {
    let info = st.me.as_ref().and_then(|m| m.teams.iter().find(|t| t.id == d.id)).cloned();
    let title = info.as_ref().map(|t| t.name.clone()).unwrap_or_else(|| "Team".into());
    frame(ctx, "team", &title, 620.0, false, |ui| {
        let Some(info) = info else {
            hint(ui, "You are no longer in this team.");
            return;
        };
        let my = info.role;
        let manage = my.can_manage();
        let n_people = d.members.ready().map_or(0, Vec::len);
        let n_ws = st.me.as_ref().map_or(0, |m| {
            m.workspaces.iter().filter(|w| w.team_id.as_deref() == Some(d.id.as_str())).count()
        });
        ui.label(
            RichText::new(format!("You're {} here", team::role_label(my).to_lowercase()))
                .color(p().text_faint)
                .small(),
        );
        ui.add_space(6.0);
        let mut tabs = vec![(TeamTab::Members, "Members", n_people)];
        if manage {
            tabs.push((TeamTab::Invite, "Invite", 0));
        }
        tabs.push((TeamTab::Workspaces, "Workspaces", n_ws));
        if manage {
            tabs.push((TeamTab::Settings, "Settings", 0));
        }
        if !tabs.iter().any(|t| t.0 == d.tab) {
            d.tab = TeamTab::Members;
        }
        let items: Vec<_> = tabs.iter().map(|t| crate::widgets::TabItem::new(t.1).count(t.2)).collect();
        let mut sel = tabs.iter().position(|t| t.0 == d.tab).unwrap_or(0);
        if crate::widgets::sub_tabs(ui, &mut sel, &items).changed() {
            d.tab = tabs[sel].0;
        }
        ui.add_space(10.0);
        // one height for every tab, so the window doesn't jump as you switch
        let h = (ui.ctx().content_rect().height() * 0.75 - 130.0).clamp(220.0, 350.0);
        egui::ScrollArea::vertical()
            .id_salt(("team-tab", sel))
            .min_scrolled_height(h)
            .max_height(h)
            .auto_shrink([false, false])
            .show(ui, |ui| match d.tab {
                TeamTab::Members => members(ui, st, d, my, todo),
                TeamTab::Invite => invite(ui, st, d, my, todo),
                TeamTab::Workspaces => workspaces(ui, st, d, my, todo),
                TeamTab::Settings => settings(ui, st, d, my, todo),
            });
    })
}

/// A bordered box for one choice on a page.
fn card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(p().surface)
        .stroke(egui::Stroke::new(1.0, p().border))
        .corner_radius(crate::theme::RADIUS)
        .inner_margin(14.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        });
}

/// The Invite tab: a link (the easy way: people pick their own password) or adding by email.
fn invite(ui: &mut Ui, st: &State, d: &mut TeamDlg, my: Role, todo: &mut Vec<Job>) {
    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Share an invite link").strong().color(p().text));
            ui.label(RichText::new("Easiest").small().color(p().ok));
        });
        hint(
            ui,
            "Send the link in chat or email. They open it, make their account and are in the team. Works for 7 days, up to 25 people.",
        );
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("They join as").color(p().text_weak));
            if let Some(r) = role_combo(ui, "invite-role", d.invite_role, &team::invite_roles(my), true) {
                d.invite_role = r;
            }
            let label = if d.new_link.is_some() { "Make another link" } else { "Create link" };
            if ui::accent_button(ui, label, 110.0).clicked() {
                let id = d.id.clone();
                todo.push(Box::new(move |st| team::create_invite(st, &id)));
            }
        });
        if let Some(l) = d.new_link.clone() {
            ui.add_space(6.0);
            if copy_line(ui, &l) {
                todo.push(Box::new(|st| st.toast("Invite link copied")));
            }
            super::welcome_button(ui, st, Some(&d.name), apiferry_core::welcome::Access::Invite { link: &l }, todo);
            hint(ui, "Copy it now: it is shown only once.");
        }
    });
    ui.add_space(10.0);
    card(ui, |ui| {
        ui.label(RichText::new("Add someone by email").strong().color(p().text));
        let admin = st.me.as_ref().is_some_and(|m| m.user.is_admin);
        hint(
            ui,
            if admin {
                "They are added at once. No account yet? One is made with a temporary password for you to pass on."
            } else {
                "For people who already have an account on this server. For anyone else, share a link."
            },
        );
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let r = ui.add(
                egui::TextEdit::singleline(&mut d.email)
                    .hint_text("name@company.com")
                    .desired_width(230.0),
            );
            if let Some(r) = role_combo(ui, "team-add-role", d.role, &team::assignable(my), true) {
                d.role = r;
            }
            let ok = d.email.contains('@');
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if accent_if(ui, ok, "Add") || (enter && ok) {
                let id = d.id.clone();
                todo.push(Box::new(move |st| team::add_member(st, &id)));
            }
        });
        if let Some((email, pw)) = d.temp.clone() {
            ui.add_space(6.0);
            ui.label(RichText::new(format!("Account made for {email}. Their temporary password:")).color(p().warn));
            if copy_line(ui, &pw) {
                todo.push(Box::new(|st| st.toast("Password copied")));
            }
            let access = apiferry_core::welcome::Access::Account {
                email: &email,
                password: &pw,
            };
            super::welcome_button(ui, st, Some(&d.name), access, todo);
            hint(ui, "Shown only once. At first sign-in they choose their own.");
        }
    });
    if d.invites.is_empty() {
        return;
    }
    ui.add_space(12.0);
    ui.label(
        RichText::new(format!("Open links ({})", d.invites.len()))
            .color(p().text_weak)
            .small(),
    );
    let now = team::now_s();
    for i in &d.invites {
        ui.horizontal(|ui| {
            ui.set_min_height(28.0);
            let role = Role::parse(&i.role).map(team::role_label).unwrap_or("");
            ui.label(RichText::new(format!("{role} link")).color(p().text));
            let left = team::days_left(i.expires_at, now);
            let info = format!(
                "by {} · {} of {} used · ends in {left} {}",
                if left == 1 { "day" } else { "days" },
                i.created_by,
                i.uses,
                i.max_uses
            );
            ui.label(RichText::new(info).color(p().text_faint).small());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui::link(ui, "Revoke").clicked() {
                    ask(
                        todo,
                        "Revoke this invite link?",
                        "Nobody can join with it any more. People who already joined stay.".into(),
                        "Revoke",
                        Then::RevokeInvite {
                            team: d.id.clone(),
                            id: i.id.clone(),
                        },
                    );
                }
            });
        });
    }
}

/// The Members tab: search, then one row per person (picture, name and email, role, remove).
fn members(ui: &mut Ui, st: &State, d: &mut TeamDlg, my: Role, todo: &mut Vec<Job>) {
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut d.search)
                .hint_text("Search people")
                .desired_width(240.0),
        );
        if my.can_manage() {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui::accent_button(ui, "Invite people", 110.0).clicked() {
                    d.tab = TeamTab::Invite;
                }
            });
        }
    });
    ui.add_space(6.0);
    if !loaded(ui, &d.members) {
        return;
    }
    let me = team::my_id(st);
    let q = d.search.trim().to_lowercase();
    let list = d.members.ready().cloned().unwrap_or_default();
    let owners = list.iter().filter(|m| m.role == Role::Owner).count();
    let mut shown = 0;
    for m in &list {
        if !q.is_empty() && !m.name.to_lowercase().contains(&q) && !m.email.to_lowercase().contains(&q) {
            continue;
        }
        shown += 1;
        let is_me = m.user_id == me;
        // a team always keeps one owner: the server refuses, so don't offer it
        let last_owner = m.role == Role::Owner && owners <= 1;
        person_row(ui, m, is_me, |ui| {
            if team::can_remove(my, m.role, is_me) && !last_owner {
                let then = Then::RemoveMember {
                    team: d.id.clone(),
                    user: m.user_id.clone(),
                    leaving: is_me,
                };
                if is_me {
                    if ui::link(ui, "Leave").clicked() {
                        ask(todo, "Leave this team?", "You lose its workspaces.".into(), "Leave", then);
                    }
                } else if ui::icon_button(ui, "trash", "Remove from the team").clicked() {
                    let msg = format!("{} loses this team's workspaces. Only an admin can add them again.", m.name);
                    ask(todo, "Remove from the team?", msg, "Remove", then);
                }
            } else {
                ui.add_space(28.0);
            }
            if team::can_change_role(my, m.role) && !last_owner {
                if let Some(r) = role_combo(ui, ("team", &m.user_id), m.role, &team::assignable(my), true) {
                    let (t, u) = (d.id.clone(), m.user_id.clone());
                    todo.push(Box::new(move |st| team::set_member_role(st, &t, &u, r)));
                }
            } else {
                ui.label(RichText::new(team::role_label(m.role)).color(p().text_weak));
            }
        });
    }
    if shown == 0 {
        hint(ui, "Nobody matches that search.");
    }
}

fn workspaces(ui: &mut Ui, st: &State, d: &mut TeamDlg, my: Role, todo: &mut Vec<Job>) {
    let list: Vec<_> = st
        .me
        .as_ref()
        .map(|m| {
            m.workspaces
                .iter()
                .filter(|w| w.team_id.as_deref() == Some(d.id.as_str()))
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    ui.horizontal(|ui| {
        if list.len() > 6 {
            ui.add(
                egui::TextEdit::singleline(&mut d.ws_search)
                    .hint_text("Find a workspace")
                    .desired_width(240.0),
            );
        }
        if my.can_edit() && ui::link(ui, "+ New workspace").clicked() {
            let id = d.id.clone();
            todo.push(Box::new(move |st| super::run(st, Act::NewWorkspace(Some(id)))));
        }
    });
    ui.add_space(4.0);
    let q = d.ws_search.trim().to_lowercase();
    let mut shown = 0;
    for w in list.iter().filter(|w| q.is_empty() || w.name.to_lowercase().contains(&q)) {
        shown += 1;
        let current = st.workspace_id.as_deref() == Some(w.id.as_str());
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 28.0), egui::Sense::click());
        let hot = ui.rect_contains_pointer(rect);
        if hot {
            ui.painter().rect_filled(rect, crate::theme::RADIUS_SM, p().raised);
        }
        if resp.double_clicked() && !current {
            let id = w.id.clone();
            todo.push(Box::new(move |st| st.switch_workspace(id)));
        }
        let mut row = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(egui::vec2(8.0, 0.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        let (r, _) = row.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
        ui::icon_at(&row, if w.private { "lock" } else { "users" }, r, p().text_faint);
        row.label(RichText::new(&w.name).color(p().text));
        if current {
            row.label(RichText::new("open now").color(p().accent).small());
        } else {
            row.label(
                RichText::new(if w.private { "private" } else { "everyone" })
                    .color(p().text_faint)
                    .small(),
            );
        }
        if hot {
            row.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui::icon_button(ui, "settings", "Workspace settings").clicked() {
                    let id = w.id.clone();
                    todo.push(Box::new(move |st| super::run(st, Act::WorkspaceSettings(id))));
                }
                if !current && ui::link(ui, "Open").clicked() {
                    let id = w.id.clone();
                    todo.push(Box::new(move |st| st.switch_workspace(id)));
                }
            });
        }
    }
    if shown == 0 && !list.is_empty() {
        hint(ui, "No workspace matches that search.");
    }
    ui.add_space(6.0);
    hint(
        ui,
        "Double-click a workspace to open it. Your own workspace joins a team from its Workspace settings, Move.",
    );
}

fn settings(ui: &mut Ui, st: &State, d: &mut TeamDlg, my: Role, todo: &mut Vec<Job>) {
    section(ui, "Team settings");
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut d.name).desired_width(260.0));
        let cur = st
            .me
            .as_ref()
            .and_then(|m| m.teams.iter().find(|t| t.id == d.id))
            .map_or("", |t| t.name.as_str());
        let (name, same) = (d.name.trim().to_string(), d.name.trim() == cur);
        if super::button_if(ui, !name.is_empty() && !same, "Rename team") {
            let (id, n) = (d.id.clone(), name);
            todo.push(Box::new(move |st| team::rename_team(st, &id, n)));
        }
        if my == Role::Owner {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if danger_button(ui, "Delete team").clicked() {
                    ask(
                        todo,
                        "Delete this team?",
                        "All its workspaces, collections and environments are deleted, for everyone. This can't be undone.".into(),
                        "Delete team",
                        Then::DeleteTeam(d.id.clone()),
                    );
                }
            });
        }
    });
}
