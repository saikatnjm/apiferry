//! The Console (Postman's bottom panel): every request sent, with its method, URL, status, time
//! and size, expandable to the request and response headers and bodies; and what scripts
//! logged (`log:`, `warning:`, `error:` in a compiler-like style). Filter by kind, search, clear.
//! Only the newest requests keep their details, and bodies are cut, so the Console stays small.
use crate::state::{ConsoleLine, State};
use crate::theme::{self, p};
use crate::ui;
use apiferry_core::{SendBody, SendRequest, SendResponse};
use eframe::egui::{self, RichText, Ui};

/// Most lines kept.
pub const MAX_LINES: usize = 500;
/// Requests that keep their headers and bodies (older ones keep the summary line).
pub const MAX_DETAILS: usize = 100;
/// Bytes of a body kept.
pub const BODY_KEPT: usize = 8 * 1024;

/// What a request sent and got back, for the expanded line.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Detail {
    pub request_headers: Vec<(String, String)>,
    pub request_body: String,
    pub response_headers: Vec<(String, String)>,
    pub response_body: String,
}

impl Detail {
    /// The details of one send (bodies cut to `BODY_KEPT`).
    pub fn new(sent: &SendRequest, resp: Option<&SendResponse>) -> Detail {
        let mut request_body = match &sent.body {
            SendBody::None => String::new(),
            SendBody::Text(t) => cut(t),
            SendBody::Form(f) | SendBody::Multipart(f) => cut(&f.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("\n")),
        };
        for f in &sent.files {
            if !request_body.is_empty() {
                request_body.push('\n');
            }
            match &f.field {
                Some(k) => request_body.push_str(&format!("{k}: (file {})", f.file_name)),
                None => request_body.push_str(&format!("(file {})", f.file_name)),
            }
        }
        let (response_headers, response_body) = match resp {
            Some(r) if r.body_is_base64 => (r.headers.clone(), format!("(binary, {})", ui::human_size(r.size))),
            Some(r) => (r.headers.clone(), cut(&r.body)),
            None => (vec![], String::new()),
        };
        Detail {
            request_headers: sent.headers.clone(),
            request_body,
            response_headers,
            response_body,
        }
    }
}

/// At most `BODY_KEPT` bytes of `s`, cut on a character boundary.
fn cut(s: &str) -> String {
    if s.len() <= BODY_KEPT {
        return s.to_string();
    }
    let mut end = BODY_KEPT;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n... ({} more)", &s[..end], ui::human_size((s.len() - end) as u64))
}

/// Keep the Console within its limits: `MAX_LINES` lines, details on the newest
/// `MAX_DETAILS` requests.
pub fn trim(lines: &mut Vec<ConsoleLine>) {
    if lines.len() > MAX_LINES {
        lines.drain(..lines.len() - MAX_LINES);
    }
    let mut seen = 0;
    for l in lines.iter_mut().rev() {
        if l.detail.is_some() {
            seen += 1;
            if seen > MAX_DETAILS {
                l.detail = None;
            }
        }
    }
}

/// The Console's search and filters (kept while the app runs).
#[derive(Clone, Debug, PartialEq)]
pub struct ConsoleUi {
    pub query: String,
    pub network: bool,
    pub log: bool,
    pub warn: bool,
    pub error: bool,
}

impl Default for ConsoleUi {
    fn default() -> Self {
        ConsoleUi {
            query: String::new(),
            network: true,
            log: true,
            warn: true,
            error: true,
        }
    }
}

impl ConsoleUi {
    /// Whether a line passes the filters and the search.
    pub fn shows(&self, l: &ConsoleLine) -> bool {
        let kind_on = if l.script {
            match l.method.as_str() {
                "error" => self.error,
                "warn" => self.warn,
                _ => self.log,
            }
        } else {
            self.network || l.error.is_some() && self.error
        };
        if !kind_on {
            return false;
        }
        let q = self.query.trim().to_lowercase();
        q.is_empty()
            || l.url.to_lowercase().contains(&q)
            || l.method.to_lowercase().contains(&q)
            || l.status.to_string() == q
            || l.error.as_ref().is_some_and(|e| e.to_lowercase().contains(&q))
    }
}

/// Draw the Console panel.
pub fn show(ui: &mut Ui, st: &mut State) {
    toolbar(ui, st);
    ui.add_space(4.0);
    let f = st.extras.console.clone();
    let shown: Vec<usize> = (0..st.console.len()).filter(|&i| f.shows(&st.console[i])).collect();
    if shown.is_empty() {
        ui.add_space(12.0);
        let text = if st.console.is_empty() {
            "Requests you send and what scripts log show up here."
        } else {
            "No lines match the filters."
        };
        ui.label(RichText::new(text).color(p().text_faint));
        return;
    }
    egui::ScrollArea::vertical()
        .id_salt("console")
        .auto_shrink(false)
        .stick_to_bottom(true)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for i in shown {
                line(ui, &st.console[i], i);
            }
        });
}

fn toolbar(ui: &mut Ui, st: &mut State) {
    let total = st.console.len();
    let c = &mut st.extras.console;
    let mut clear = false;
    let mut close = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Console").strong().color(p().text));
        ui.add_space(8.0);
        ui.add(
            egui::TextEdit::singleline(&mut c.query)
                .hint_text("Search the Console")
                .desired_width(220.0),
        );
        ui.add_space(6.0);
        for (on, label) in [
            (&mut c.network, "Network"),
            (&mut c.log, "Log"),
            (&mut c.warn, "Warnings"),
            (&mut c.error, "Errors"),
        ] {
            let text = RichText::new(label).small().color(if *on { p().accent } else { p().text_faint });
            if ui.add(egui::Button::new(text).selected(*on)).clicked() {
                *on = !*on;
            }
        }
        ui.label(RichText::new(format!("{total} lines")).color(p().text_faint).small());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            close = ui::icon_button(ui, "close", "Close (Ctrl+Alt+C)").clicked();
            clear = ui::link(ui, "Clear").clicked();
        });
    });
    if clear {
        st.console.clear();
        st.console.shrink_to_fit();
    }
    if close {
        st.console_open = false;
    }
}

fn mono(text: impl Into<String>, color: egui::Color32) -> RichText {
    RichText::new(text).font(theme::mono(11.5)).color(color)
}

fn line(ui: &mut Ui, l: &ConsoleLine, i: usize) {
    if l.script {
        let (color, tag) = match l.method.as_str() {
            "error" => (p().err, "error:"),
            "warn" => (p().warn, "warning:"),
            "info" => (p().accent, "info:"),
            _ => (p().text_weak, "log:"),
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(mono(tag, color));
            ui.label(mono(&l.url, p().text));
        });
        return;
    }
    let summary = |ui: &mut Ui| {
        ui.label(mono(&l.method, theme::method_color(&l.method)));
        ui.label(mono(&l.url, p().text));
        match &l.error {
            Some(e) => {
                ui.label(mono(format!("error: {e}"), p().err));
            }
            None => {
                ui.label(mono(l.status.to_string(), theme::status_color(l.status)));
                ui.label(mono(format!("{} ms · {}", l.time_ms, ui::human_size(l.size)), p().text_faint));
            }
        }
    };
    let Some(d) = &l.detail else {
        ui.horizontal(summary);
        return;
    };
    let id = ui.make_persistent_id(("console-line", i, l.url.len(), l.time_ms));
    egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false)
        .show_header(ui, |ui| ui.horizontal(summary))
        .body(|ui| detail(ui, d));
}

fn detail(ui: &mut Ui, d: &Detail) {
    let headers = |ui: &mut Ui, title: &str, hs: &[(String, String)]| {
        ui.label(RichText::new(title).color(p().text_weak).small().strong());
        if hs.is_empty() {
            ui.label(mono("(none)", p().text_faint));
        }
        for (k, v) in hs {
            ui.horizontal_wrapped(|ui| {
                ui.label(mono(format!("{k}:"), p().accent2));
                ui.label(mono(v, p().text));
            });
        }
    };
    let body = |ui: &mut Ui, title: &str, b: &str| {
        if b.is_empty() {
            return;
        }
        ui.label(RichText::new(title).color(p().text_weak).small().strong());
        ui.add(egui::Label::new(mono(b, p().text)).wrap());
    };
    headers(ui, "Request Headers", &d.request_headers);
    body(ui, "Request Body", &d.request_body);
    ui.add_space(4.0);
    headers(ui, "Response Headers", &d.response_headers);
    body(ui, "Response Body", &d.response_body);
    ui.add_space(6.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn net(url: &str, detail: bool) -> ConsoleLine {
        ConsoleLine {
            method: "GET".into(),
            url: url.into(),
            status: 200,
            time_ms: 1,
            size: 1,
            error: None,
            script: false,
            detail: detail.then(Default::default),
        }
    }

    #[test]
    fn trim_keeps_the_newest() {
        let mut v: Vec<ConsoleLine> = (0..MAX_LINES + 20).map(|i| net(&format!("/{i}"), true)).collect();
        trim(&mut v);
        assert_eq!(v.len(), MAX_LINES);
        assert_eq!(v[0].url, "/20");
        assert_eq!(v.iter().filter(|l| l.detail.is_some()).count(), MAX_DETAILS);
        assert!(v.last().is_some_and(|l| l.detail.is_some()));
    }

    #[test]
    fn filters_and_search() {
        let mut f = ConsoleUi::default();
        let mut log = net("hello there", false);
        log.script = true;
        log.method = "warn".into();
        assert!(f.shows(&log));
        f.warn = false;
        assert!(!f.shows(&log));
        f.query = "users".into();
        assert!(f.shows(&net("http://x.test/users", false)));
        assert!(!f.shows(&net("http://x.test/pets", false)));
        f.query = "200".into();
        assert!(f.shows(&net("http://x.test/pets", false)));
    }

    #[test]
    fn details_cut_big_bodies() {
        let sent = SendRequest {
            body: SendBody::Text("x".repeat(BODY_KEPT + 10)),
            ..Default::default()
        };
        let d = Detail::new(&sent, None);
        assert!(d.request_body.len() < BODY_KEPT + 40);
        assert!(d.request_body.ends_with("more)"));
    }
}
