//! The cookie manager (the "Cookies" link under Send), like Postman's: the jar's domains, each
//! with its cookies; add a domain, add, edit or delete a cookie (written as a Set-Cookie line),
//! clear a domain. A second page lists the domains whose cookies scripts may use through
//! `pm.cookies.jar()`.
use crate::cookiejar::{self, parse_set_cookie, Cookie};
use crate::state::{now_ms, Modal, State};
use crate::theme::{self, p};
use crate::ui;
use eframe::egui::{self, RichText, Ui};

/// A cookie being edited: its domain, the (path, name) it had (None for a new one) and the
/// `Set-Cookie`-style line in the editor.
pub type Editing = (String, Option<(String, String)>, String);

/// The dialog's state (in `State::extras.cookies` while it is open).
#[derive(Default)]
pub struct CookieDlg {
    /// Showing the scripts' allowlist instead of the cookies.
    pub allowlist: bool,
    /// The domain typed in the "Add domain" box (or the allowlist box).
    pub new_domain: String,
    /// Domains added here that have no cookie yet.
    pub extra_domains: Vec<String>,
    /// The cookie being edited: its domain, the original (path, name) or None for a new one,
    /// and the Set-Cookie line.
    pub editing: Option<Editing>,
    pub err: String,
}

/// Open the cookie manager.
pub fn open(st: &mut State) {
    st.extras.cookies = Some(Box::default());
    st.modal = Some(Modal::Cookies);
}

/// What the person did; done after drawing (the jar is locked while drawing).
enum Act {
    Save(String, Option<(String, String)>, String),
    Delete(String, String, String),
    ClearDomain(String),
}

/// Draw the dialog (inside the modal frame).
pub fn show(ui: &mut Ui, st: &mut State, close: &mut bool) {
    let Some(mut d) = st.extras.cookies.take() else {
        *close = true;
        return;
    };
    ui.horizontal(|ui| {
        ui.label(RichText::new("Cookies").size(16.0).strong().color(p().text));
        ui.add_space(12.0);
        if ui.selectable_label(!d.allowlist, "Manage cookies").clicked() {
            d.allowlist = false;
            d.new_domain.clear();
        }
        if ui.selectable_label(d.allowlist, "Domains allowlist").clicked() {
            d.allowlist = true;
            d.new_domain.clear();
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui::icon_button(ui, "close", "Close").clicked() {
                *close = true;
            }
        });
    });
    ui.add_space(8.0);
    if d.allowlist {
        allowlist(ui, st, &mut d);
    } else {
        let jar = st.extras.jar();
        let acts = manage(ui, &cookiejar::lock(&jar), &mut d);
        if !acts.is_empty() {
            let mut j = cookiejar::lock(&jar);
            for a in acts {
                apply(&mut j, &mut d, a);
            }
            j.save();
        }
    }
    ui.add_space(10.0);
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if ui::button(ui, "Done").clicked() {
            *close = true;
        }
    });
    if !*close {
        st.extras.cookies = Some(d);
    }
}

fn apply(j: &mut cookiejar::Jar, d: &mut CookieDlg, a: Act) {
    match a {
        Act::Save(domain, orig, line) => match parse_set_cookie(&line, &domain, "/", now_ms()) {
            Some(c) => {
                if let Some((path, name)) = orig {
                    j.remove(&domain, &path, &name);
                }
                j.put(c, now_ms());
                d.editing = None;
                d.err.clear();
            }
            None => {
                d.err = "Write the cookie as name=value, then any of ; Path=/ ; Domain= ; Expires= ; Secure ; HttpOnly. The domain must be this one or a parent of it.".into();
                d.editing = Some((domain, orig, line));
            }
        },
        Act::Delete(domain, path, name) => j.remove(&domain, &path, &name),
        Act::ClearDomain(domain) => {
            j.remove_domain(&domain);
            d.extra_domains.retain(|x| x != &domain);
        }
    }
}

/// The domains and their cookies. Returns the changes to make.
fn manage(ui: &mut Ui, jar: &cookiejar::Jar, d: &mut CookieDlg) -> Vec<Act> {
    let mut acts = vec![];
    ui.horizontal(|ui| {
        let r = ui.add(
            egui::TextEdit::singleline(&mut d.new_domain)
                .hint_text("Type a domain name, for example api.example.test")
                .desired_width(360.0),
        );
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if ui::button(ui, "Add domain").clicked() || enter {
            let dom = clean_domain(&d.new_domain);
            if !dom.is_empty() && !d.extra_domains.contains(&dom) {
                d.extra_domains.push(dom.clone());
                d.editing = Some((dom, None, "name=value; Path=/".into()));
            }
            d.new_domain.clear();
        }
    });
    ui.add_space(6.0);
    let mut domains = jar.domains();
    for x in &d.extra_domains {
        if !domains.contains(x) {
            domains.push(x.clone());
        }
    }
    if domains.is_empty() {
        ui.add_space(16.0);
        ui::empty_state(
            ui,
            "cookie",
            "No cookies yet",
            "Cookies that servers set are kept here and sent back to them, like a browser does.",
            None,
        );
        return acts;
    }
    egui::ScrollArea::vertical()
        .id_salt("cookie-domains")
        .max_height(380.0)
        .show(ui, |ui| {
            for dom in &domains {
                domain_block(ui, jar, dom, d, &mut acts);
            }
        });
    acts
}

fn domain_block(ui: &mut Ui, jar: &cookiejar::Jar, dom: &str, d: &mut CookieDlg, acts: &mut Vec<Act>) {
    let list: Vec<&Cookie> = jar.list.iter().filter(|c| c.domain == dom).collect();
    egui::Frame::new()
        .stroke(egui::Stroke::new(1.0, p().border))
        .corner_radius(theme::RADIUS)
        .inner_margin(8)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(dom).strong().color(p().text));
                ui.label(RichText::new(format!("{} cookies", list.len())).color(p().text_faint).small());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui::icon_button(ui, "trash", "Delete every cookie of this domain").clicked() {
                        acts.push(Act::ClearDomain(dom.to_string()));
                    }
                    if ui::link(ui, "+ Add cookie").clicked() {
                        d.editing = Some((dom.to_string(), None, "name=value; Path=/".into()));
                        d.err.clear();
                    }
                });
            });
            ui.horizontal_wrapped(|ui| {
                for c in &list {
                    let chip = egui::Button::new(RichText::new(&c.name).font(theme::mono(12.0)).color(p().text))
                        .fill(p().raised)
                        .corner_radius(10);
                    let r = ui.add(chip).on_hover_text(format!("{}\nClick to edit", c.to_line()));
                    if r.clicked() {
                        d.editing = Some((dom.to_string(), Some((c.path.clone(), c.name.clone())), c.to_line()));
                        d.err.clear();
                    }
                    if ui::icon_button(ui, "close", "Delete this cookie").clicked() {
                        acts.push(Act::Delete(dom.to_string(), c.path.clone(), c.name.clone()));
                    }
                }
            });
            if d.editing.as_ref().is_some_and(|e| e.0 == dom) {
                editor(ui, d, acts);
            }
        });
    ui.add_space(6.0);
}

fn editor(ui: &mut Ui, d: &mut CookieDlg, acts: &mut Vec<Act>) {
    let Some((dom, orig, line)) = d.editing.as_mut() else { return };
    ui.add_space(4.0);
    ui.add(
        egui::TextEdit::multiline(line)
            .font(theme::mono(12.0))
            .desired_rows(2)
            .desired_width(f32::INFINITY),
    );
    if !d.err.is_empty() {
        ui.label(RichText::new(&d.err).color(p().err).small());
    }
    let mut cancel = false;
    ui.horizontal(|ui| {
        if ui::accent_button(ui, "Save", 70.0).clicked() {
            acts.push(Act::Save(dom.clone(), orig.clone(), line.clone()));
        }
        cancel = ui::button(ui, "Cancel").clicked();
    });
    if cancel {
        d.editing = None;
        d.err.clear();
    }
}

/// The domains whose cookies scripts may use.
fn allowlist(ui: &mut Ui, st: &mut State, d: &mut CookieDlg) {
    ui.label(
        RichText::new("Scripts can read and change the cookies of these domains (and their subdomains) with pm.cookies.jar(). Other domains stay out of reach.")
            .color(p().text_weak),
    );
    ui.add_space(6.0);
    let list = &mut st.settings.prefs.script_cookie_domains;
    let mut changed = false;
    ui.horizontal(|ui| {
        let r = ui.add(
            egui::TextEdit::singleline(&mut d.new_domain)
                .hint_text("example.test")
                .desired_width(360.0),
        );
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if ui::button(ui, "Add").clicked() || enter {
            let dom = clean_domain(&d.new_domain);
            if !dom.is_empty() && !list.contains(&dom) {
                list.push(dom);
                changed = true;
            }
            d.new_domain.clear();
        }
    });
    ui.add_space(6.0);
    if list.is_empty() {
        ui.label(RichText::new("No domains yet: scripts can't use the cookie jar.").color(p().text_faint));
    }
    let mut remove = None;
    for (i, dom) in list.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.label(RichText::new(dom).font(theme::mono(12.5)).color(p().text));
            if ui::icon_button(ui, "trash", "Remove").clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        list.remove(i);
        changed = true;
    }
    if changed {
        st.settings.save();
    }
}

/// A domain as typed ("https://API.example.test/x" -> "api.example.test").
pub fn clean_domain(s: &str) -> String {
    let s = s.trim();
    let s = s.split_once("://").map(|x| x.1).unwrap_or(s);
    let s = s.split(['/', '?', '#']).next().unwrap_or("");
    let s = s.rsplit('@').next().unwrap_or(s);
    let host = if s.starts_with('[') { s } else { s.split(':').next().unwrap_or("") };
    host.trim_start_matches('.').to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domains_are_cleaned() {
        assert_eq!(clean_domain(" https://API.Example.test:8443/x?y "), "api.example.test");
        assert_eq!(clean_domain(".example.test"), "example.test");
        assert_eq!(clean_domain(""), "");
    }

    #[test]
    fn editing_replaces_the_cookie() {
        let mut j = cookiejar::Jar::default();
        let mut d = CookieDlg::default();
        apply(&mut j, &mut d, Act::Save("h.test".into(), None, "a=1; Path=/".into()));
        assert_eq!(j.list.len(), 1);
        apply(
            &mut j,
            &mut d,
            Act::Save("h.test".into(), Some(("/".into(), "a".into())), "b=2; Path=/".into()),
        );
        assert_eq!(j.list.len(), 1);
        assert_eq!(j.list[0].name, "b");
        apply(&mut j, &mut d, Act::Save("h.test".into(), None, "no equals sign".into()));
        assert!(!d.err.is_empty() && d.editing.is_some());
        apply(&mut j, &mut d, Act::ClearDomain("h.test".into()));
        assert!(j.list.is_empty());
    }
}
