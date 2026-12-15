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
        tokens(ui, d, todo, &st.net.base());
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

fn tokens(ui: &mut Ui, d: &mut AccountDlg, todo: &mut Vec<Job>, base: &str) {
    ui.add_space(12.0);
    ui.separator();
    ui.add_space(6.0);
    let head = ui.label(RichText::new("AI tools").strong().color(p().text_weak));
    if std::mem::take(&mut d.focus) {
        head.scroll_to_me(Some(egui::Align::TOP));
    }
    hint(ui, "Let Claude, Cursor and other AI tools read and edit your collections, as you.");
    ui.add_space(4.0);
    let showing = d.new_token.is_some() && d.watch.is_some();
    ui.horizontal(|ui| {
        let picked = d.pick.map(|i| CLIENTS[i]).unwrap_or("Choose your tool…");
        let before = d.pick;
        egui::ComboBox::from_id_salt("ai-tool")
            .selected_text(picked)
            .width(210.0)
            .show_ui(ui, |ui| {
                for (i, c) in CLIENTS.iter().enumerate() {
                    ui.selectable_value(&mut d.pick, Some(i), *c);
                }
            });
        if d.pick != before {
            d.watch = None;
            d.new_token = None;
        }
        if !showing && accent_if(ui, d.pick.is_some(), "Connect") {
            if let Some(i) = d.pick {
                let tool = CLIENTS[i];
                todo.push(Box::new(move |st| team::create_connect(st, tool)));
            }
        }
    });
    if let Some(i) = d.pick {
        let tool = CLIENTS[i];
        hint(ui, tool_hint(tool));
        if let (Some(t), true) = (d.new_token.clone(), showing) {
            ui.add_space(6.0);
            card(ui, |ui| {
                ui.label(
                    RichText::new("Paste this into your tool. The token in it is shown only once.")
                        .color(p().warn)
                        .small(),
                );
                let text = mcp_setup(tool, base, &t);
                ui.add(
                    egui::TextEdit::multiline(&mut text.as_str())
                        .font(crate::theme::mono(12.0))
                        .desired_width(f32::INFINITY)
                        .desired_rows(3),
                );
                if tool_is_json(tool) {
                    hint(ui, "If the file already lists other servers, add only the apiferry part.");
                }
                let list = d.tokens.ready().map(Vec::as_slice).unwrap_or_default();
                let seen = d.watching(list).flatten();
                ui.horizontal(|ui| {
                    if ui::button(ui, "Copy").clicked() {
                        ui.ctx().copy_text(text.clone());
                        todo.push(Box::new(|st| st.toast("Setup copied")));
                    }
                    super::tool_dot(ui, seen.is_some());
                    match &seen {
                        Some(l) => ui.label(RichText::new(format!("Connected: {l}")).color(p().ok)),
                        None => ui.add(
                            egui::Label::new(
                                RichText::new(format!("Waiting for {tool}… Restart it if it was open."))
                                    .color(p().text_faint)
                                    .small(),
                            )
                            .wrap(),
                        ),
                    };
                    if seen.is_some() && ui::button(ui, "Done").clicked() {
                        d.pick = None;
                        d.watch = None;
                        d.new_token = None;
                    }
                });
            });
        }
    }

    section(ui, "Your tokens");
    if d.watch.is_none() {
        if let Some(t) = d.new_token.clone() {
            ui.label(
                RichText::new("Your new token. Copy it now: it is shown only once.")
                    .color(p().warn)
                    .small(),
            );
            if copy_line(ui, &t) {
                todo.push(Box::new(|st| st.toast("Token copied")));
            }
            ui.add_space(4.0);
        }
    }
    if loaded(ui, &d.tokens) {
        let list = d.tokens.ready().map(Vec::as_slice).unwrap_or_default();
        if list.is_empty() {
            hint(ui, "None yet. Connecting an AI tool makes one for it.");
        }
        let now = team::now_s();
        for t in list {
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(&t.name).strong().color(p().text));
                        let used = if t.last_used > 0 {
                            format!("used {}", team::ago(t.last_used, now))
                        } else {
                            "never used".into()
                        };
                        ui.label(
                            RichText::new(format!("made {} · {used}", team::ago(t.created_at, now)))
                                .color(p().text_faint)
                                .small(),
                        );
                        for c in &t.clients {
                            ui.horizontal(|ui| {
                                super::tool_dot(ui, c.active());
                                let when = if c.active() {
                                    "active now".to_string()
                                } else {
                                    format!("seen {}", team::age_short(c.seen_ago))
                                };
                                ui.label(RichText::new(c.label()).color(p().text_weak).small());
                                ui.label(RichText::new(when).color(p().text_faint).small());
                            });
                        }
                    });
                    ui::right_row(ui, |ui| {
                        let r = ui
                            .add(egui::Button::new(RichText::new("Revoke").color(p().err).small()).frame(false))
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text("Stop this token working, for every tool that uses it");
                        if r.clicked() {
                            let then = Then::RevokeToken(t.id.clone());
                            let msg = format!("Anything using \"{}\" stops working at once.", t.name);
                            todo.push(Box::new(move |st| st.team.ask("Revoke this token?", msg, "Revoke", then)));
                        }
                    });
                });
            });
        }
    }
    ui.add_space(2.0);
    if ui::link(
        ui,
        if d.script {
            "Cancel new script token"
        } else {
            "+ New token for a script"
        },
    )
    .clicked()
    {
        d.script = !d.script;
    }
    if d.script {
        hint(ui, "A token acts as you, with your access, until you revoke it.");
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut d.token_name)
                    .hint_text("Name, e.g. Deploy script")
                    .desired_width(240.0),
            );
            if super::button_if(ui, !d.token_name.trim().is_empty(), "Create token") {
                todo.push(Box::new(team::create_token));
            }
        });
    }
}

/// A quiet rounded box that groups one thing (a setup, a token).
fn card(ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
    // the inside width, so the frame (margin 10 + border 1 a side) never spills past the dialog
    let w = (ui.available_width() - 22.0).max(100.0);
    egui::Frame::new()
        .fill(p().raised)
        .stroke(egui::Stroke::new(1.0, p().border))
        .corner_radius(8.0)
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(w);
            body(ui);
        });
    ui.add_space(6.0);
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
    "Other tool",
];

/// The text to paste into `client`'s settings (or terminal) to connect it to this server.
pub(crate) fn mcp_setup(client: &str, base: &str, token: &str) -> String {
    let url = format!("{}/mcp", base.trim_end_matches('/'));
    let auth = format!("Bearer {token}");
    let json = |shape: &str| shape.replace("URL", &url).replace("AUTH", &auth);
    match client {
        "Claude Code" => format!("claude mcp add --scope user --transport http apiferry {url} --header \"Authorization: {auth}\""),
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

/// Where the setup goes.
fn tool_hint(client: &str) -> &'static str {
    match client {
        "Claude Code" => "Run this in a terminal. It works in every project, in the terminal and in VS Code.",
        "Gemini CLI" => "Run this in a terminal.",
        "OpenAI Codex CLI" => "Add this to ~/.codex/config.toml.",
        "Cursor" => "Add this to ~/.cursor/mcp.json.",
        "VS Code (Copilot)" => "Add this to .vscode/mcp.json in your project.",
        "Windsurf" => "Add this to ~/.codeium/windsurf/mcp_config.json.",
        "Cline" => "Cline → MCP Servers → Configure, then add this.",
        "Zed" => "Add this to your Zed settings file.",
        "LM Studio" => "Program → Install → Edit mcp.json, then add this.",
        _ => "Add this as a command in the tool's MCP settings (needs Node.js).",
    }
}

/// Settings that are a JSON file, which may already hold other servers.
fn tool_is_json(client: &str) -> bool {
    !matches!(client, "Claude Code" | "Gemini CLI" | "OpenAI Codex CLI" | "Other tool")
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
