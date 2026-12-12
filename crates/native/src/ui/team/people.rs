//! Workspaces and teams (port of the team dialogs in crates/web/src/modals.rs): create a
//! workspace or team, a workspace's settings (name, who can see it, its people, move, delete)
//! and a team's (add people, invite links, members and roles, its workspaces, rename, delete).
use super::{accent_if, copy_line, danger_button, frame, hint, loaded, role_combo, section, Act, Job};
use crate::state::State;
use crate::team::{self, NewWorkspaceDlg, TeamDlg, Then, WorkspaceDlg};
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
    let title = format!("Workspace: {}", ws.as_ref().map(|w| w.name.as_str()).unwrap_or(d.name.as_str()));
    frame(ctx, "ws", &title, 600.0, false, |ui| {
        let Some(ws) = ws else {
            hint(ui, "You no longer have access to this workspace.");
            return;
        };
        let manage = ws.role.can_manage();
        let owner = ws.role == Role::Owner;
        let id = d.id.clone();
        ui.horizontal(|ui| {
            ui.add_enabled(manage, egui::TextEdit::singleline(&mut d.name).desired_width(300.0));
            if super::button_if(ui, manage && !d.name.trim().is_empty(), "Rename") {
                let (id, n) = (id.clone(), d.name.trim().to_string());
                todo.push(Box::new(move |st| {
                    team::update_workspace(st, &id, json!({ "name": n }), "Workspace renamed")
                }));
            }
        });
        section(ui, "Who can see it");
        match &ws.team_id {
            None => hint(ui, "Personal: only you. Move it into a team (below) to share it."),
            Some(t) => {
                let team_name = st
                    .me
                    .as_ref()
                    .and_then(|m| m.teams.iter().find(|x| &x.id == t))
                    .map(|x| x.name.clone())
                    .unwrap_or_default();
                ui.add_enabled_ui(manage, |ui| {
                    let open = ui.radio(!ws.private, format!("Everyone in the team \"{team_name}\""));
                    let private = ui.radio(ws.private, "Private: only the people listed below (and the team's admins)");
                    if open.clicked() && ws.private {
                        let id = id.clone();
                        todo.push(Box::new(move |st| {
                            team::update_workspace(st, &id, json!({ "private": false }), "Now open to the whole team")
                        }));
                    }
                    if private.clicked() && !ws.private {
                        let id = id.clone();
                        todo.push(Box::new(move |st| {
                            team::update_workspace(st, &id, json!({ "private": true }), "Now private")
                        }));
                    }
                });
                people(ui, st, d, ws.role, ws.private, todo);
            }
        }
        if owner {
            move_and_delete(ui, st, d, ws.team_id.as_deref(), todo);
        }
    })
}

fn people(ui: &mut Ui, st: &State, d: &mut WorkspaceDlg, my: Role, private: bool, todo: &mut Vec<Job>) {
    section(ui, "People");
    if !loaded(ui, &d.members) {
        return;
    }
    let me = team::my_id(st);
    let manage = my.can_manage();
    let members = d.members.ready().cloned().unwrap_or_default();
    egui::Grid::new("ws-people")
        .num_columns(4)
        .striped(true)
        .spacing([14.0, 6.0])
        .show(ui, |ui| {
            for m in &members {
                let is_me = m.user_id == me;
                name_cell(ui, m, is_me);
                ui.label(RichText::new(&m.email).color(p().text_weak));
                ui.horizontal(|ui| {
                    let roles = team::assignable(my);
                    let can = team::can_change_role(my, m.role);
                    if let Some(r) = role_combo(ui, ("ws", &m.user_id), m.role, &roles, can) {
                        let (ws, u) = (d.id.clone(), m.user_id.clone());
                        todo.push(Box::new(move |st| team::set_workspace_member(st, &ws, &u, r, false)));
                    }
                    if m.via_team {
                        ui.label(RichText::new("from the team").color(p().text_faint).small());
                    }
                });
                if !m.via_team && (manage || is_me) && ui::button(ui, if is_me { "Leave" } else { "Remove" }).clicked() {
                    let then = Then::RemoveWorkspaceMember {
                        ws: d.id.clone(),
                        user: m.user_id.clone(),
                    };
                    let msg = if private {
                        format!("{} will lose access to this private workspace.", m.name)
                    } else {
                        format!("{} keeps their team role here; only the role given in this workspace goes.", m.name)
                    };
                    ask(todo, "Take away this role?", msg, "Remove", then);
                } else {
                    ui.label("");
                }
                ui.end_row();
            }
        });
    // teammates without their own role here yet
    let have: Vec<&str> = members.iter().filter(|m| !m.via_team).map(|m| m.user_id.as_str()).collect();
    let addable: Vec<&Member> = d.teammates.iter().filter(|m| !have.contains(&m.user_id.as_str())).collect();
    if manage && !addable.is_empty() {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let shown = d
                .add_user
                .as_ref()
                .and_then(|u| addable.iter().find(|m| &m.user_id == u))
                .map(|m| m.name.clone())
                .unwrap_or_else(|| "Choose a teammate…".into());
            egui::ComboBox::from_id_salt("ws-add-user")
                .selected_text(shown)
                .width(220.0)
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
            let roles = team::invite_roles(my);
            if let Some(r) = role_combo(ui, "ws-add-role", d.add_role, &roles, true) {
                d.add_role = r;
            }
            if super::button_if(ui, d.add_user.is_some(), "Add to workspace") {
                if let Some(u) = d.add_user.take() {
                    let (ws, r) = (d.id.clone(), d.add_role);
                    todo.push(Box::new(move |st| team::set_workspace_member(st, &ws, &u, r, true)));
                }
            }
        });
    }
    hint(
        ui,
        if private {
            "Only these people can open this workspace. New people join the team first (the team's Members and invites)."
        } else {
            "Everyone in the team has their team role here. Give someone their own role to raise it in this workspace only."
        },
    );
}

fn name_cell(ui: &mut Ui, m: &Member, is_me: bool) {
    let you = if is_me { " (you)" } else { "" };
    ui.label(RichText::new(format!("{}{you}", m.name)).color(p().text));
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
                Some(Some(t)) => todo.push(Box::new(move |st| {
                    team::update_workspace(st, &id, json!({ "team_id": t }), "Moved: the team can see it now")
                })),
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
    let title = format!("Team: {}", info.as_ref().map(|t| t.name.as_str()).unwrap_or(""));
    frame(ctx, "team", &title, 640.0, false, |ui| {
        let Some(info) = info else {
            hint(ui, "You are no longer in this team.");
            return;
        };
        let my = info.role;
        if my.can_manage() {
            add_people(ui, st, d, my, todo);
            invites(ui, st, d, my, todo);
        }
        members(ui, st, d, my, todo);
        workspaces(ui, st, d, my, todo);
        if my.can_manage() {
            settings(ui, d, my, todo);
        }
    })
}

fn add_people(ui: &mut Ui, st: &State, d: &mut TeamDlg, my: Role, todo: &mut Vec<Job>) {
    section(ui, "Add people");
    ui.horizontal(|ui| {
        let r = ui.add(
            egui::TextEdit::singleline(&mut d.email)
                .hint_text("teammate@example.com")
                .desired_width(260.0),
        );
        let roles = team::assignable(my);
        if let Some(r) = role_combo(ui, "team-add-role", d.role, &roles, true) {
            d.role = r;
        }
        let ok = d.email.contains('@');
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if accent_if(ui, ok, "Add to team") || (enter && ok) {
            let id = d.id.clone();
            todo.push(Box::new(move |st| team::add_member(st, &id)));
        }
    });
    let admin = st.me.as_ref().is_some_and(|m| m.user.is_admin);
    hint(
        ui,
        if admin {
            "No account for that email yet? One is made, with a temporary password for you to pass on. Or share an invite link and people sign up themselves."
        } else {
            "For people who already have an account on this server. Anyone else joins with an invite link (below) and chooses their own password."
        },
    );
    if let Some((email, pw)) = d.temp.clone() {
        ui.add_space(6.0);
        ui.label(RichText::new(format!("Account made for {email}. Temporary password:")).color(p().warn));
        if copy_line(ui, &pw) {
            todo.push(Box::new(|st| st.toast("Password copied")));
        }
        let access = apiferry_core::welcome::Access::Account {
            email: &email,
            password: &pw,
        };
        super::welcome_button(ui, st, Some(&d.name), access, todo);
        hint(ui, "It is shown only once. Pass it on; at first sign-in they choose their own.");
    }
}

fn invites(ui: &mut Ui, st: &State, d: &mut TeamDlg, my: Role, todo: &mut Vec<Job>) {
    section(ui, "Invite link");
    ui.horizontal(|ui| {
        let roles = team::invite_roles(my);
        if let Some(r) = role_combo(ui, "invite-role", d.invite_role, &roles, true) {
            d.invite_role = r;
        }
        if ui::button(ui, "Create invite link").clicked() {
            let id = d.id.clone();
            todo.push(Box::new(move |st| team::create_invite(st, &id)));
        }
    });
    if let Some(l) = d.new_link.clone() {
        if copy_line(ui, &l) {
            todo.push(Box::new(|st| st.toast("Invite link copied")));
        }
        super::welcome_button(ui, st, Some(&d.name), apiferry_core::welcome::Access::Invite { link: &l }, todo);
        hint(ui, "Valid for 7 days, up to 25 people. It is shown only once.");
    }
    if d.invites.is_empty() {
        return;
    }
    let now = team::now_s();
    egui::Grid::new("invites")
        .num_columns(5)
        .striped(true)
        .spacing([14.0, 6.0])
        .show(ui, |ui| {
            for h in ["Role", "Made by", "Used", "Expires", ""] {
                ui.label(RichText::new(h).color(p().text_faint).small());
            }
            ui.end_row();
            for i in &d.invites {
                let role = Role::parse(&i.role).map(team::role_label).unwrap_or("");
                ui.label(role);
                ui.label(&i.created_by);
                ui.label(format!("{} of {}", i.uses, i.max_uses));
                ui.label(format!("in {} days", team::days_left(i.expires_at, now)));
                if ui::button(ui, "Revoke").clicked() {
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
                ui.end_row();
            }
        });
}

fn members(ui: &mut Ui, st: &State, d: &mut TeamDlg, my: Role, todo: &mut Vec<Job>) {
    section(ui, "Members");
    if !loaded(ui, &d.members) {
        return;
    }
    let me = team::my_id(st);
    egui::Grid::new("team-members")
        .num_columns(4)
        .striped(true)
        .spacing([14.0, 6.0])
        .show(ui, |ui| {
            let list = d.members.ready().map(Vec::as_slice).unwrap_or_default();
            let owners = list.iter().filter(|m| m.role == Role::Owner).count();
            for m in list {
                let is_me = m.user_id == me;
                // a team always keeps one owner: the server refuses, so don't offer it
                let last_owner = m.role == Role::Owner && owners <= 1;
                name_cell(ui, m, is_me);
                ui.label(RichText::new(&m.email).color(p().text_weak));
                let roles = team::assignable(my);
                let can_change = team::can_change_role(my, m.role) && !last_owner;
                if let Some(r) = role_combo(ui, ("team", &m.user_id), m.role, &roles, can_change) {
                    let (t, u) = (d.id.clone(), m.user_id.clone());
                    todo.push(Box::new(move |st| team::set_member_role(st, &t, &u, r)));
                }
                if team::can_remove(my, m.role, is_me) && !last_owner {
                    if ui::button(ui, if is_me { "Leave" } else { "Remove" }).clicked() {
                        let then = Then::RemoveMember {
                            team: d.id.clone(),
                            user: m.user_id.clone(),
                            leaving: is_me,
                        };
                        if is_me {
                            ask(todo, "Leave this team?", "You lose its workspaces.".into(), "Leave", then);
                        } else {
                            let msg = format!("{} loses this team's workspaces. Only an admin can add them again.", m.name);
                            ask(todo, "Remove from the team?", msg, "Remove", then);
                        }
                    }
                } else {
                    ui.label("");
                }
                ui.end_row();
            }
        });
}

fn workspaces(ui: &mut Ui, st: &State, d: &TeamDlg, my: Role, todo: &mut Vec<Job>) {
    section(ui, "Workspaces of this team");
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
    for w in list {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
            ui::icon_at(ui, if w.private { "lock" } else { "users" }, r, p().text_weak);
            ui.label(RichText::new(&w.name).color(p().text));
            ui.label(
                RichText::new(if w.private {
                    "Private: only the people added to it"
                } else {
                    "Everyone in the team"
                })
                .color(p().text_faint)
                .small(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui::button(ui, "Settings").clicked() {
                    let id = w.id.clone();
                    todo.push(Box::new(move |st| super::run(st, Act::WorkspaceSettings(id))));
                }
                if st.workspace_id.as_deref() != Some(w.id.as_str()) && ui::button(ui, "Open").clicked() {
                    let id = w.id.clone();
                    todo.push(Box::new(move |st| st.switch_workspace(id)));
                }
            });
        });
    }
    ui.horizontal(|ui| {
        if my.can_edit() && ui::button(ui, "New workspace").clicked() {
            let id = d.id.clone();
            todo.push(Box::new(move |st| super::run(st, Act::NewWorkspace(Some(id)))));
        }
        hint(ui, "Your own workspace joins a team from its Workspace settings, Move.");
    });
}

fn settings(ui: &mut Ui, d: &mut TeamDlg, my: Role, todo: &mut Vec<Job>) {
    section(ui, "Team settings");
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut d.name).desired_width(260.0));
        if super::button_if(ui, !d.name.trim().is_empty(), "Rename team") {
            let (id, n) = (d.id.clone(), d.name.clone());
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
