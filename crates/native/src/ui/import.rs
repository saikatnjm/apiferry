//! The Import dialog, like Postman's: drop or choose a file, paste text, or give a link. The
//! input is read on a worker thread and previewed (format, collections with their requests,
//! environments, warnings) before anything is added; Import then hands it to the server, which
//! stores it for the workspace. Formats: whatever `apiferry_core::import` reads (Postman v2 and
//! v2.1 collections, environments and data dumps, OpenAPI 3 / Swagger 2 in JSON or YAML,
//! Insomnia, Hoppscotch, HAR, cURL). The dialog's text is freed when it closes.
use crate::net::Method;
use crate::state::{Modal, State};
use crate::theme::{self, p};
use crate::ui;
use crate::ui::filepick::{self, FilePick, Purpose};
use apiferry_core::import::ImportResult;
use eframe::egui::{self, RichText, Ui};
use serde_json::{json, Value};

/// Biggest file or text read.
const MAX_BYTES: u64 = 30 * 1024 * 1024;

/// Where the import comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    #[default]
    File,
    Text,
    Link,
}

/// What will be imported, read from the input.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Preview {
    /// "Postman Collection v2.1", "OpenAPI 3", ...
    pub format: String,
    /// (name, requests, folders) per collection.
    pub collections: Vec<(String, usize, usize)>,
    pub environments: Vec<String>,
    pub warnings: Vec<String>,
}

impl Preview {
    /// Summarise an import result.
    pub fn of(r: &ImportResult) -> Preview {
        fn folders(items: &[apiferry_core::import::ImportedItem]) -> usize {
            items
                .iter()
                .map(|i| if i.data.is_folder() { 1 + folders(&i.children) } else { 0 })
                .sum()
        }
        Preview {
            format: r.format.to_string(),
            collections: r
                .collections
                .iter()
                .map(|c| (c.name.clone(), c.request_count(), folders(&c.items)))
                .collect(),
            environments: r.environments.iter().map(|e| e.name.clone()).collect(),
            warnings: r.warnings.iter().take(5).cloned().collect(),
        }
    }

    fn is_empty(&self) -> bool {
        self.collections.is_empty() && self.environments.is_empty()
    }
}

/// The dialog's state (in `State::extras.import` while it is open).
#[derive(Default)]
pub struct ImportDlg {
    pub source: Source,
    /// The file's text or the pasted text.
    pub text: String,
    /// The file's name.
    pub file: String,
    pub link: String,
    /// Accept any TLS certificate when fetching the link.
    pub insecure: bool,
    /// The preview of what was read, or why it can't be imported.
    pub preview: Option<Result<Preview, String>>,
    pub busy: bool,
    /// Bumped on every read, so a late answer for older input is dropped.
    run: u64,
}

/// Open the dialog.
pub fn open(st: &mut State) {
    st.extras.import = Some(Box::default());
    st.modal = Some(Modal::Import);
}

/// Open the dialog with a file (dropped on the window) and read it.
pub fn open_file(st: &mut State, path: &std::path::Path) {
    open(st);
    let Some(d) = st.extras.import.as_deref_mut() else { return };
    match read_file(path) {
        Ok(text) => {
            d.file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            d.text = text;
            read_text(st);
        }
        Err(e) => d.preview = Some(Err(e)),
    }
}

/// Names in the preview that this workspace already has (exactly the same name), each with what it
/// is: importing them again makes a second copy, so the dialog says so before Import.
pub fn already_here(pv: &Preview, st: &State) -> Vec<(String, &'static str)> {
    let mut out = vec![];
    for (name, ..) in &pv.collections {
        if st.collections.iter().any(|c| &c.name == name) {
            out.push((name.clone(), "collection"));
        }
    }
    for name in &pv.environments {
        if st.envs.iter().any(|e| &e.name == name) {
            out.push((name.clone(), "environment"));
        }
    }
    out
}

/// What the person did; done after drawing.
enum Act {
    ReadText,
    ReadLink,
    Import,
}

/// Draw the dialog (inside the modal frame).
pub fn show(ui: &mut Ui, st: &mut State, close: &mut bool) {
    let Some(mut d) = st.extras.import.take() else {
        *close = true;
        return;
    };
    let mut act = None;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Import").size(16.0).strong().color(p().text));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui::icon_button(ui, "close", "Close").clicked() {
                *close = true;
            }
        });
    });
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        for (s, label) in [(Source::File, "File"), (Source::Text, "Raw text"), (Source::Link, "Link")] {
            if ui.selectable_label(d.source == s, label).clicked() && d.source != s {
                d.source = s;
                d.preview = None;
            }
        }
    });
    ui.add_space(8.0);
    match d.source {
        Source::File => file_page(ui, &mut d, &mut act),
        Source::Text => text_page(ui, &mut d, &mut act),
        Source::Link => link_page(ui, &mut d, &mut act),
    }
    ui.add_space(8.0);
    let dups = match &d.preview {
        Some(Ok(pv)) => already_here(pv, st),
        _ => vec![],
    };
    preview(ui, &d, &dups);
    let ready = matches!(&d.preview, Some(Ok(p)) if !p.is_empty()) && !d.busy;
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Postman, OpenAPI (JSON or YAML), Insomnia, Hoppscotch, HAR and cURL.")
                .color(p().text_faint)
                .small(),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let label = if dups.is_empty() { "Import" } else { "Import anyway" };
            let w = if dups.is_empty() { 90.0 } else { 130.0 };
            let r = ui.add_enabled_ui(ready, |ui| ui::accent_button(ui, label, w)).inner;
            if r.clicked() && ready {
                act = Some(Act::Import);
            }
            if ui::button(ui, "Cancel").clicked() {
                *close = true;
            }
        });
    });
    if *close {
        return; // the text is dropped with the dialog
    }
    st.extras.import = Some(d);
    match act {
        Some(Act::ReadText) => read_text(st),
        Some(Act::ReadLink) => read_link(st),
        Some(Act::Import) if do_import(st) => {
            *close = true;
            st.extras.import = None;
        }
        Some(Act::Import) | None => {}
    }
}

fn file_page(ui: &mut Ui, d: &mut ImportDlg, act: &mut Option<Act>) {
    // a file dropped on the window (one chosen with the button arrives through `open_file`)
    let (dropped, hovering) = ui.input(|i| {
        (
            i.raw.dropped_files.first().map(|f| f.path().to_path_buf()),
            !i.raw.hovered_files.is_empty(),
        )
    });
    if let Some(path) = dropped {
        match read_file(&path) {
            Ok(text) => {
                d.file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                d.text = text;
                *act = Some(Act::ReadText);
            }
            Err(e) => d.preview = Some(Err(e)),
        }
    }
    let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 120.0), egui::Sense::click());
    let stroke = if hovering || r.hovered() { p().accent } else { p().border_strong };
    ui.painter().rect_filled(
        rect,
        egui::CornerRadius::same(theme::RADIUS),
        if hovering { theme::alpha(p().accent, 0.08) } else { p().surface },
    );
    ui.painter().rect_stroke(
        rect,
        egui::CornerRadius::same(theme::RADIUS),
        egui::Stroke::new(1.0, stroke),
        egui::StrokeKind::Inside,
    );
    ui::icon_at(
        ui,
        "import",
        egui::Rect::from_center_size(rect.center() - egui::vec2(0.0, 22.0), egui::vec2(22.0, 22.0)),
        p().text_weak,
    );
    let line = if d.file.is_empty() {
        "Drop a file here, or click to choose one".to_string()
    } else {
        format!("{} ({})", d.file, ui::human_size(d.text.len() as u64))
    };
    ui.painter().text(
        rect.center() + egui::vec2(0.0, 8.0),
        egui::Align2::CENTER_CENTER,
        line,
        theme::body(13.0),
        p().text,
    );
    ui.painter().text(
        rect.center() + egui::vec2(0.0, 28.0),
        egui::Align2::CENTER_CENTER,
        "JSON, YAML or text",
        theme::body(11.5),
        p().text_faint,
    );
    if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        filepick::open(
            ui.ctx(),
            FilePick::open_file(
                Purpose::Import,
                "Choose a file to import",
                &["json", "yaml", "yml", "har", "txt", "sh"],
            ),
        );
    }
}

fn text_page(ui: &mut Ui, d: &mut ImportDlg, act: &mut Option<Act>) {
    let r = egui::ScrollArea::vertical()
        .id_salt("import-text")
        .max_height(200.0)
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut d.text)
                    .hint_text("Paste a cURL command, a Postman or Insomnia export, an OpenAPI spec (JSON or YAML) or a HAR file")
                    .font(theme::mono(12.0))
                    .desired_rows(9)
                    .desired_width(f32::INFINITY),
            )
        })
        .inner;
    if r.changed() {
        d.preview = None;
        d.file.clear();
    }
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let can = !d.text.trim().is_empty() && !d.busy;
        if ui.add_enabled(can, egui::Button::new("Continue")).clicked() {
            *act = Some(Act::ReadText);
        }
        if d.busy {
            ui.add(egui::Spinner::new().color(p().accent));
        }
    });
}

fn link_page(ui: &mut Ui, d: &mut ImportDlg, act: &mut Option<Act>) {
    ui.label(RichText::new("A link to a spec or export file, or to a Swagger UI or ReDoc page.").color(p().text_weak));
    ui.add_space(4.0);
    let r = ui.add(
        egui::TextEdit::singleline(&mut d.link)
            .hint_text("https://api.example.test/openapi.json")
            .desired_width(f32::INFINITY),
    );
    if r.changed() {
        d.preview = None;
    }
    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    ui.horizontal(|ui| {
        ui.checkbox(&mut d.insecure, "Accept any certificate");
        let can = d.link.trim().starts_with("http") && !d.busy;
        if ui.add_enabled(can, egui::Button::new("Continue")).clicked() || enter && can {
            *act = Some(Act::ReadLink);
        }
        if d.busy {
            ui.add(egui::Spinner::new().color(p().accent));
        }
    });
}

fn preview(ui: &mut Ui, d: &ImportDlg, dups: &[(String, &'static str)]) {
    let Some(res) = &d.preview else { return };
    egui::Frame::new()
        .fill(p().surface)
        .stroke(egui::Stroke::new(1.0, p().border))
        .corner_radius(theme::RADIUS)
        .inner_margin(10)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            match res {
                Err(e) => {
                    ui.label(RichText::new(e).color(p().err));
                }
                Ok(pv) if pv.is_empty() => {
                    ui.label(RichText::new(format!("{}: nothing to import.", pv.format)).color(p().warn));
                }
                Ok(pv) => {
                    ui.label(RichText::new(format!("Found {}", pv.format)).strong().color(p().text));
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical()
                        .id_salt("import-preview")
                        .max_height(150.0)
                        .show(ui, |ui| {
                            for (name, reqs, folders) in &pv.collections {
                                ui.horizontal(|ui| {
                                    let r = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover()).0;
                                    ui::icon_at(ui, "collection", r, p().text_weak);
                                    ui.label(RichText::new(name).color(p().text));
                                    let what = match folders {
                                        0 => format!("{reqs} requests"),
                                        f => format!("{reqs} requests in {f} folders"),
                                    };
                                    ui.label(RichText::new(what).color(p().text_faint).small());
                                });
                            }
                            for name in &pv.environments {
                                ui.horizontal(|ui| {
                                    let r = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover()).0;
                                    ui::icon_at(ui, "env", r, p().text_weak);
                                    ui.label(RichText::new(name).color(p().text));
                                    ui.label(RichText::new("environment").color(p().text_faint).small());
                                });
                            }
                        });
                    for w in &pv.warnings {
                        ui.label(RichText::new(format!("Note: {w}")).color(p().warn).small());
                    }
                    if !dups.is_empty() {
                        ui.add_space(6.0);
                        let list = dups
                            .iter()
                            .map(|(n, what)| format!("\u{201c}{n}\u{201d} ({what})"))
                            .collect::<Vec<_>>()
                            .join(", ");
                        ui.label(
                            RichText::new(format!(
                                "Already in this workspace with the same name: {list}. Importing adds a second copy; \
                                 the one you have stays as it is."
                            ))
                            .color(p().warn),
                        );
                    }
                }
            }
        });
}

/// Read a file to import. Err: a message to show.
fn read_file(path: &std::path::Path) -> Result<String, String> {
    let size = std::fs::metadata(path).map_err(|e| format!("Couldn't read the file: {e}"))?.len();
    if size > MAX_BYTES {
        return Err(format!("The file is {}; files up to 30 MB can be imported.", ui::human_size(size)));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("Couldn't read the file: {e}"))?;
    String::from_utf8(bytes).map_err(|_| "This file isn't text. Choose a JSON, YAML or text export.".to_string())
}

/// Read the text (file or pasted) on a worker thread and show what it holds.
fn read_text(st: &mut State) {
    let Some(d) = st.extras.import.as_deref_mut() else { return };
    d.run += 1;
    d.busy = true;
    d.preview = None;
    let (run, text) = (d.run, d.text.clone());
    st.net.exec(
        move |_| apiferry_core::import::import_text(&text, None).map(|r| Preview::of(&r)),
        move |st, res| {
            if let Some(d) = st.extras.import.as_deref_mut().filter(|d| d.run == run) {
                d.busy = false;
                d.preview = Some(res);
            }
        },
    );
}

/// Fetch the link (and the spec a docs page points to) and show what it holds.
fn read_link(st: &mut State) {
    let Some(d) = st.extras.import.as_deref_mut() else { return };
    d.run += 1;
    d.busy = true;
    d.preview = None;
    let (run, url, insecure) = (d.run, d.link.trim().to_string(), d.insecure);
    st.net.run(
        async move {
            apiferry_core::import::remote::import_url(&url, insecure)
                .await
                .map(|r| Preview::of(&r.result))
        },
        move |st, res| {
            if let Some(d) = st.extras.import.as_deref_mut().filter(|d| d.run == run) {
                d.busy = false;
                d.preview = Some(res);
            }
        },
    );
}

/// Send it to the server. True when the import started (the dialog closes).
fn do_import(st: &mut State) -> bool {
    let Some(wid) = st.workspace_id.clone() else { return false };
    if !st.can_edit() {
        st.error("You can view this workspace but not change it.");
        return false;
    }
    let Some(d) = st.extras.import.as_deref() else { return false };
    let (path, body, what) = match d.source {
        Source::Link => (
            format!("/workspaces/{wid}/import-url"),
            json!({ "url": d.link.trim(), "insecure": d.insecure }),
            d.link.trim().to_string(),
        ),
        _ => (
            format!("/workspaces/{wid}/import"),
            json!({ "text": d.text }),
            if d.file.is_empty() {
                "the text".to_string()
            } else {
                d.file.clone()
            },
        ),
    };
    st.net.call::<Value>(Method::Post, &path, Some(body), move |st, res| match res {
        Ok(v) => {
            st.toast(summary(&v, &what));
            st.load_snapshot(false);
        }
        Err(e) => st.error(format!("Couldn't import {what}: {}", e.msg)),
    });
    true
}

/// "Imported Shop API (12 requests) and 1 environment from x.json"
fn summary(v: &Value, what: &str) -> String {
    let list = v["imported"].as_array().cloned().unwrap_or_default();
    let cols: Vec<String> = list
        .iter()
        .filter(|x| x["kind"] == "collection")
        .map(|x| {
            format!(
                "{} ({} requests)",
                x["name"].as_str().unwrap_or("collection"),
                x["requests"].as_u64().unwrap_or(0)
            )
        })
        .collect();
    let envs = list.iter().filter(|x| x["kind"] == "environment").count();
    let mut parts = vec![];
    if !cols.is_empty() {
        parts.push(cols.join(", "));
    }
    match envs {
        0 => {}
        1 => parts.push("1 environment".into()),
        n => parts.push(format!("{n} environments")),
    }
    if parts.is_empty() {
        return format!("Nothing was imported from {what}.");
    }
    format!("Imported {} from {what}", parts.join(" and "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_of_a_curl_command() {
        let r = apiferry_core::import::import_text("curl -X POST https://api.example.test/users -d 'a=1'", None).expect("imports");
        let pv = Preview::of(&r);
        assert_eq!(pv.collections.len(), 1);
        assert_eq!(pv.collections[0].1, 1);
        assert!(!pv.is_empty());
    }

    #[test]
    fn preview_counts_folders() {
        let text = r#"{"info":{"name":"Shop","schema":"https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},
            "item":[{"name":"Users","item":[{"name":"List","request":{"method":"GET","url":"http://h.test/u"}},
            {"name":"Admin","item":[{"name":"Get","request":{"method":"GET","url":"http://h.test/a"}}]}]}]}"#;
        let r = apiferry_core::import::import_text(text, None).expect("imports");
        assert_eq!(Preview::of(&r).collections, vec![("Shop".to_string(), 2, 2)]);
    }

    #[test]
    fn a_second_import_of_the_same_names_is_flagged() {
        let mut st = crate::state::State::new(Default::default(), vec![]);
        let one = |name: &str| json!({ "id": name, "workspace_id": "w", "name": name, "rev": 1 });
        st.collections.push(serde_json::from_value(one("Shop API")).expect("a collection"));
        st.envs.push(serde_json::from_value(one("Shop local")).expect("an environment"));
        let pv = Preview {
            format: "Postman".into(),
            collections: vec![("Shop API".into(), 3, 0), ("Shop api".into(), 1, 0)],
            environments: vec!["Shop local".into(), "Other".into()],
            warnings: vec![],
        };
        // exactly the same name only: "Shop api" is a different name
        assert_eq!(
            already_here(&pv, &st),
            vec![("Shop API".to_string(), "collection"), ("Shop local".to_string(), "environment")]
        );
    }

    #[test]
    fn summaries_read_well() {
        let v = json!({ "imported": [
            { "kind": "collection", "name": "Shop", "requests": 3 },
            { "kind": "environment", "name": "Dev" },
        ]});
        assert_eq!(summary(&v, "x.json"), "Imported Shop (3 requests) and 1 environment from x.json");
        assert_eq!(summary(&json!({}), "x"), "Nothing was imported from x.");
    }
}
