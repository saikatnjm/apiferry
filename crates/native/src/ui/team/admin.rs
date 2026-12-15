//! Server admin (for the server's admins): People (add, make admin, reset password, delete),
//! Requests ("Forgot password?" waiting for an answer) and Server (team updates, audit log).
//!
//! Password resets need no email: Approve (or Reset password) shows a short code that the admin
//! tells the person in person or in chat; they type it on the sign-in screen with a new password.
use super::{accent_if, copy_line, frame, hint, loaded, section, Job};
use crate::state::State;
use crate::team::{self, AdminDlg, AdminPage, Then};
use crate::theme::p;
use crate::ui;
use eframe::egui::{self, RichText, Ui};

pub fn show(ctx: &egui::Context, st: &State, d: &mut AdminDlg, todo: &mut Vec<Job>) -> bool {
    let pending = st.team.reset_pending;
    frame(ctx, "admin", "Server admin", 640.0, false, |ui| {
        ui.horizontal(|ui| {
            for (page, label) in [
                (AdminPage::People, "People".to_string()),
                (
                    AdminPage::Requests,
                    if pending > 0 {
                        format!("Requests ({pending})")
                    } else {
                        "Requests".into()
                    },
                ),
                (AdminPage::Tools, "AI tools".to_string()),
                (AdminPage::Server, "Server".to_string()),
            ] {
                if ui.selectable_label(d.page == page, label).clicked() {
                    d.page = page;
                }
            }
        });
        ui.separator();
        if let Some(c) = d.code.clone() {
            code_box(ui, d, &c, todo);
        }
        match d.page {
            AdminPage::People => people(ui, st, d, todo),
            AdminPage::Requests => requests(ui, st, d, todo),
            AdminPage::Tools => tools(ui, d, todo),
            AdminPage::Server => server(ui, st, d, todo),
        }
    })
}

/// The code just made: big, copyable, with who it is for and what they do with it.
fn code_box(ui: &mut Ui, d: &mut AdminDlg, c: &team::IssuedCode, todo: &mut Vec<Job>) {
    egui::Frame::new()
        .fill(crate::theme::alpha(p().accent, 0.08))
        .stroke(egui::Stroke::new(1.0, p().accent))
        .corner_radius(8)
        .inner_margin(14)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                crate::ui::team::avatar(ui, &c.name);
                ui.vertical(|ui| {
                    ui.label(RichText::new(format!("Reset code for {}", c.name)).strong().color(p().text));
                    ui.label(RichText::new(&c.email).small().color(p().text_faint));
                });
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(&c.code).font(crate::theme::mono(30.0)).color(p().accent));
                ui.add_space(12.0);
                if ui::accent_button(ui, "Copy code", 100.0).clicked() {
                    ui.ctx().copy_text(c.code.clone());
                    todo.push(Box::new(|st| st.toast("Code copied")));
                }
            });
            ui.add_space(6.0);
            ui.label(RichText::new("What to tell them").small().strong().color(p().text_weak));
            for line in [
                "1. Give them this code in person or by phone.".to_string(),
                "2. On the sign-in screen they click Forgot password?, then I already have a code.".to_string(),
                "3. They type their email, the code and a new password.".to_string(),
                format!("The code works once, for {} minutes.", c.minutes),
            ] {
                ui.label(RichText::new(line).small().color(p().text_weak));
            }
            ui.add_space(6.0);
            if ui::button(ui, "Done").clicked() {
                d.code = None;
            }
        });
    ui.add_space(8.0);
}

fn people(ui: &mut Ui, st: &State, d: &mut AdminDlg, todo: &mut Vec<Job>) {
    section(ui, "Add a person");
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut d.new_email).hint_text("Email").desired_width(220.0));
        ui.add(
            egui::TextEdit::singleline(&mut d.new_name)
                .hint_text("Name (optional)")
                .desired_width(150.0),
        );
        ui.checkbox(&mut d.new_admin, "Admin");
        if accent_if(ui, !d.busy && d.new_email.contains('@'), "Add") {
            todo.push(Box::new(team::create_user));
        }
    });
    hint(
        ui,
        "They get a temporary password, shown once here, and show as Pending. Once they sign in and choose their own password, they appear under Requests: approve them there to add them to a team.",
    );
    if let Some((email, pw)) = d.created.clone() {
        ui.label(RichText::new(format!("Temporary password for {email}. Pass it on: it is shown only now.")).color(p().warn));
        if copy_line(ui, &pw) {
            todo.push(Box::new(|st| st.toast("Password copied")));
        }
        let access = apiferry_core::welcome::Access::Account {
            email: &email,
            password: &pw,
        };
        super::welcome_button(ui, st, None, access, todo);
    }

    section(ui, "People on this server");
    ui.add(
        egui::TextEdit::singleline(&mut d.search)
            .hint_text("Search by name or email")
            .desired_width(260.0),
    );
    if !loaded(ui, &d.users) {
        return;
    }
    let me = st.me.as_ref().map(|m| m.user.id.clone()).unwrap_or_default();
    let q = d.search.trim().to_lowercase();
    let list: Vec<_> = d
        .users
        .ready()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter(|u| q.is_empty() || u.name.to_lowercase().contains(&q) || u.email.to_lowercase().contains(&q))
        .cloned()
        .collect();
    let admins = d.users.ready().map(|l| l.iter().filter(|u| u.is_admin).count()).unwrap_or(0);
    if admins == 1 {
        hint(ui, "Tip: make a second admin, so someone can approve your own password reset.");
    }
    egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
        egui::Grid::new("admin-people")
            .num_columns(3)
            .striped(true)
            .spacing([14.0, 6.0])
            .show(ui, |ui| {
                // names and emails on one line: wrapping lets the column shrink to a sliver
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                for u in &list {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(&u.name).color(p().text));
                        ui.label(RichText::new(&u.email).color(p().text_faint).small());
                    });
                    match d.pending.get(&u.id).map(String::as_str) {
                        Some("invited") => pending_tag(ui, "Pending", "Hasn't signed in yet"),
                        Some(_) => pending_tag(ui, "Pending", "Asked to join: approve under Requests"),
                        None => {
                            ui.label(if u.is_admin { "Admin" } else { "Member" });
                        }
                    }
                    ui.horizontal(|ui| {
                        if ui::button(ui, "Reset password").clicked() {
                            let id = u.id.clone();
                            todo.push(Box::new(move |st| team::reset_code_for(st, id)));
                        }
                        let mine = u.id == me;
                        ui.menu_button("More", |ui| {
                            if !mine {
                                let (on, text) = if u.is_admin {
                                    (false, "Remove admin")
                                } else {
                                    (true, "Make admin")
                                };
                                if ui::menu_item(ui, "users", text) {
                                    let id = u.id.clone();
                                    todo.push(Box::new(move |st| team::set_server_admin(st, id, on)));
                                }
                            }
                            if ui::menu_item(ui, "lock", "Turn off two-step sign-in") {
                                let id = u.id.clone();
                                todo.push(Box::new(move |st| team::reset_two_step(st, id)));
                            }
                            if !mine && ui::menu_item(ui, "trash", "Delete account") {
                                let (id, name) = (u.id.clone(), u.name.clone());
                                todo.push(Box::new(move |st| {
                                    st.team.ask(
                                        "Delete account?",
                                        format!("{name} can no longer sign in. What they saved stays with their teams."),
                                        "Delete",
                                        Then::DeleteUser(id),
                                    )
                                }));
                            }
                        });
                    });
                    ui.end_row();
                }
            });
    });
}

/// "Pending" with the reason on hover: not in a team yet.
fn pending_tag(ui: &mut Ui, tag: &str, why: &str) {
    ui.label(RichText::new(tag).color(p().warn)).on_hover_text(why);
}

/// People with an account but no team: add them to one (as editors) or turn them down.
fn access_requests(ui: &mut Ui, st: &State, d: &AdminDlg, todo: &mut Vec<Job>) {
    if d.access.is_empty() {
        return;
    }
    section(ui, &format!("Team access ({})", d.access.len()));
    let team = team::new_person_team(st, &None);
    hint(
        ui,
        "They have an account but no team yet, so they see no team workspaces. Add them if you know them: they join as editors (change it in the team's Members).",
    );
    let now = team::now_s();
    for r in &d.access {
        request_card(
            ui,
            &r.user.name,
            &format!("{} wants to join your team", r.user.name),
            &format!("{} · asked {}", r.user.email, team::ago(r.created_at, now)),
            |ui| {
                if ui::button(ui, "Decline").clicked() {
                    let id = r.user.id.clone();
                    todo.push(Box::new(move |st| team::deny_access(st, id)));
                }
                if let Some(t) = &team {
                    if accent_if(ui, true, &format!("Add to {}", t.1)) {
                        let (t, email) = (t.clone(), r.user.email.clone());
                        todo.push(Box::new(move |st| team::add_to_team(st, t, email)));
                    }
                }
            },
        );
    }
}

/// One request: picture, what they want, details, and the buttons on the right (added right to left).
fn request_card(ui: &mut Ui, name: &str, title: &str, detail: &str, buttons: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(p().raised)
        .stroke(egui::Stroke::new(1.0, p().border))
        .corner_radius(8)
        .inner_margin(12)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                crate::ui::team::avatar(ui, name);
                ui.vertical(|ui| {
                    ui.label(RichText::new(title).strong().color(p().text));
                    ui.label(RichText::new(detail).small().color(p().text_faint));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), buttons);
            });
        });
    ui.add_space(6.0);
}

fn requests(ui: &mut Ui, st: &State, d: &mut AdminDlg, todo: &mut Vec<Job>) {
    access_requests(ui, st, d, todo);
    let n = d.requests.ready().map(|l| l.len()).unwrap_or(0);
    section(
        ui,
        &if n > 0 {
            format!("Password resets ({n})")
        } else {
            "Password resets".to_string()
        },
    );
    hint(
        ui,
        "Someone clicked Forgot password? on the sign-in screen. Approve only if you know it's really them \
         (ask them): you get a code to give them, and only that code lets them set a new password.",
    );
    if !loaded(ui, &d.requests) {
        return;
    }
    let list = d.requests.ready().cloned().unwrap_or_default();
    if list.is_empty() {
        ui.add_space(8.0);
        ui.label(RichText::new("No one is waiting for a reset.").color(p().text_faint));
        return;
    }
    let now = team::now_s();
    for r in &list {
        request_card(
            ui,
            &r.user.name,
            &format!("{} forgot their password", r.user.name),
            &format!("{} · asked {} · from {}", r.user.email, team::ago(r.created_at, now), r.ip),
            |ui| {
                if ui::button(ui, "Decline").on_hover_text("Not them, or they didn't ask").clicked() {
                    let id = r.id.clone();
                    todo.push(Box::new(move |st| team::deny_reset(st, id)));
                }
                if accent_if(ui, !d.busy, "Approve & get code") {
                    d.busy = true;
                    let id = r.id.clone();
                    todo.push(Box::new(move |st| team::approve_reset(st, id)));
                }
            },
        );
    }
}

/// AI tools in use: who, which tool, on which token, and a way to cut one off.
fn tools(ui: &mut Ui, d: &mut AdminDlg, todo: &mut Vec<Job>) {
    section(ui, "AI tools in use");
    hint(
        ui,
        "AI assistants connected with a personal token. Revoke a token to stop the tools using it.",
    );
    if !loaded(ui, &d.tools) {
        return;
    }
    let all = d.tools.ready().map(Vec::as_slice).unwrap_or_default();
    let n = |max: i64| all.iter().filter(|r| r.seen_ago < max).count();
    let counts = [n(300), n(86_400), all.len()];
    ui.horizontal(|ui| {
        for (i, label) in ["Active now", "Today", "All"].into_iter().enumerate() {
            if ui
                .selectable_label(usize::from(d.tools_filter) == i, format!("{label} {}", counts[i]))
                .clicked()
            {
                d.tools_filter = i as u8;
            }
        }
    });
    let max = [300, 86_400, i64::MAX][usize::from(d.tools_filter).min(2)];
    let rows: Vec<_> = all.iter().filter(|r| r.seen_ago < max).collect();
    if rows.is_empty() {
        hint(
            ui,
            if all.is_empty() {
                "Nobody has connected an AI tool yet."
            } else {
                "None in this period."
            },
        );
        return;
    }
    egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
        egui::Grid::new("admin-tools")
            .num_columns(5)
            .striped(true)
            .spacing([14.0, 6.0])
            .show(ui, |ui| {
                for h in ["Member", "Tool", "Token", "Last active", ""] {
                    ui.label(RichText::new(h).color(p().text_faint).small());
                }
                ui.end_row();
                for r in rows {
                    ui.label(RichText::new(&r.user_name).color(p().text));
                    ui.horizontal(|ui| {
                        super::tool_dot(ui, r.seen_ago < 300);
                        ui.label(RichText::new(format!("{} {}", r.name, r.version).trim()).color(p().text_weak));
                    });
                    ui.label(RichText::new(&r.token_name).color(p().text_weak));
                    ui.label(RichText::new(team::age_short(r.seen_ago)).color(p().text_faint));
                    if ui::button(ui, "Revoke").clicked() {
                        let (id, msg) = (
                            r.token_id.clone(),
                            format!(
                                "Revoke {}'s token '{}'? The AI tools using it stop working.",
                                r.user_name, r.token_name
                            ),
                        );
                        todo.push(Box::new(move |st| {
                            st.team.ask("Revoke this token?", msg, "Revoke", Then::AdminRevokeToken(id))
                        }));
                    }
                    ui.end_row();
                }
            });
    });
}

fn server(ui: &mut Ui, st: &State, d: &mut AdminDlg, todo: &mut Vec<Job>) {
    section(ui, "Team updates");
    let mut on = st.me.as_ref().is_some_and(|m| m.notices);
    if ui
        .checkbox(&mut on, "A feed in every workspace where people tell the team what they changed")
        .changed()
    {
        todo.push(Box::new(move |st| team::set_team_updates(st, on)));
    }
    git_backup(ui, d, todo);
    section(ui, "Sign-in methods");
    hint(
        ui,
        "Single sign-on, company directory (LDAP) and two-step codes are set up in the browser app.",
    );
    if ui::button(ui, "Open in the browser").clicked() {
        if let crate::state::Conn::Server(id) = &st.conn {
            if let Some(s) = st.servers.get(id) {
                ui.ctx().open_url(egui::OpenUrl::new_tab(s.url.clone()));
            }
        }
    }
    section(ui, "Audit log");
    if !loaded(ui, &d.audit) {
        return;
    }
    let now = team::now_s();
    egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
        egui::Grid::new("admin-audit")
            .num_columns(3)
            .striped(true)
            .spacing([12.0, 4.0])
            .show(ui, |ui| {
                for a in d.audit.ready().map(Vec::as_slice).unwrap_or_default() {
                    ui.label(RichText::new(team::ago(a.at, now)).color(p().text_faint).small());
                    ui.label(RichText::new(format!("{} ({})", a.actor, a.ip)).color(p().text_weak).small());
                    ui.label(RichText::new(format!("{} {}", a.action, a.target)).color(p().text).small());
                    ui.end_row();
                }
            });
    });
}

/// Team backup to Git: every team workspace as files in a Git folder on the server machine.
fn git_backup(ui: &mut Ui, d: &mut AdminDlg, todo: &mut Vec<Job>) {
    section(ui, "Back up to Git");
    hint(
        ui,
        "Every team workspace as readable files in a Git folder on the server machine, committed a few seconds after changes. Personal workspaces are not included. Off by default.",
    );
    if !loaded(ui, &d.git) {
        return;
    }
    let info = d.git.ready().cloned().unwrap_or_default();
    if info["git"].as_bool() == Some(false) {
        ui.label(RichText::new("Git isn't installed on the server machine, so this is off.").color(p().warn));
        return;
    }
    let g = &mut d.git_cfg;
    ui.checkbox(&mut g.on, "Back up team workspaces");
    ui.horizontal(|ui| {
        ui.label(RichText::new("Folder on the server").color(p().text_weak));
        ui.add(
            egui::TextEdit::singleline(&mut g.folder)
                .hint_text("~/apiferry-team-backup")
                .desired_width(300.0),
        );
    });
    ui.horizontal(|ui| {
        ui.label(RichText::new("Push to").color(p().text_weak));
        ui.add(
            egui::TextEdit::singleline(&mut g.remote)
                .hint_text("optional: git@github.com:company/api-backup.git")
                .desired_width(352.0),
        );
    });
    hint(
        ui,
        "Use a private repository. Pushing uses the Git sign-in set up for the account that runs the server.",
    );
    ui.checkbox(&mut g.secrets, "Include tokens, passwords and secret variables");
    if g.secrets {
        ui.label(
            RichText::new("Anyone who can read the folder or the repository can use them.")
                .small()
                .color(p().warn),
        );
    }
    let changed = serde_json::from_value::<team::GitCfg>(info["config"].clone()).unwrap_or_default() != *g;
    let ready = !g.on || !g.folder.trim().is_empty();
    if accent_if(ui, changed && ready, "Save") {
        todo.push(Box::new(team::save_git));
    }
    if let Some(msg) = info["last"]["msg"].as_str() {
        let at = info["last"]["at"].as_i64().unwrap_or(0);
        ui.label(
            RichText::new(format!("Last backup: {msg} · {}", team::ago(at, team::now_s())))
                .small()
                .color(p().text_weak),
        );
    }
}
