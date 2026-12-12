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
            section(ui, "Your name (optional)");
            ui.add(egui::TextEdit::singleline(&mut d.name).hint_text("Your name").desired_width(320.0));
            hint(ui, "Teammates see it on what you save and post. Change it any time in Account.");
            section(ui, "Password");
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
        tokens(ui, d, todo, &st.net.base(), local);
    })
}

fn password(ui: &mut Ui, d: &mut AccountDlg, must: bool, todo: &mut Vec<Job>) {
    // one box per line, each with Show / Hide, so a pasted temporary password can be checked
    let current_hint = if must { "Temporary password" } else { "Current password" };
    ui::secret_edit(ui, "current-password", &mut d.current, 320.0, current_hint, None);
    let r = ui::secret_edit(ui, "new-password", &mut d.new, 320.0, "New password (8+ characters)", None);
    let ok = !d.busy && !d.current.is_empty() && d.new.chars().count() >= 8;
    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    if accent_if(ui, ok, "Change password") || (enter && ok) {
        todo.push(Box::new(team::change_password));
    }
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

fn tokens(ui: &mut Ui, d: &mut AccountDlg, todo: &mut Vec<Job>, base: &str, local: bool) {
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
        setup_picker(ui, base, &t, local, todo);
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

/// AI tools the token can be set up for, and how (formats from each tool's docs; see docs/mcp.md).
const CLIENTS: [&str; 10] = [
    "Claude Code",
    "Gemini CLI",
    "OpenAI Codex CLI",
    "Cursor",
    "VS Code (Copilot)",
    "Windsurf",
    "Cline",
    "Zed",
    "LM Studio",
    "Other (mcp-remote)",
];

/// The text to paste into `client`'s settings (or terminal) to connect it to this server.
pub(crate) fn mcp_setup(client: &str, base: &str, token: &str) -> String {
    let url = format!("{}/mcp", base.trim_end_matches('/'));
    let auth = format!("Bearer {token}");
    let json = |shape: &str| shape.replace("URL", &url).replace("AUTH", &auth);
    match client {
        "Claude Code" => format!("claude mcp add --transport http apiferry {url} --header \"Authorization: {auth}\""),
        "Gemini CLI" => format!("gemini mcp add --transport http --header \"Authorization: {auth}\" apiferry {url}"),
        "OpenAI Codex CLI" => format!(
            "# ~/.codex/config.toml\n[mcp_servers.apiferry]\nurl = \"{url}\"\nhttp_headers = {{ \"Authorization\" = \"{auth}\" }}\n"
        ),
        "Cursor" | "LM Studio" => json(r#"{"mcpServers":{"apiferry":{"url":"URL","headers":{"Authorization":"AUTH"}}}}"#),
        "VS Code (Copilot)" => json(r#"{"servers":{"apiferry":{"type":"http","url":"URL","headers":{"Authorization":"AUTH"}}}}"#),
        "Windsurf" => json(r#"{"mcpServers":{"apiferry":{"serverUrl":"URL","headers":{"Authorization":"AUTH"}}}}"#),
        "Cline" => json(r#"{"mcpServers":{"apiferry":{"type":"streamableHttp","url":"URL","headers":{"Authorization":"AUTH"}}}}"#),
        "Zed" => json(r#""context_servers": {"apiferry": {"url":"URL","headers":{"Authorization":"AUTH"}}}"#),
        _ => format!("npx -y mcp-remote {url} --header \"Authorization:{auth}\""),
    }
}

/// "Copy setup for [tool]": the new token, ready to paste into an AI tool.
fn setup_picker(ui: &mut Ui, base: &str, token: &str, local: bool, todo: &mut Vec<Job>) {
    let id = egui::Id::unique("mcp-setup-client");
    let mut pick: usize = ui.data(|d| d.get_temp(id)).unwrap_or(0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Copy setup for").color(p().text_weak));
        egui::ComboBox::from_id_salt(id).selected_text(CLIENTS[pick]).show_ui(ui, |ui| {
            for (i, c) in CLIENTS.iter().enumerate() {
                ui.selectable_value(&mut pick, i, *c);
            }
        });
        if ui::button(ui, "Copy").clicked() {
            ui.ctx().copy_text(mcp_setup(CLIENTS[pick], base, token));
            let name = CLIENTS[pick];
            todo.push(Box::new(move |st| st.toast(format!("Setup for {name} copied"))));
        }
    });
    ui.data_mut(|d| d.insert_temp(id, pick));
    hint(
        ui,
        if local {
            "Works while this app is open. Any MCP tool works the same way: the address /mcp and this token as an Authorization header."
        } else {
            "Any MCP tool works the same way: the address /mcp and this token as an Authorization header. Claude.ai and ChatGPT need a server reachable from the internet."
        },
    );
}

#[cfg(test)]
mod setup_tests {
    use super::{mcp_setup, CLIENTS};

    #[test]
    fn every_client_gets_the_url_and_token() {
        for c in CLIENTS {
            let s = mcp_setup(c, "http://10.0.0.5:8080/", "af_x");
            assert!(s.contains("http://10.0.0.5:8080/mcp") && s.contains("Bearer af_x"), "{c}: {s}");
            if s.starts_with('{') {
                serde_json::from_str::<serde_json::Value>(&s).unwrap_or_else(|e| panic!("{c}: {e}"));
            }
        }
    }
}
