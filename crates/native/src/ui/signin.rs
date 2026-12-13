//! The start screen (port of the web sign-in in crates/web/src/app.rs): work on this computer,
//! or connect to a team server and sign in, create an account, or set the server up the first
//! time (with its setup code). Saved servers are listed for one-click switching.
use crate::state::{SignMode, State};
use crate::theme::p;
use crate::ui;
use eframe::egui::{self, vec2, RichText, Ui};

/// Draw the screen, centred.
pub fn show(ui: &mut Ui, st: &mut State) {
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() * 0.08).max(24.0));
            let (rect, _) = ui.allocate_exact_size(vec2(48.0, 48.0), egui::Sense::hover());
            ui::paint_gradient(ui.painter(), rect, egui::CornerRadius::same(12), false);
            ui::icon_at(ui, "ws", rect.shrink(10.0), p().on_accent);
            ui.add_space(10.0);
            ui.label(RichText::new("Welcome to Apiferry").size(22.0).strong().color(p().text));
            ui.label(RichText::new("A fast, native API client. Choose where your work lives.").color(p().text_weak));
            ui.add_space(24.0);
        });
        let w = 820.0f32.min(ui.available_width() - 32.0);
        ui.horizontal(|ui| {
            ui.add_space(((ui.available_width() - w) / 2.0).max(0.0));
            ui.allocate_ui(vec2(w, 10.0), |ui| {
                ui.columns(2, |cols| {
                    local_card(&mut cols[0], st);
                    server_card(&mut cols[1], st);
                });
            });
        });
    });
}

fn card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(p().surface)
        .stroke(egui::Stroke::new(1.0, p().border))
        .corner_radius(10)
        .inner_margin(20)
        .show(ui, |ui| {
            ui.set_min_height(300.0);
            ui.set_width(ui.available_width());
            add(ui)
        });
}

fn local_card(ui: &mut Ui, st: &mut State) {
    card(ui, |ui| {
        let r = ui.allocate_exact_size(vec2(28.0, 28.0), egui::Sense::hover()).0;
        ui::icon_at(ui, "laptop", r, p().accent);
        ui.add_space(6.0);
        ui.label(RichText::new("This computer").size(16.0).strong().color(p().text));
        ui.label(
            RichText::new("No server and no account. Everything stays on this PC. You can add a team server any time.")
                .color(p().text_weak),
        );
        ui.add_space(16.0);
        if ui::accent_button(ui, "Work on this computer", 200.0).clicked() {
            st.start_local(false);
        }
        if !st.servers.list.is_empty() {
            ui.add_space(20.0);
            ui.label(RichText::new("Saved team servers").color(p().text_faint).small());
            let mut open = None;
            let mut forget = None;
            for s in &st.servers.list {
                ui.horizontal(|ui| {
                    if ui::link(ui, &s.name).on_hover_text(&s.url).clicked() {
                        open = Some(s.id.clone());
                    }
                    if s.token.is_some() {
                        ui.label(RichText::new("signed in").color(p().ok).small());
                    }
                    if ui::icon_button(ui, "trash", "Forget this server").clicked() {
                        forget = Some(s.id.clone());
                    }
                });
            }
            if let Some(id) = open {
                st.open_server(&id);
            }
            if let Some(id) = forget {
                st.forget_server(&id);
            }
        }
    });
}

fn server_card(ui: &mut Ui, st: &mut State) {
    card(ui, |ui| {
        let r = ui.allocate_exact_size(vec2(28.0, 28.0), egui::Sense::hover()).0;
        ui::icon_at(ui, "users", r, p().accent2);
        ui.add_space(6.0);
        ui.label(RichText::new("Team server").size(16.0).strong().color(p().text));
        ui.label(RichText::new("Work with your team on an Apiferry server: shared collections, live updates.").color(p().text_weak));
        ui.add_space(12.0);
        let f = &mut st.signin;
        let (mut check, mut submit, mut host) = (false, false, false);
        if f.forgot.open && f.mode == Some(SignMode::Login) {
            // "Reset your password" takes the form's place, like on most sign-in pages
            forgot(ui, f);
        } else {
            ui.label(RichText::new("Server address").color(p().text_weak).small());
            let url = ui.add(
                egui::TextEdit::singleline(&mut f.url)
                    .hint_text("192.168.1.10:8080 or https://api.company.com")
                    .desired_width(f32::INFINITY),
            );
            check = url.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if url.changed() {
                f.info = None;
                f.mode = None;
            }
            match f.mode {
                None => {
                    ui.add_space(8.0);
                    check |= full_accent(ui, if f.busy { "Connecting..." } else { "Connect" });
                    ui.add_space(10.0);
                    host = ui::link(ui, "No server? Host a team on this PC")
                        .on_hover_text("This PC becomes your team's server: everyone on the office network connects to it, while this PC is on and Apiferry is open.")
                        .clicked();
                }
                Some(mode) => submit = form(ui, f, mode),
            }
        }
        if !st.signin.err.is_empty() {
            ui.add_space(8.0);
            ui.label(RichText::new(&st.signin.err).color(p().err));
        }
        // the server is newer than this app: update right here
        match st.update.clone() {
            crate::update::Update::Available(v) => {
                ui.add_space(8.0);
                if full_accent(ui, &format!("Update this app to {v}")) {
                    crate::update::start(st, ui.ctx());
                }
            }
            crate::update::Update::Running(v) => {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new(format!("Updating to {v}…")).color(p().text_weak));
                });
            }
            crate::update::Update::Done(_) => {
                ui.add_space(8.0);
                if full_accent(ui, "Restart to update") {
                    crate::update::restart(st, ui.ctx());
                }
            }
            crate::update::Update::None => {}
        }
        if check && !st.signin.busy {
            st.check_server();
        }
        if submit {
            st.submit_signin();
        }
        if host {
            crate::host::start(st, false);
        }
        match st.signin.forgot.act.take() {
            Some(crate::state::ForgotAct::Ask) => st.forgot_ask(),
            Some(crate::state::ForgotAct::Reset) => st.forgot_reset(),
            None => {}
        }
    });
}

/// The primary action of a form: the accent button across the whole card.
fn full_accent(ui: &mut Ui, text: &str) -> bool {
    ui::accent_button(ui, text, ui.available_width()).clicked()
}

/// Sign in / create an account / first-time setup. Returns true when submitted.
fn form(ui: &mut Ui, f: &mut crate::state::SignIn, mode: SignMode) -> bool {
    let signup_open = f
        .info
        .as_ref()
        .and_then(|i| i.get("signup_open"))
        .and_then(|x| x.as_bool())
        .unwrap_or(false);
    let setup_here = f
        .info
        .as_ref()
        .and_then(|i| i.get("setup_here"))
        .and_then(|x| x.as_bool())
        .unwrap_or(false);
    ui.add_space(10.0);
    if mode != SignMode::Setup {
        ui.horizontal(|ui| {
            if ui.selectable_label(mode == SignMode::Login, "Sign in").clicked() {
                f.mode = Some(SignMode::Login);
            }
            if signup_open && ui.selectable_label(mode == SignMode::Register, "Create account").clicked() {
                f.mode = Some(SignMode::Register);
            }
        });
    } else {
        ui.label(RichText::new("This server is new. Create the first account: it becomes the admin.").color(p().text_weak));
    }
    ui.add_space(6.0);
    let mut enter = false;
    let mut line = |ui: &mut Ui, label: &str, v: &mut String, secret: bool| {
        ui.label(RichText::new(label).color(p().text_weak).small());
        let r = ui.add(egui::TextEdit::singleline(v).password(secret).desired_width(f32::INFINITY));
        enter |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    };
    if mode != SignMode::Login {
        line(ui, "Name", &mut f.name, false);
    }
    line(ui, "Email", &mut f.email, false);
    // password, with Show / Hide beside it
    let mut pw_enter = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Password").color(p().text_weak).small());
        if mode == SignMode::Login {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui::link(ui, "Forgot password?").clicked() {
                    f.forgot.open = true;
                    f.err.clear();
                }
            });
        }
    });
    ui.horizontal(|ui| {
        let toggle_w = 52.0;
        let r = ui.add(
            egui::TextEdit::singleline(&mut f.password)
                .password(!f.show_password)
                .desired_width(ui.available_width() - toggle_w - 8.0),
        );
        pw_enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let word = if f.show_password { "Hide" } else { "Show" };
        if ui
            .add_sized([toggle_w, r.rect.height()], egui::Button::new(word))
            .on_hover_text("Show or hide the password")
            .clicked()
        {
            f.show_password = !f.show_password;
        }
    });
    if mode == SignMode::Setup && !setup_here {
        line(ui, "Setup code (printed by the server when it started)", &mut f.setup_code, false);
    }
    if mode == SignMode::Login && f.need_code {
        line(ui, "6-digit code from your authenticator app", &mut f.otp, false);
    }
    ui.add_space(10.0);
    let label = match (mode, f.busy) {
        (_, true) => "Please wait...",
        (SignMode::Login, _) => "Sign in",
        (SignMode::Register, _) => "Create account",
        (SignMode::Setup, _) => "Create admin account",
    };
    full_accent(ui, label) || enter || pw_enter
}

/// "Reset your password", in two steps: 1. ask your admins for a code (there's no email: an
/// admin approves and tells you the code), 2. type the code and a new password. The server
/// command stays as the last resort (the only admin forgot theirs).
fn forgot(ui: &mut Ui, f: &mut crate::state::SignIn) {
    use crate::state::ForgotAct;
    let step2 = f.forgot.have_code;
    ui.label(RichText::new("Reset your password").size(15.0).strong().color(p().text));
    ui.add_space(6.0);
    steps(ui, if step2 { 2 } else { 1 });
    ui.add_space(10.0);
    let mut enter = false;
    let field = |ui: &mut Ui, label: &str, v: &mut String, hint: &str, secret: bool| -> bool {
        ui.label(RichText::new(label).color(p().text_weak).small());
        let r = ui.add(
            egui::TextEdit::singleline(v)
                .password(secret)
                .hint_text(hint)
                .desired_width(f32::INFINITY),
        );
        ui.add_space(4.0);
        r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
    };
    if !step2 {
        ui.label(
            RichText::new("Type the email you sign in with. Your team's admin gets your request and gives you a short reset code.")
                .color(p().text_weak),
        );
        ui.add_space(8.0);
        enter |= field(ui, "Email", &mut f.email, "you@company.com", false);
        ui.add_space(6.0);
        let label = if f.forgot.busy {
            "Sending request…"
        } else {
            "Request reset code"
        };
        if (full_accent(ui, label) || enter) && !f.forgot.busy {
            f.forgot.act = Some(ForgotAct::Ask);
        }
        ui.add_space(8.0);
        if ui::link(ui, "I already have a code").clicked() {
            f.forgot.have_code = true;
            f.forgot.msg.clear();
        }
    } else {
        if f.forgot.asked {
            note(
                ui,
                "Request sent to your admins",
                "Ask an admin to open Server admin, then Requests, and click Approve. They'll give you a code like K7M-P2X, which works for 15 minutes.",
            );
            ui.add_space(8.0);
        }
        enter |= field(ui, "Email", &mut f.email, "you@company.com", false);
        enter |= field(ui, "Reset code", &mut f.forgot.code, "K7M-P2X", false);
        let secret = !f.forgot.show_password;
        ui.horizontal(|ui| {
            ui.label(RichText::new("New password").color(p().text_weak).small());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let word = if f.forgot.show_password { "Hide" } else { "Show" };
                if ui::link(ui, word).clicked() {
                    f.forgot.show_password = !f.forgot.show_password;
                }
            });
        });
        let r = ui.add(
            egui::TextEdit::singleline(&mut f.forgot.new_password)
                .password(secret)
                .hint_text("8 characters or more")
                .desired_width(f32::INFINITY),
        );
        enter |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        ui.add_space(4.0);
        enter |= field(ui, "Confirm new password", &mut f.forgot.confirm, "", secret);
        let g = &f.forgot;
        let typed = !g.confirm.is_empty();
        if typed && g.confirm != g.new_password {
            ui.label(RichText::new("The two passwords don't match.").color(p().err).small());
        }
        ui.add_space(6.0);
        let ready = crate::state::forgot_problem(&f.email, &g.code, &g.new_password, &g.confirm).is_none();
        let label = if g.busy { "Please wait…" } else { "Reset password and sign in" };
        let clicked = ui.add_enabled_ui(ready && !g.busy, |ui| full_accent(ui, label)).inner;
        if (clicked || (enter && ready)) && !f.forgot.busy {
            f.forgot.act = Some(ForgotAct::Reset);
        }
        ui.add_space(8.0);
        if ui::link(ui, "Didn't get a code? Request one").clicked() {
            f.forgot.have_code = false;
            f.forgot.asked = false;
            f.forgot.msg.clear();
        }
    }
    if !f.forgot.msg.is_empty() {
        ui.add_space(6.0);
        ui.label(RichText::new(&f.forgot.msg).color(p().err));
    }
    ui.add_space(12.0);
    if ui::link(ui, "Back to sign in").clicked() {
        f.forgot = Default::default();
    }
    ui.add_space(10.0);
    egui::CollapsingHeader::new(RichText::new("Are you the only admin?").color(p().text_faint).small())
        .id_salt("forgot-admin")
        .show(ui, |ui| {
            ui.label(
                RichText::new("Nobody else can approve you. On the server computer, run:")
                    .small()
                    .color(p().text_weak),
            );
            ui.horizontal(|ui| {
                let cmd = "apiferry-server --reset-password you@example.com";
                ui.add(egui::Label::new(RichText::new(cmd).monospace().small().color(p().text)).selectable(true));
                if ui.small_button("Copy").clicked() {
                    ui.ctx().copy_text(cmd.to_string());
                }
            });
            ui.label(
                RichText::new("It prints a temporary password. Add --data DIR if the data folder isn't the default.")
                    .small()
                    .color(p().text_weak),
            );
        });
}

/// "① Request a code — ② Set a new password", the current step lit.
fn steps(ui: &mut Ui, at: u8) {
    ui.horizontal(|ui| {
        for (n, text) in [(1u8, "Request a code"), (2, "Set a new password")] {
            let on = n == at;
            let done = n < at;
            let (r, _) = ui.allocate_exact_size(vec2(20.0, 20.0), egui::Sense::hover());
            let fill = if on || done { p().accent } else { p().raised };
            ui.painter().circle_filled(r.center(), 10.0, fill);
            let ink = if on || done { p().on_accent } else { p().text_weak };
            if done {
                // a drawn tick: the fonts have no check mark
                let c = r.center();
                let stroke = egui::Stroke::new(1.6, ink);
                ui.painter().line_segment([c + vec2(-4.0, 0.0), c + vec2(-1.0, 3.0)], stroke);
                ui.painter().line_segment([c + vec2(-1.0, 3.0), c + vec2(4.5, -3.5)], stroke);
            } else {
                ui.painter().text(
                    r.center(),
                    egui::Align2::CENTER_CENTER,
                    n.to_string(),
                    crate::theme::body(11.0),
                    ink,
                );
            }
            ui.label(RichText::new(text).small().color(if on { p().text } else { p().text_weak }));
            if n == 1 {
                let (r, _) = ui.allocate_exact_size(vec2(22.0, 20.0), egui::Sense::hover());
                ui.painter()
                    .line_segment([r.left_center(), r.right_center()], egui::Stroke::new(1.0, p().border_strong));
            }
        }
    });
}

/// A boxed note with a title (what happens next).
fn note(ui: &mut Ui, title: &str, text: &str) {
    egui::Frame::new()
        .fill(crate::theme::alpha(p().accent, 0.10))
        .stroke(egui::Stroke::new(1.0, crate::theme::alpha(p().accent, 0.45)))
        .corner_radius(6)
        .inner_margin(10)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title).strong().color(p().text));
            ui.label(RichText::new(text).small().color(p().text_weak));
        });
}
