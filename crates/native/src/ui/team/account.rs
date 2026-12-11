//! Your account (port of AccountDialog, TwoStep and ApiTokens in crates/web): your name, your
//! password (also the first one after a temporary password, when the dialog can't be closed
//! until it is done), two-step sign-in, and personal API tokens for AI assistants and scripts.
use super::{accent_if, copy_line, frame, hint, loaded, section, Job};
use crate::state::State;
use crate::team::{self, AccountDlg, Load, Then};
use crate::theme::p;
use crate::ui;
use eframe::egui::{self, RichText, Ui};

/// The account dialog.
pub fn show(ctx: &egui::Context, st: &State, d: &mut AccountDlg, todo: &mut Vec<Job>) -> bool {
    let Some(me) = st.me.as_ref() else { return true };
    let must = me.must_change;
    let local = team::is_local(st);
    let title = if must { "Choose your own password" } else { "Account" };
    frame(ctx, "account", title, 520.0, must, |ui| {
        if must {
            hint(
                ui,
                "Your account was set up for you with a temporary password. Choose your own to continue.",
            );
            password(ui, d, true, todo);
            ui.add_space(8.0);
            if ui::link(ui, "Sign out instead").clicked() {
                todo.push(Box::new(|st| {
                    st.team.dialog = None;
                    st.sign_out();
                }));
            }
            return;
        }
        section(ui, "Name");
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut d.name).hint_text("Your name").desired_width(300.0));
            if super::button_if(ui, !d.name.trim().is_empty(), "Save name") {
                todo.push(Box::new(team::save_name));
            }
        });
        if local {
            hint(ui, "On this computer your name shows on what you save.");
        } else {
            hint(
                ui,
                &format!(
                    "You sign in as {}. Teammates see your name on what you save and post.",
                    me.user.email
                ),
            );
            section(ui, "Password");
            password(ui, d, false, todo);
            two_step(ui, d, todo);
        }
        tokens(ui, d, todo);
    })
}

fn password(ui: &mut Ui, d: &mut AccountDlg, must: bool, todo: &mut Vec<Job>) {
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut d.current)
                .password(true)
                .hint_text(if must { "Temporary password" } else { "Current password" })
                .desired_width(170.0),
        );
        ui.add(
            egui::TextEdit::singleline(&mut d.new)
                .password(true)
                .hint_text("New password (8+ characters)")
                .desired_width(200.0),
        );
        let ok = !d.busy && !d.current.is_empty() && d.new.chars().count() >= 8;
        if accent_if(ui, ok, "Change password") {
            todo.push(Box::new(team::change_password));
        }
    });
    hint(ui, "Changing it signs you out everywhere else.");
}

fn two_step(ui: &mut Ui, d: &mut AccountDlg, todo: &mut Vec<Job>) {
    section(ui, "Two-step sign-in");
    if !loaded(ui, &d.totp) {
        return;
    }
    let on = matches!(d.totp, Load::Ready(Some(true)));
    if let Load::Ready(None) = d.totp {
        hint(ui, "This server doesn't offer two-step sign-in.");
        return;
    }
    if on {
        hint(
            ui,
            "On: signing in asks for a code from your authenticator app. To turn it off, enter a current code.",
        );
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut d.code)
                    .hint_text("6-digit code")
                    .desired_width(120.0),
            );
            if super::button_if(ui, d.code.trim().len() >= 6, "Turn off") {
                todo.push(Box::new(|st| team::totp(st, "disable")));
            }
        });
        return;
    }
    match d.setup.clone() {
        None => {
            hint(ui, "Off. Turn it on to also need a code from an authenticator app when signing in.");
            if ui::button(ui, "Turn on").clicked() {
                todo.push(Box::new(|st| team::totp(st, "setup")));
            }
        }
        Some((secret, uri)) => {
            hint(ui, "Add this key to your authenticator app (or copy the setup link into it):");
            let (a, b) = (copy_line(ui, &secret), copy_line(ui, &uri));
            if a || b {
                todo.push(Box::new(|st| st.toast("Copied")));
            }
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut d.code)
                        .hint_text("Code from the app")
                        .desired_width(140.0),
                );
                if accent_if(ui, d.code.trim().len() >= 6, "Turn on") {
                    todo.push(Box::new(|st| team::totp(st, "enable")));
                }
            });
        }
    }
}

fn tokens(ui: &mut Ui, d: &mut AccountDlg, todo: &mut Vec<Job>) {
    section(ui, "API tokens");
    hint(
        ui,
        "For AI assistants (MCP) and scripts. A token acts as you, with your access, until you revoke it.",
    );
    if let Some(t) = d.new_token.clone() {
        ui.add_space(4.0);
        ui.label(RichText::new("Your new token. Copy it now: it is shown only once.").color(p().warn));
        if copy_line(ui, &t) {
            todo.push(Box::new(|st| st.toast("Token copied")));
        }
    }
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut d.token_name)
                .hint_text("Name, e.g. My laptop")
                .desired_width(240.0),
        );
        if super::button_if(ui, !d.token_name.trim().is_empty(), "Create token") {
            todo.push(Box::new(team::create_token));
        }
    });
    if !loaded(ui, &d.tokens) {
        return;
    }
    let list = d.tokens.ready().map(Vec::as_slice).unwrap_or_default();
    if list.is_empty() {
        hint(ui, "No tokens yet.");
        return;
    }
    let now = team::now_s();
    egui::Grid::new("tokens")
        .num_columns(4)
        .striped(true)
        .spacing([14.0, 6.0])
        .show(ui, |ui| {
            for h in ["Name", "Made", "Last used", ""] {
                ui.label(RichText::new(h).color(p().text_faint).small());
            }
            ui.end_row();
            for t in list {
                ui.label(RichText::new(&t.name).color(p().text));
                ui.label(team::ago(t.created_at, now));
                ui.label(if t.last_used > 0 {
                    team::ago(t.last_used, now)
                } else {
                    "Never".into()
                });
                if ui::button(ui, "Revoke").clicked() {
                    let then = Then::RevokeToken(t.id.clone());
                    let msg = format!("Anything using \"{}\" stops working at once.", t.name);
                    todo.push(Box::new(move |st| st.team.ask("Revoke this token?", msg, "Revoke", then)));
                }
                ui.end_row();
            }
        });
}
