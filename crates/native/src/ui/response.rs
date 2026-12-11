//! The response pane (port of the response half of crates/web/src/request.rs): status, time and
//! size on the right, Body (Pretty / Raw / Preview / Visualize), Cookies, Headers and Test Results.
//! Long bodies are drawn with `widgets::view_large`, which lays out only the visible lines.
use crate::state::{BodyMode, Resp, RespSection, State};
use crate::theme::{self, p};
use crate::ui;
use crate::widgets::{self, Lang, TabItem};
use apiferry_core::{Example, SendResponse};
use eframe::egui::{self, RichText, Ui};
use std::sync::OnceLock;

/// What the response pane shows for a body, prepared on a worker thread when the response
/// arrives. The raw body is not copied: only the pretty-printed form (JSON) is kept besides it.
pub struct BodyView {
    /// Pretty JSON, when it differs from the raw body.
    pub pretty: Option<String>,
    pub lang: Lang,
    /// The body is base64 (an image, a PDF, any binary).
    pub binary: bool,
    pub is_html: bool,
    /// Bytes of the status line and headers, for the size tooltip.
    pub header_bytes: u64,
    /// The readable page of an HTML body, made the first time Preview is opened.
    preview: OnceLock<ui::htmlview::Page>,
}

impl BodyView {
    /// Look at a response once: its language, and the pretty form of a JSON body.
    pub fn build(r: &SendResponse) -> BodyView {
        let ct = r
            .headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
            .map(|(_, v)| v.to_ascii_lowercase())
            .unwrap_or_default();
        let start = r.body.trim_start().chars().next().unwrap_or(' ');
        let lang = if r.body_is_base64 {
            Lang::Text
        } else if ct.contains("json") || (ct.is_empty() || ct.contains("text/plain")) && (start == '{' || start == '[') {
            Lang::Json
        } else if ct.contains("html") {
            Lang::Html
        } else if ct.contains("xml") {
            Lang::Xml
        } else if ct.contains("javascript") {
            Lang::Js
        } else {
            Lang::Text
        };
        let pretty = (lang == Lang::Json)
            .then(|| widgets::beautify_json(&r.body).ok())
            .flatten()
            .filter(|p| p != &r.body);
        let header_bytes = r.headers.iter().map(|(k, v)| (k.len() + v.len() + 4) as u64).sum::<u64>() + 17 + r.status_text.len() as u64;
        BodyView {
            pretty,
            lang,
            binary: r.body_is_base64,
            is_html: lang == Lang::Html,
            header_bytes,
            preview: OnceLock::new(),
        }
    }

    /// The view mode to open a fresh response in, keeping the person's choice when it fits.
    pub fn default_mode(&self, cur: BodyMode) -> BodyMode {
        match cur {
            BodyMode::Preview if self.is_html => BodyMode::Preview,
            BodyMode::Raw => BodyMode::Raw,
            BodyMode::Visualize => BodyMode::Visualize,
            _ => BodyMode::Pretty,
        }
    }

    fn preview_page(&self, body: &str) -> &ui::htmlview::Page {
        self.preview.get_or_init(|| ui::htmlview::parse(body))
    }
}

/// The readable text of an HTML page: tags dropped, block elements on their own lines, common
/// entities decoded, scripts and styles left out. (There is no web view to render HTML in.)
pub fn html_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len() / 2);
    let mut rest = html;
    let mut skip_until: Option<&str> = None;
    while let Some(lt) = rest.find('<') {
        if skip_until.is_none() {
            push_text(&mut out, &rest[..lt]);
        }
        let Some(gt) = rest[lt..].find('>') else { break };
        let tag = rest[lt + 1..lt + gt].trim().to_ascii_lowercase();
        let name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect();
        match skip_until {
            Some(end) if tag.starts_with('/') && name == end => skip_until = None,
            Some(_) => {}
            None if name == "script" || name == "style" || name == "head" => {
                skip_until = Some(if name == "script" {
                    "script"
                } else if name == "style" {
                    "style"
                } else {
                    "head"
                })
            }
            None => {
                if matches!(
                    name.as_str(),
                    "br" | "p"
                        | "div"
                        | "li"
                        | "tr"
                        | "h1"
                        | "h2"
                        | "h3"
                        | "h4"
                        | "h5"
                        | "h6"
                        | "table"
                        | "ul"
                        | "ol"
                        | "section"
                        | "article"
                        | "header"
                        | "footer"
                ) && !out.ends_with('\n')
                {
                    out.push('\n');
                }
                if name == "li" && !tag.starts_with('/') {
                    out.push_str("- ");
                }
            }
        }
        rest = &rest[lt + gt + 1..];
    }
    if skip_until.is_none() {
        push_text(&mut out, rest);
    }
    out.trim().to_string()
}

fn push_text(out: &mut String, t: &str) {
    let t = t
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    let mut last_space = out.ends_with([' ', '\n']);
    for c in t.chars() {
        if c.is_whitespace() {
            if !last_space {
                out.push(' ');
                last_space = true;
            }
        } else {
            out.push(c);
            last_space = false;
        }
    }
}

/// One cookie from a Set-Cookie header.
struct Cookie<'a> {
    name: &'a str,
    value: &'a str,
    domain: &'a str,
    path: &'a str,
    expires: &'a str,
    http_only: bool,
    secure: bool,
}

fn cookies(r: &SendResponse) -> Vec<Cookie<'_>> {
    r.headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie"))
        .filter_map(|(_, v)| {
            let mut parts = v.split(';').map(str::trim);
            let (name, value) = parts.next()?.split_once('=')?;
            let mut c = Cookie {
                name,
                value,
                domain: "",
                path: "",
                expires: "",
                http_only: false,
                secure: false,
            };
            for a in parts {
                let (k, val) = a.split_once('=').unwrap_or((a, ""));
                match k.to_ascii_lowercase().as_str() {
                    "domain" => c.domain = val,
                    "path" => c.path = val,
                    "expires" => c.expires = val,
                    "max-age" if c.expires.is_empty() => c.expires = val,
                    "httponly" => c.http_only = true,
                    "secure" => c.secure = true,
                    _ => {}
                }
            }
            Some(c)
        })
        .collect()
}

/// The response pane of the active request tab.
pub fn show(ui: &mut Ui, st: &mut State, key: u64) {
    let Some(t) = st.tab(key) else { return };
    if t.sending {
        sending(ui, st, key);
        return;
    }
    match &t.response {
        None => {
            header_row(ui, st, key);
            ui.add_space(20.0);
            ui::empty_state(
                ui,
                "send",
                "Enter the URL and click Send to get a response",
                "Ctrl+Enter sends too.",
                None,
            );
        }
        Some(Resp::Failed(e)) => {
            let e = e.clone();
            header_row(ui, st, key);
            ui.add_space(20.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("Couldn't send the request").color(p().err).size(14.0).strong());
                ui.add_space(4.0);
                ui.label(RichText::new(e).color(p().text_weak));
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Check the URL, that the server is running, and the proxy and certificate settings.")
                        .color(p().text_faint)
                        .small(),
                );
            });
        }
        Some(Resp::Done(_)) => {
            header_row(ui, st, key);
            ui.add_space(4.0);
            content(ui, st, key);
        }
    }
}

fn sending(ui: &mut Ui, st: &mut State, key: u64) {
    ui.add_space(40.0);
    ui.vertical_centered(|ui| {
        ui.add(egui::Spinner::new().size(22.0).color(p().accent));
        ui.add_space(8.0);
        ui.label(RichText::new("Sending request…").color(p().text_weak));
        ui.add_space(8.0);
        if ui::button(ui, "Cancel").clicked() {
            st.cancel(key);
        }
    });
}

/// Sub-tabs on the left; status, time, size and the Save Response menu on the right.
fn header_row(ui: &mut Ui, st: &mut State, key: u64) {
    let Some(t) = st.tab_mut(key) else { return };
    let (n_cookies, n_headers) = match &t.response {
        Some(Resp::Done(d)) => (cookies(&d.r).len(), d.r.headers.len()),
        _ => (0, 0),
    };
    let passed = t.tests.iter().filter(|x| x.passed && !x.skipped).count();
    let tests_label = if t.tests.is_empty() {
        "Test Results".to_string()
    } else {
        format!("Test Results ({passed}/{})", t.tests.len())
    };
    let order = [RespSection::Body, RespSection::Cookies, RespSection::Headers, RespSection::Tests];
    let mut sel = order.iter().position(|s| *s == t.resp_section).unwrap_or(0);
    ui.horizontal(|ui| {
        let items = [
            TabItem::new("Body"),
            TabItem::new("Cookies").count(n_cookies),
            TabItem::new("Headers").count(n_headers),
            TabItem::new(&tests_label),
        ];
        if widgets::sub_tabs(ui, &mut sel, &items).changed() {
            t.resp_section = order[sel];
        }
        let mut new_example = None;
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if let Some(Resp::Done(d)) = &t.response {
                let mut example = false;
                let mut to_file = false;
                ui.menu_button(RichText::new("Save Response").color(p().text_weak), |ui| {
                    to_file = ui::menu_item(ui, "download", "Save to a file");
                    example = ui::menu_item(ui, "save", "Save as example");
                });
                ui.add_space(6.0);
                size_pill(ui, &d.r, &d.view);
                time_pill(ui, &d.r);
                widgets::status_pill(ui, d.r.status, &d.r.status_text);
                if to_file {
                    let res = crate::state::save_download(&d.url, &d.r);
                    match res {
                        Ok(path) => st_toast(ui, format!("Saved to {path}")),
                        Err(e) => st_toast(ui, format!("Couldn't save the file: {e}")),
                    }
                }
                if example {
                    let r = &d.r;
                    let body = if r.body_is_base64 { String::new() } else { r.body.clone() };
                    new_example = Some(Example {
                        name: String::new(),
                        status: r.status,
                        status_text: r.status_text.clone(),
                        headers: r.headers.clone(),
                        body,
                    });
                }
            }
        });
        if let Some(mut ex) = new_example {
            ex.name = format!("Example {}", t.draft.examples.len() + 1);
            t.draft.examples.push(ex);
            t.edited();
            st_toast(ui, "Added as an example. Save the request to keep it.".into());
        }
    });
}

/// Toasts from inside the pane (the state is borrowed by the tab): kept in egui memory and
/// moved into the state by the app at the end of the frame.
fn st_toast(ui: &Ui, text: String) {
    ui.ctx().data_mut(|d| {
        d.get_temp_mut_or_default::<Vec<String>>(egui::Id::unique("pending-toasts"))
            .push(text)
    });
}

fn time_pill(ui: &mut Ui, r: &SendResponse) {
    let resp = ui.label(RichText::new(format!("{} ms", r.time_ms)).font(theme::mono(12.0)).color(p().ok));
    resp.on_hover_ui(|ui| {
        ui.label(RichText::new("Response time").strong());
        match &r.timings {
            Some(tm) => {
                egui::Grid::new("timings").num_columns(2).show(ui, |ui| {
                    for (name, ms) in [
                        ("Looking up the address", tm.dns_ms),
                        ("Waiting for the server", tm.wait_ms),
                        ("Downloading", tm.download_ms),
                    ] {
                        ui.label(name);
                        ui.label(RichText::new(format!("{ms} ms")).font(theme::mono(12.0)));
                        ui.end_row();
                    }
                    ui.label(RichText::new("Total").strong());
                    ui.label(RichText::new(format!("{} ms", r.time_ms)).font(theme::mono(12.0)).strong());
                    ui.end_row();
                });
            }
            None => {
                ui.label(format!("{} ms in total", r.time_ms));
            }
        }
    });
}

fn size_pill(ui: &mut Ui, r: &SendResponse, v: &BodyView) {
    let resp = ui.label(
        RichText::new(ui::human_size(r.size + v.header_bytes))
            .font(theme::mono(12.0))
            .color(p().ok),
    );
    resp.on_hover_ui(|ui| {
        ui.label(RichText::new("Response size").strong());
        egui::Grid::new("sizes").num_columns(2).show(ui, |ui| {
            ui.label("Headers");
            ui.label(RichText::new(ui::human_size(v.header_bytes)).font(theme::mono(12.0)));
            ui.end_row();
            ui.label("Body");
            ui.label(RichText::new(ui::human_size(r.size)).font(theme::mono(12.0)));
            ui.end_row();
        });
    });
}

fn content(ui: &mut Ui, st: &mut State, key: u64) {
    let Some(t) = st.tab_mut(key) else { return };
    let section = t.resp_section;
    match section {
        RespSection::Body => body(ui, t),
        RespSection::Headers => {
            let Some(Resp::Done(d)) = &t.response else { return };
            kv_grid(ui, "resp-headers", d.r.headers.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        }
        RespSection::Cookies => {
            let Some(Resp::Done(d)) = &t.response else { return };
            let list = cookies(&d.r);
            if list.is_empty() {
                ui::empty_state(ui, "cookie", "No cookies", "The server didn't set any cookies.", None);
                return;
            }
            egui::ScrollArea::both().id_salt("cookies").auto_shrink(false).show(ui, |ui| {
                egui::Grid::new("cookie-grid")
                    .num_columns(7)
                    .striped(true)
                    .spacing([16.0, 6.0])
                    .show(ui, |ui| {
                        for h in ["Name", "Value", "Domain", "Path", "Expires", "HttpOnly", "Secure"] {
                            ui.label(RichText::new(h).color(p().text_weak).small());
                        }
                        ui.end_row();
                        for c in &list {
                            ui.label(RichText::new(c.name).font(theme::mono(12.0)));
                            ui.label(RichText::new(c.value).font(theme::mono(12.0)));
                            ui.label(c.domain);
                            ui.label(c.path);
                            ui.label(c.expires);
                            ui.label(if c.http_only { "Yes" } else { "No" });
                            ui.label(if c.secure { "Yes" } else { "No" });
                            ui.end_row();
                        }
                    });
            });
        }
        RespSection::Tests => tests(ui, t),
    }
}

fn kv_grid<'a>(ui: &mut Ui, id: &str, rows: impl Iterator<Item = (&'a str, &'a str)>) {
    egui::ScrollArea::vertical().id_salt(id).auto_shrink(false).show(ui, |ui| {
        egui::Grid::new(id)
            .num_columns(2)
            .striped(true)
            .spacing([24.0, 6.0])
            .show(ui, |ui| {
                ui.label(RichText::new("Key").color(p().text_weak).small());
                ui.label(RichText::new("Value").color(p().text_weak).small());
                ui.end_row();
                for (k, v) in rows {
                    ui.label(RichText::new(k).font(theme::mono(12.0)).color(p().text));
                    ui.add(egui::Label::new(RichText::new(v).font(theme::mono(12.0)).color(p().text_weak)).wrap());
                    ui.end_row();
                }
            });
    });
}

fn tests(ui: &mut Ui, t: &mut crate::state::Tab) {
    if t.tests.is_empty() && t.captured.is_empty() {
        ui::empty_state(
            ui,
            "check",
            "No tests for this request",
            "Write tests in Scripts > Post-response, for example pm.test(\"Status is 200\", ...).",
            None,
        );
        return;
    }
    egui::ScrollArea::vertical().id_salt("tests").auto_shrink(false).show(ui, |ui| {
        for r in &t.tests {
            ui.horizontal(|ui| {
                let (label, color) = if r.skipped {
                    ("SKIPPED", p().text_faint)
                } else if r.passed {
                    ("PASS", p().ok)
                } else {
                    ("FAIL", p().err)
                };
                ui.label(RichText::new(label).font(theme::mono(11.0)).color(color).strong());
                ui.label(RichText::new(&r.name).color(p().text));
                if let Some(e) = &r.error {
                    ui.label(RichText::new(format!("| {e}")).color(p().text_weak));
                }
            });
        }
        if !t.captured.is_empty() {
            ui.add_space(8.0);
            ui.label(RichText::new("Kept from the response").color(p().text_weak).small());
            for (k, v) in &t.captured {
                ui.label(RichText::new(format!("{{{{{k}}}}} = {v}")).font(theme::mono(12.0)));
            }
        }
    });
}

fn body(ui: &mut Ui, t: &mut crate::state::Tab) {
    let key = t.key;
    let has_visual = t.visual.is_some();
    let Some(Resp::Done(d)) = &t.response else { return };
    let mut mode = t.resp_mode;
    ui.horizontal(|ui| {
        for (m, label) in [
            (BodyMode::Pretty, "Pretty"),
            (BodyMode::Raw, "Raw"),
            (BodyMode::Preview, "Preview"),
            (BodyMode::Visualize, "Visualize"),
        ] {
            let on = mode == m;
            let text = RichText::new(label).color(if on { p().text } else { p().text_weak });
            if ui
                .add(
                    egui::Button::new(text)
                        .fill(if on { p().raised } else { egui::Color32::TRANSPARENT })
                        .stroke(egui::Stroke::NONE)
                        .min_size(egui::vec2(0.0, 24.0)),
                )
                .clicked()
            {
                mode = m;
            }
        }
        ui.add_space(8.0);
        ui.label(RichText::new(d.view.lang.label()).color(p().text_faint).small());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui::icon_button(ui, "copy", "Copy the body").clicked() {
                let text = match (mode, &d.view.pretty) {
                    (BodyMode::Pretty, Some(pr)) => pr.clone(),
                    (BodyMode::Preview, _) if d.view.is_html => ui::htmlview::to_text(d.view.preview_page(&d.r.body)),
                    _ => d.r.body.clone(),
                };
                ui.ctx().copy_text(text);
            }
        });
    });
    let id = ("resp-body", key);
    match mode {
        _ if d.view.binary && mode != BodyMode::Visualize => {
            ui::empty_state(
                ui,
                "download",
                &format!("A binary body ({})", ui::human_size(d.r.size)),
                "Use Save Response > Save to a file to open it.",
                None,
            );
        }
        BodyMode::Pretty => match &d.view.pretty {
            Some(pr) => widgets::view_large(ui, id, pr, d.view.lang),
            None => widgets::view_large(ui, id, &d.r.body, d.view.lang),
        },
        BodyMode::Raw => widgets::view_large(ui, id, &d.r.body, Lang::Text),
        BodyMode::Preview => {
            if d.view.is_html {
                ui::htmlview::show(ui, id, d.view.preview_page(&d.r.body));
            } else {
                widgets::view_large(ui, id, d.view.pretty.as_deref().unwrap_or(&d.r.body), d.view.lang);
            }
        }
        BodyMode::Visualize => match &t.visual {
            Some(v) if has_visual => widgets::view_large(ui, id, v, Lang::Text),
            _ => {
                ui::empty_state(
                    ui,
                    "layout",
                    "Nothing to visualize",
                    "Call pm.visualizer.set(template, data) in a post-response script.",
                    None,
                );
            }
        },
    }
    t.resp_mode = mode;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_text_drops_tags_and_scripts() {
        let t = html_to_text("<html><head><title>x</title></head><body><h1>Hi</h1><script>var a=1;</script><p>a &amp; b</p></body></html>");
        assert_eq!(t, "Hi\na & b");
    }

    #[test]
    fn json_body_gets_a_pretty_form() {
        let r = SendResponse {
            body: "{\"a\":1}".into(),
            headers: vec![("Content-Type".into(), "application/json".into())],
            ..Default::default()
        };
        let v = BodyView::build(&r);
        assert_eq!(v.lang, Lang::Json);
        assert!(v.pretty.as_deref().is_some_and(|p| p.contains('\n')));
    }
}
