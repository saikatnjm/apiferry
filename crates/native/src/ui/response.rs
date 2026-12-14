//! The response pane (port of the response half of crates/web/src/request.rs): status, time and
//! size on the right, Body (Pretty / Raw / Preview / Visualize / Table), Cookies, Headers and Test Results.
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
            BodyMode::Table => BodyMode::Table,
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
            let mut lines = e.lines();
            let title = lines.next().unwrap_or("Request failed");
            let hint = lines.next();
            let detail = lines.collect::<Vec<_>>().join(" ");
            ui.vertical_centered(|ui| {
                ui.set_max_width(ui.available_width().min(560.0));
                egui::Frame::new()
                    .fill(p().err.gamma_multiply(0.12))
                    .stroke(egui::Stroke::new(1.0, p().err.gamma_multiply(0.5)))
                    .corner_radius(6.0)
                    .inner_margin(14.0)
                    .show(ui, |ui| {
                        ui.label(RichText::new("Could not send request").color(p().text_faint).small());
                        ui.label(RichText::new(title).color(p().err).size(16.0).strong());
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(
                                hint.unwrap_or("Check the URL, that the server is running, and the proxy and certificate settings."),
                            )
                            .color(p().text),
                        );
                        if !detail.is_empty() {
                            ui.add_space(6.0);
                            ui.label(RichText::new(detail).font(theme::mono(11.0)).color(p().text_faint));
                        }
                    });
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
                // not masked: the capture list carries no secret flag
                let v: String = if v.chars().count() > 200 {
                    v.chars().take(200).chain(std::iter::once('…')).collect()
                } else {
                    v.clone()
                };
                ui.label(RichText::new(format!("{{{{{k}}}}} = {v}")).font(theme::mono(12.0)));
            }
        }
    });
}

/// How Pretty formats and colours the body (Postman's format menu).
#[derive(Clone, Copy, PartialEq)]
enum Fmt {
    Auto,
    Json,
    Xml,
    Html,
    Text,
}

impl Fmt {
    const ALL: [Fmt; 5] = [Fmt::Auto, Fmt::Json, Fmt::Xml, Fmt::Html, Fmt::Text];
    fn label(self) -> &'static str {
        ["Auto", "JSON", "XML", "HTML", "Text"][self as usize]
    }
}

/// The body toolbar's choices for one tab (kept in egui memory, not saved).
#[derive(Clone)]
struct View {
    wrap: bool,
    fmt: Fmt,
    find: widgets::code::Find,
}

/// The shots build opens the find bar with this text (set by a screenshot step).
#[cfg(feature = "shots")]
pub static SHOT_FIND: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// An HTML void tag (`<br>`, `<img ...>`), which never has a closing tag.
fn is_void(tag: &str) -> bool {
    const VOID: [&str; 14] = [
        "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr",
    ];
    let name = tag[1..]
        .split(|c: char| c.is_whitespace() || c == '>' || c == '/')
        .next()
        .unwrap_or("");
    VOID.iter().any(|v| name.eq_ignore_ascii_case(v))
}

/// Put XML / HTML tags on their own lines, indented two spaces per level.
fn indent_xml(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + s.len() / 4);
    let (mut depth, mut rest) = (0usize, s.trim());
    while !rest.is_empty() {
        let (tok, tail) = if rest.starts_with('<') {
            // comments and CDATA run to their own terminator and are one unit
            let end = [("<!--", "-->"), ("<![CDATA[", "]]>")]
                .iter()
                .find(|(open, _)| rest.starts_with(open))
                .and_then(|(open, close)| rest[open.len()..].find(close).map(|i| open.len() + i + close.len()))
                .or_else(|| rest.find('>').map(|i| i + 1))
                .unwrap_or(rest.len());
            rest.split_at(end)
        } else {
            let end = rest.find('<').unwrap_or(rest.len());
            rest.split_at(end)
        };
        rest = tail;
        let tok = tok.trim();
        if tok.is_empty() {
            continue;
        }
        let closing = tok.starts_with("</");
        let opening =
            tok.starts_with('<') && !closing && !tok.starts_with("<!") && !tok.starts_with("<?") && !tok.ends_with("/>") && !is_void(tok);
        if closing {
            depth = depth.saturating_sub(1);
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.extend(std::iter::repeat_n(' ', depth * 2));
        out.push_str(tok);
        if opening {
            depth += 1;
        }
    }
    out
}

/// A JSON array of objects as rows and columns, for the Table view.
struct Table {
    cols: Vec<String>,
    rows: Vec<Vec<String>>,
    /// More rows than are shown.
    cut: bool,
}

const MAX_ROWS: usize = 5000;
const MAX_COLS: usize = 50;

fn table_of(body: &str) -> Option<Table> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    let arr = match v {
        serde_json::Value::Array(a) => a,
        serde_json::Value::Object(o) => o.into_iter().find_map(|(_, v)| match v {
            serde_json::Value::Array(a) if a.first().is_some_and(|x| x.is_object()) => Some(a),
            _ => None,
        })?,
        _ => return None,
    };
    if !arr.first().is_some_and(|x| x.is_object()) {
        return None;
    }
    let cut = arr.len() > MAX_ROWS;
    let arr = &arr[..arr.len().min(MAX_ROWS)];
    let mut cols: Vec<String> = vec![];
    for o in arr.iter().filter_map(|x| x.as_object()) {
        for k in o.keys() {
            if cols.len() < MAX_COLS && !cols.contains(k) {
                cols.push(k.clone());
            }
        }
    }
    let rows = arr
        .iter()
        .map(|x| {
            cols.iter()
                .map(|c| match x.get(c) {
                    None | Some(serde_json::Value::Null) => String::new(),
                    Some(serde_json::Value::String(s)) => s.clone(),
                    Some(v) => v.to_string(),
                })
                .collect()
        })
        .collect();
    Some(Table { cols, rows, cut })
}

fn table_view(ui: &mut Ui, id: egui::Id, d: &crate::state::Done) {
    // parsing a huge body would freeze the UI thread
    if d.r.body.len() > 5_000_000 {
        ui.label(RichText::new("Too large for a table — use Pretty or Raw").color(p().text_weak));
        return;
    }
    type Key = (usize, usize, u64);
    let key: Key = (d.r.body.len(), d.r.body.as_ptr() as usize, widgets::code::sample_hash(&d.r.body));
    let cached: Option<(Key, Option<std::sync::Arc<Table>>)> = ui.data(|x| x.get_temp(id));
    let tab = match cached {
        Some((k, t)) if k == key => t,
        _ => {
            let t = table_of(&d.r.body).map(std::sync::Arc::new);
            ui.data_mut(|x| x.insert_temp(id, (key, t.clone())));
            t
        }
    };
    let Some(tab) = tab else {
        ui::empty_state(
            ui,
            "layout",
            "Not table-shaped",
            "Table shows a JSON array of objects, or an object holding one (for example {\"data\": [...]}).",
            None,
        );
        return;
    };
    let font = theme::mono(12.0);
    let (row_h, char_w) = ui.fonts_mut(|f| (f.row_height(&font) + 8.0, f.glyph_width(&font, '0')));
    let widths: Vec<f32> = (0..tab.cols.len())
        .map(|c| {
            let longest = tab
                .rows
                .iter()
                .take(200)
                .map(|r| r[c].chars().count())
                .max()
                .unwrap_or(0)
                .max(tab.cols[c].chars().count());
            (longest as f32 * char_w + 20.0).clamp(70.0, 260.0)
        })
        .collect();
    let total: f32 = widths.iter().sum();
    let note = if tab.cut {
        format!("Showing the first {} rows, {} columns", tab.rows.len(), tab.cols.len())
    } else {
        format!("{} rows, {} columns", tab.rows.len(), tab.cols.len())
    };
    ui.label(RichText::new(note).small().color(p().text_weak));
    let cell = |ui: &mut Ui, rect: egui::Rect, text: &str, color: egui::Color32| {
        let w = rect.width();
        let r = ui.interact(
            rect,
            ui.scope_id().with(("cell", rect.min.x as i32, rect.min.y as i32)),
            egui::Sense::hover(),
        );
        let fit = ((w - 16.0) / char_w) as usize;
        let shown = if text.chars().count() > fit {
            text.chars().take(fit.saturating_sub(1)).chain(std::iter::once('…')).collect()
        } else {
            text.to_string()
        };
        ui.painter().with_clip_rect(rect).text(
            rect.left_center() + egui::vec2(8.0, 0.0),
            egui::Align2::LEFT_CENTER,
            shown,
            font.clone(),
            color,
        );
        if text.chars().count() > fit {
            r.on_hover_text(text.chars().take(1500).collect::<String>());
        }
    };
    egui::ScrollArea::horizontal()
        .id_salt(id.with("h"))
        .auto_shrink(false)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            ui.horizontal(|ui| {
                for (c, w) in tab.cols.iter().zip(&widths) {
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(*w, row_h), egui::Sense::hover());
                    ui.painter().rect_filled(rect, 0.0, p().raised);
                    ui.painter().with_clip_rect(rect).text(
                        rect.left_center() + egui::vec2(8.0, 0.0),
                        egui::Align2::LEFT_CENTER,
                        c,
                        font.clone(),
                        p().text,
                    );
                }
            });
            egui::ScrollArea::vertical()
                .id_salt(id.with("v"))
                .auto_shrink(false)
                .show_rows(ui, row_h, tab.rows.len(), |ui, range| {
                    for i in range {
                        let (rect, _) = ui.allocate_exact_size(egui::vec2(total.max(ui.available_width()), row_h), egui::Sense::hover());
                        if i % 2 == 1 {
                            ui.painter().rect_filled(rect, 0.0, p().raised.gamma_multiply(0.5));
                        }
                        let mut at = rect.min;
                        for (v, w) in tab.rows[i].iter().zip(&widths) {
                            let r = egui::Rect::from_min_size(at, egui::vec2(*w, row_h));
                            cell(ui, r, v, p().text);
                            at.x += w;
                        }
                    }
                });
        });
}

/// The body text and language Pretty shows for a format choice (cached for the forced formats).
fn pretty(ui: &Ui, id: egui::Id, d: &crate::state::Done, fmt: Fmt) -> Option<(std::sync::Arc<String>, Lang)> {
    if fmt == Fmt::Auto {
        return None;
    }
    let key = (d.r.body.len(), d.r.body.as_ptr() as usize, fmt as usize);
    if let Some((k, t, l)) = ui.data(|x| x.get_temp::<((usize, usize, usize), std::sync::Arc<String>, Lang)>(id)) {
        if k == key {
            return Some((t, l));
        }
    }
    let (text, lang) = match fmt {
        Fmt::Json => (widgets::beautify_json(&d.r.body).unwrap_or_else(|_| d.r.body.clone()), Lang::Json),
        Fmt::Xml => (indent_xml(&d.r.body), Lang::Xml),
        Fmt::Html => (indent_xml(&d.r.body), Lang::Html),
        _ => (d.r.body.clone(), Lang::Text),
    };
    let t = std::sync::Arc::new(text);
    ui.data_mut(|x| x.insert_temp(id, (key, t.clone(), lang)));
    Some((t, lang))
}

/// The find bar: a text box, "3 of 12", previous / next, close.
fn find_bar(ui: &mut Ui, f: &mut widgets::code::Find) {
    ui.horizontal(|ui| {
        let te = ui.add(
            egui::TextEdit::singleline(&mut f.query)
                .hint_text("Find in body")
                .desired_width(200.0),
        );
        if f.focus {
            te.request_focus();
            f.focus = false;
        }
        if te.changed() {
            f.cur = 0;
            f.jump = true;
        }
        let (shift, enter) = ui.input(|i| (i.modifiers.shift, i.key_pressed(egui::Key::Enter)));
        let mut step = 0i32;
        if te.lost_focus() && enter {
            step = if shift { -1 } else { 1 };
            te.request_focus();
        }
        // egui drops the box's focus on Escape before we look, so also accept lost_focus
        if (te.has_focus() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)))
            || (te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)))
        {
            f.open = false;
        }
        let text = if f.query.is_empty() {
            String::new()
        } else if f.count == 0 {
            "No results".to_string()
        } else {
            format!("{} of {}", f.cur + 1, f.count)
        };
        ui.label(RichText::new(text).small().color(p().text_weak));
        if ui
            .add(egui::Button::new("<").frame(false))
            .on_hover_text("Previous (Shift+Enter)")
            .clicked()
        {
            step = -1;
        }
        if ui.add(egui::Button::new(">").frame(false)).on_hover_text("Next (Enter)").clicked() {
            step = 1;
        }
        if ui::icon_button(ui, "close", "Close (Esc)").clicked() {
            f.open = false;
        }
        if step != 0 && f.count > 0 {
            f.cur = (f.cur as i64 + step as i64).rem_euclid(f.count as i64) as usize;
            f.jump = true;
        }
    });
}

fn body(ui: &mut Ui, t: &mut crate::state::Tab) {
    let key = t.key;
    let has_visual = t.visual.is_some();
    let Some(Resp::Done(d)) = &t.response else { return };
    let mut mode = t.resp_mode;
    let vid = egui::Id::unique(("resp-view", key));
    let mut v: View = ui.data(|x| x.get_temp(vid)).unwrap_or(View {
        wrap: true,
        fmt: Fmt::Auto,
        find: Default::default(),
    });
    #[cfg(feature = "shots")]
    if let Some(q) = SHOT_FIND.lock().ok().and_then(|mut g| g.take()) {
        v.find = widgets::code::Find {
            open: true,
            query: q,
            jump: true,
            ..Default::default()
        };
    }
    let text_mode =
        matches!(mode, BodyMode::Pretty | BodyMode::Raw | BodyMode::Visualize) || (mode == BodyMode::Preview && !d.view.is_html);
    // Ctrl+F while the pointer is over the pane opens the find bar
    if text_mode
        && !d.view.binary
        && ui.rect_contains_pointer(ui.max_rect())
        && ui.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::F)))
    {
        v.find.open = true;
        v.find.focus = true;
    }
    let forced = (mode == BodyMode::Pretty).then(|| pretty(ui, vid.with("fmt"), d, v.fmt)).flatten();
    let (ptext, plang): (&str, Lang) = match &forced {
        Some((s, l)) => (s.as_str(), *l),
        None => (d.view.pretty.as_deref().unwrap_or(&d.r.body), d.view.lang),
    };
    ui.horizontal(|ui| {
        for (m, label) in [
            (BodyMode::Pretty, "Pretty"),
            (BodyMode::Raw, "Raw"),
            (BodyMode::Preview, "Preview"),
            (BodyMode::Visualize, "Visualize"),
            (BodyMode::Table, "Table"),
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
        if mode == BodyMode::Pretty {
            egui::ComboBox::from_id_salt(vid.with("fmtbox"))
                .width(70.0)
                .selected_text(if v.fmt == Fmt::Auto {
                    format!("Auto ({})", d.view.lang.label())
                } else {
                    v.fmt.label().to_string()
                })
                .show_ui(ui, |ui| {
                    for f in Fmt::ALL {
                        ui.selectable_value(&mut v.fmt, f, f.label());
                    }
                });
        } else {
            ui.label(RichText::new(d.view.lang.label()).color(p().text_faint).small());
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui::icon_button(ui, "copy", "Copy the body").clicked() {
                let text = match mode {
                    BodyMode::Pretty => ptext.to_string(),
                    BodyMode::Preview if d.view.is_html => ui::htmlview::to_text(d.view.preview_page(&d.r.body)),
                    _ => d.r.body.clone(),
                };
                ui.ctx().copy_text(text);
            }
            if text_mode && ui::icons::icon_button(ui, "search", "Find in the body (Ctrl+F)", v.find.open).clicked() {
                v.find.open = !v.find.open;
                v.find.focus = v.find.open;
            }
            if text_mode && ui::icons::icon_button(ui, "wrap", "Wrap long lines", v.wrap).clicked() {
                v.wrap = !v.wrap;
            }
        });
    });
    let id = ("resp-body", key);
    let show = |ui: &mut Ui, v: &mut View, text: &str, lang: Lang| {
        if v.find.open {
            find_bar(ui, &mut v.find);
        }
        let find = v.find.open.then_some(&mut v.find);
        widgets::code::view_large_with(ui, id, text, lang, v.wrap, find);
    };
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
        BodyMode::Pretty => show(ui, &mut v, ptext, plang),
        BodyMode::Raw => show(ui, &mut v, &d.r.body, Lang::Text),
        BodyMode::Preview => {
            if d.view.is_html {
                ui::htmlview::show(ui, id, d.view.preview_page(&d.r.body));
            } else {
                show(ui, &mut v, ptext, plang);
            }
        }
        BodyMode::Visualize => match &t.visual {
            Some(vis) if has_visual => show(ui, &mut v, vis, Lang::Text),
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
        BodyMode::Table => table_view(ui, vid.with("table"), d),
    }
    ui.data_mut(|x| x.insert_temp(vid, v));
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
    fn indent_html_void_tags_and_units() {
        let h = "<div><br><img src=\"a\"><IMG><hr/><p>x</p><!-- <b> --></div>";
        assert_eq!(
            indent_xml(h),
            "<div>\n  <br>\n  <img src=\"a\">\n  <IMG>\n  <hr/>\n  <p>\n    x\n  </p>\n  <!-- <b> -->\n</div>"
        );
    }

    #[test]
    fn indent_xml_prolog_and_cdata() {
        let x = "<?xml version=\"1.0\"?><!DOCTYPE a><a><![CDATA[ <x> ]]><b/></a>";
        assert_eq!(
            indent_xml(x),
            "<?xml version=\"1.0\"?>\n<!DOCTYPE a>\n<a>\n  <![CDATA[ <x> ]]>\n  <b/>\n</a>"
        );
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
