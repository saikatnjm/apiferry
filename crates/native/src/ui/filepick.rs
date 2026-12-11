//! A small file browser dialog, drawn in the app (no extra crates, no system dialog): a path
//! bar, Home / Recent / drive shortcuts, folders then files, a name filter, and a file name box
//! when saving. Used to pick a binary body, form-data files, Runner data files, files to import,
//! and where to save exports.
//!
//! How to use it: `open(ctx, FilePick::open_file(...))` (or `save_file`), then each frame
//! `take(ctx, id)` gives the chosen path once, for `Purpose::Field(id)`. Imports and exports
//! are finished here directly (they need the state, not a widget). The folder is read only when
//! you move to it, never per frame, and the dialog's memory is dropped when it closes.
use crate::net::Method;
use crate::persist;
use crate::state::State;
use crate::theme::{self, p};
use crate::ui;
use eframe::egui::{self, RichText, Ui};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Most entries listed in one folder.
const MAX_ENTRIES: usize = 5000;
/// Folders remembered under "Recent".
const MAX_RECENT: usize = 8;

/// What the chosen path is for.
#[derive(Clone, Debug, PartialEq)]
pub enum Purpose {
    /// A widget waits for it: `take(ctx, id)` hands it over.
    Field(egui::Id),
    /// Import the file into the current workspace (Postman, OpenAPI, cURL...).
    Import,
    /// Export a collection ("collection") or an environment ("env") to this path.
    Export {
        /// "collection" or "env".
        kind: &'static str,
        /// Its id.
        id: String,
    },
}

#[derive(Clone, Debug)]
struct Entry {
    name: String,
    dir: bool,
    size: u64,
}

/// The dialog's state while it is open.
pub struct FilePick {
    purpose: Purpose,
    title: String,
    save: bool,
    /// Lower-case extensions the list shows (empty: every file).
    exts: Vec<String>,
    dir: PathBuf,
    path_text: String,
    entries: Vec<Entry>,
    filter: String,
    name: String,
    all_files: bool,
    hidden: bool,
    selected: Option<String>,
    error: Option<String>,
    recent: Vec<String>,
}

/// Folders used before, kept on this device.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Recent {
    dirs: Vec<String>,
}

const RECENT_FILE: &str = "recent-folders.json";

impl FilePick {
    fn new(purpose: Purpose, title: &str, save: bool) -> FilePick {
        let recent: Recent = persist::load(RECENT_FILE);
        let dir = recent.dirs.first().map(PathBuf::from).filter(|d| d.is_dir()).unwrap_or_else(home);
        let mut f = FilePick {
            purpose,
            title: title.to_string(),
            save,
            exts: vec![],
            dir: PathBuf::new(),
            path_text: String::new(),
            entries: vec![],
            filter: String::new(),
            name: String::new(),
            all_files: false,
            hidden: false,
            selected: None,
            error: None,
            recent: recent.dirs,
        };
        f.go(dir);
        f
    }

    /// Choose an existing file. `exts`: extensions to list ("json", "csv"; empty: any file).
    pub fn open_file(purpose: Purpose, title: &str, exts: &[&str]) -> FilePick {
        let mut f = FilePick::new(purpose, title, false);
        f.exts = exts.iter().map(|e| e.to_ascii_lowercase()).collect();
        f
    }

    /// Choose where to save a file, starting with `name`.
    pub fn save_file(purpose: Purpose, title: &str, name: &str) -> FilePick {
        let mut f = FilePick::new(purpose, title, true);
        f.name = name.to_string();
        f.exts = Path::new(name)
            .extension()
            .map(|e| vec![e.to_string_lossy().to_ascii_lowercase()])
            .unwrap_or_default();
        f
    }

    /// Move to a folder and read it.
    fn go(&mut self, dir: PathBuf) {
        match list_dir(&dir) {
            Ok(entries) => {
                self.path_text = dir.display().to_string();
                self.dir = dir;
                self.entries = entries;
                self.selected = None;
                self.error = None;
            }
            Err(e) => self.error = Some(format!("Can't open {}: {e}", dir.display())),
        }
    }

    fn shown(&self, e: &Entry) -> bool {
        if !self.hidden && e.name.starts_with('.') {
            return false;
        }
        let q = self.filter.trim().to_lowercase();
        if !q.is_empty() && !e.name.to_lowercase().contains(&q) {
            return false;
        }
        e.dir || self.all_files || matches_ext(&e.name, &self.exts)
    }

    fn remember(&mut self) {
        let d = self.dir.display().to_string();
        self.recent.retain(|x| *x != d);
        self.recent.insert(0, d);
        self.recent.truncate(MAX_RECENT);
        persist::save(RECENT_FILE, &Recent { dirs: self.recent.clone() });
    }
}

/// Does `name` end with one of `exts` (any file when `exts` is empty)?
pub fn matches_ext(name: &str, exts: &[String]) -> bool {
    if exts.is_empty() {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    exts.iter().any(|e| lower.ends_with(&format!(".{e}")))
}

/// Folders first, then files, each sorted by name (case does not matter).
fn list_dir(dir: &Path) -> std::io::Result<Vec<Entry>> {
    let mut out = vec![];
    for e in std::fs::read_dir(dir)?.flatten().take(MAX_ENTRIES) {
        let name = e.file_name().to_string_lossy().into_owned();
        // follow links: a link to a folder opens like a folder
        let meta = std::fs::metadata(e.path()).or_else(|_| e.metadata());
        let (is_dir, size) = meta.map(|m| (m.is_dir(), m.len())).unwrap_or((false, 0));
        out.push(Entry { name, dir: is_dir, size });
    }
    sort_entries(&mut out);
    Ok(out)
}

fn sort_entries(v: &mut [Entry]) {
    v.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// Places in the left column: Home, Downloads, Documents, Desktop, and the drives or "/".
fn places() -> Vec<(String, PathBuf)> {
    let h = home();
    let mut out = vec![("Home".to_string(), h.clone())];
    for d in ["Downloads", "Documents", "Desktop"] {
        let p = h.join(d);
        if p.is_dir() {
            out.push((d.to_string(), p));
        }
    }
    if cfg!(windows) {
        for c in b'A'..=b'Z' {
            let p = PathBuf::from(format!("{}:\\", c as char));
            if p.is_dir() {
                out.push((format!("Drive {}:", c as char), p));
            }
        }
    } else {
        out.push(("Computer".to_string(), PathBuf::from("/")));
    }
    out
}

fn slot_id() -> egui::Id {
    egui::Id::unique("apiferry-file-pick")
}

fn result_id(id: egui::Id) -> egui::Id {
    id.with("picked")
}

/// Open the dialog (replaces one already open).
pub fn open(ctx: &egui::Context, pick: FilePick) {
    ctx.data_mut(|d| d.insert_temp(slot_id(), Arc::new(Mutex::new(pick))));
}

/// The dialog is open (the app holds its shortcuts meanwhile).
pub fn is_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<Arc<Mutex<FilePick>>>(slot_id()).is_some())
}

/// The path chosen for `Purpose::Field(id)`, once.
pub fn take(ctx: &egui::Context, id: egui::Id) -> Option<PathBuf> {
    ctx.data_mut(|d| d.remove_temp::<PathBuf>(result_id(id)))
}

/// Draw the dialog when it is open; finish imports and exports.
pub fn show(ctx: &egui::Context, st: &mut State) {
    let Some(slot) = ctx.data(|d| d.get_temp::<Arc<Mutex<FilePick>>>(slot_id())) else {
        return;
    };
    let mut f = slot.lock().unwrap_or_else(|e| e.into_inner());
    let mut chosen = None;
    let mut close = false;
    let resp = egui::Modal::new(egui::Id::unique("file-pick-modal"))
        .backdrop_color(egui::Color32::from_black_alpha(140))
        .show(ctx, |ui| {
            ui.set_width(720.0);
            chosen = dialog(ui, &mut f, &mut close);
        });
    if resp.should_close() {
        close = true;
    }
    if let Some(path) = chosen {
        f.remember();
        let purpose = f.purpose.clone();
        drop(f);
        ctx.data_mut(|d| d.remove::<Arc<Mutex<FilePick>>>(slot_id()));
        deliver(ctx, st, purpose, path);
        return;
    }
    drop(f);
    if close {
        ctx.data_mut(|d| d.remove::<Arc<Mutex<FilePick>>>(slot_id()));
    }
}

fn deliver(ctx: &egui::Context, st: &mut State, purpose: Purpose, path: PathBuf) {
    match purpose {
        Purpose::Field(id) => {
            ctx.data_mut(|d| d.insert_temp(result_id(id), path));
            ctx.request_repaint();
        }
        Purpose::Import => import(st, &path),
        Purpose::Export { kind, id } => export(st, kind, &id, path),
    }
}

/// The dialog's body. Returns the chosen path.
fn dialog(ui: &mut Ui, f: &mut FilePick, close: &mut bool) -> Option<PathBuf> {
    ui.label(RichText::new(&f.title).size(16.0).strong().color(p().text));
    ui.add_space(6.0);
    path_bar(ui, f);
    ui.add_space(6.0);
    // places on the left, the folder on the right, in a fixed-height box
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 340.0), egui::Sense::hover());
    let side_w = 150.0;
    let left = egui::Rect::from_min_size(rect.min, egui::vec2(side_w, rect.height()));
    let right = egui::Rect::from_min_max(egui::pos2(rect.min.x + side_w + 12.0, rect.min.y), rect.max);
    ui.painter()
        .vline(rect.min.x + side_w + 6.0, rect.y_range(), egui::Stroke::new(1.0, p().border));
    let mut lu = ui.new_child(egui::UiBuilder::new().max_rect(left).id_salt("pick-left"));
    side(&mut lu, f);
    let mut ru = ui.new_child(egui::UiBuilder::new().max_rect(right).id_salt("pick-right"));
    let chosen = list(&mut ru, f);
    if let Some(e) = &f.error {
        ui.label(RichText::new(e).color(p().err));
    }
    ui.add_space(6.0);
    chosen.or_else(|| footer(ui, f, close))
}

fn path_bar(ui: &mut Ui, f: &mut FilePick) {
    ui.horizontal(|ui| {
        if ui::button(ui, "Up").on_hover_text("Up one folder").clicked() {
            if let Some(parent) = f.dir.parent().map(Path::to_path_buf) {
                f.go(parent);
            }
        }
        let r = ui.add(
            egui::TextEdit::singleline(&mut f.path_text)
                .font(theme::mono(12.5))
                .desired_width(ui.available_width() - 190.0),
        );
        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            let to = PathBuf::from(f.path_text.trim());
            if to.is_dir() {
                f.go(to);
            } else if to.is_file() {
                if let (Some(dir), Some(name)) = (to.parent(), to.file_name()) {
                    let name = name.to_string_lossy().into_owned();
                    f.go(dir.to_path_buf());
                    f.selected = Some(name.clone());
                    if f.save {
                        f.name = name;
                    }
                }
            } else {
                f.error = Some("There is no folder at that path.".into());
            }
        }
        ui.add(egui::TextEdit::singleline(&mut f.filter).hint_text("Filter").desired_width(180.0));
    });
}

fn side(ui: &mut Ui, f: &mut FilePick) {
    let mut to = None;
    egui::ScrollArea::vertical().id_salt("pick-side").show(ui, |ui| {
        for (label, path) in places() {
            if ui.selectable_label(f.dir == path, label).clicked() {
                to = Some(path);
            }
        }
        if !f.recent.is_empty() {
            ui.add_space(8.0);
            ui.label(RichText::new("Recent").color(p().text_faint).small());
            for d in &f.recent {
                let short = Path::new(d)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| d.clone());
                if ui
                    .selectable_label(f.dir.as_os_str() == d.as_str(), short)
                    .on_hover_text(d)
                    .clicked()
                {
                    to = Some(PathBuf::from(d));
                }
            }
        }
    });
    if let Some(p) = to {
        f.go(p);
    }
}

/// The folder's entries. A double click opens a folder or chooses a file.
fn list(ui: &mut Ui, f: &mut FilePick) -> Option<PathBuf> {
    let shown: Vec<usize> = (0..f.entries.len()).filter(|&i| f.shown(&f.entries[i])).collect();
    let mut open_dir = None;
    let mut chosen = None;
    if shown.is_empty() {
        ui.add_space(30.0);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("Nothing here").color(p().text_faint));
        });
        return None;
    }
    let row_h = 24.0;
    egui::ScrollArea::vertical()
        .id_salt(("pick-list", f.dir.display().to_string()))
        .auto_shrink(false)
        .show_rows(ui, row_h, shown.len(), |ui, range| {
            for &i in &shown[range] {
                let e = &f.entries[i];
                let sel = f.selected.as_deref() == Some(e.name.as_str());
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), row_h), egui::Sense::click());
                if sel {
                    ui.painter().rect_filled(rect, theme::RADIUS_SM, theme::alpha(p().accent, 0.16));
                } else if resp.hovered() {
                    ui.painter().rect_filled(rect, theme::RADIUS_SM, p().raised);
                }
                let at = egui::pos2(rect.min.x + 14.0, rect.center().y);
                if e.dir {
                    ui::icon_at(ui, "folder", egui::Rect::from_center_size(at, egui::vec2(14.0, 14.0)), p().accent);
                } else {
                    // a plain page outline (the icon set has no file icon)
                    ui.painter().rect_stroke(
                        egui::Rect::from_center_size(at, egui::vec2(10.0, 13.0)),
                        2.0,
                        egui::Stroke::new(1.3, p().text_weak),
                        egui::StrokeKind::Inside,
                    );
                }
                ui.painter().text(
                    egui::pos2(rect.min.x + 30.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    &e.name,
                    theme::body(13.0),
                    p().text,
                );
                if !e.dir {
                    ui.painter().text(
                        egui::pos2(rect.max.x - 8.0, rect.center().y),
                        egui::Align2::RIGHT_CENTER,
                        ui::human_size(e.size),
                        theme::mono(11.0),
                        p().text_faint,
                    );
                }
                if resp.double_clicked() {
                    if e.dir {
                        open_dir = Some(f.dir.join(&e.name));
                    } else {
                        chosen = Some(f.dir.join(&e.name));
                    }
                } else if resp.clicked() {
                    f.selected = Some(e.name.clone());
                    if f.save && !e.dir {
                        f.name = e.name.clone();
                    }
                }
            }
        });
    if let Some(d) = open_dir {
        f.go(d);
    }
    chosen
}

/// Options, the file name box (saving), Cancel and Open / Save.
fn footer(ui: &mut Ui, f: &mut FilePick, close: &mut bool) -> Option<PathBuf> {
    let mut chosen = None;
    if f.save {
        ui.horizontal(|ui| {
            ui.label(RichText::new("File name").color(p().text_weak));
            ui.add(egui::TextEdit::singleline(&mut f.name).desired_width(ui.available_width()));
        });
        let target = f.dir.join(f.name.trim());
        if !f.name.trim().is_empty() && target.is_file() {
            ui.label(RichText::new("A file with this name is already there. Saving replaces it.").color(p().warn));
        }
    }
    ui.horizontal(|ui| {
        if !f.exts.is_empty() {
            ui.checkbox(&mut f.all_files, "Show all files");
        }
        ui.checkbox(&mut f.hidden, "Show hidden files");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let label = if f.save { "Save" } else { "Open" };
            if ui::accent_button(ui, label, 90.0).clicked() {
                chosen = confirm(f);
            }
            if ui::button(ui, "Cancel").clicked() {
                *close = true;
            }
        });
    });
    chosen
}

/// The Open / Save button: the selected file, or step into the selected folder.
fn confirm(f: &mut FilePick) -> Option<PathBuf> {
    if f.save {
        let name = f.name.trim();
        if name.is_empty() || name.contains(['/', '\\']) {
            f.error = Some("Enter a file name.".into());
            return None;
        }
        return Some(f.dir.join(name));
    }
    let sel = f.selected.clone()?;
    let path = f.dir.join(&sel);
    if path.is_dir() {
        f.go(path);
        None
    } else {
        Some(path)
    }
}

// ---------- imports and exports ----------

/// Import a file into the current workspace (the server reads Postman, OpenAPI, cURL...).
fn import(st: &mut State, path: &Path) {
    let Some(wid) = st.workspace_id.clone() else { return };
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => return st.error(format!("Couldn't read {}: {e}", path.display())),
    };
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    st.net.call::<Value>(
        Method::Post,
        &format!("/workspaces/{wid}/import"),
        Some(json!({ "text": text })),
        move |st, res| match res {
            Ok(v) => {
                let what = v.get("format").and_then(|x| x.as_str()).unwrap_or("file");
                st.toast(format!("Imported {name} ({what})"));
                st.load_snapshot(false);
            }
            Err(e) => st.error(format!("{name}: {}", e.msg)),
        },
    );
}

/// Export a collection or environment (Postman v2.1 JSON) to `path`.
fn export(st: &mut State, kind: &str, id: &str, path: PathBuf) {
    let what = if kind == "env" { "environments" } else { "collections" };
    st.net
        .call::<Value>(Method::Get, &format!("/{what}/{id}/export"), None, move |st, res| match res {
            Ok(v) => match std::fs::write(&path, serde_json::to_string_pretty(&v).unwrap_or_default()) {
                Ok(()) => st.toast(format!("Exported to {}", path.display())),
                Err(e) => st.error(format!("Couldn't save the file: {e}")),
            },
            Err(e) => st.error(e.msg),
        });
}

/// The file name an export gets by default.
pub fn export_name(kind: &str, name: &str) -> String {
    let safe = name.replace(|c: char| !c.is_alphanumeric() && c != '-' && c != '_', "_");
    let tail = if kind == "env" {
        "postman_environment"
    } else {
        "postman_collection"
    };
    format!("{safe}.{tail}.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensions_filter_files() {
        let exts = vec!["csv".to_string(), "json".to_string()];
        assert!(matches_ext("data.CSV", &exts));
        assert!(matches_ext("a.json", &exts));
        assert!(!matches_ext("a.jsonl", &exts));
        assert!(!matches_ext("csv", &exts));
        assert!(matches_ext("anything", &[]));
    }

    #[test]
    fn folders_come_first_by_name() {
        let mut v = vec![
            Entry {
                name: "b.txt".into(),
                dir: false,
                size: 1,
            },
            Entry {
                name: "Zed".into(),
                dir: true,
                size: 0,
            },
            Entry {
                name: "a.txt".into(),
                dir: false,
                size: 1,
            },
            Entry {
                name: "alpha".into(),
                dir: true,
                size: 0,
            },
        ];
        sort_entries(&mut v);
        let names: Vec<&str> = v.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["alpha", "Zed", "a.txt", "b.txt"]);
    }

    #[test]
    fn export_names_are_safe() {
        assert_eq!(export_name("env", "My env/1"), "My_env_1.postman_environment.json");
        assert_eq!(export_name("collection", "Pets"), "Pets.postman_collection.json");
    }

    #[test]
    fn lists_a_real_folder() {
        let dir = std::env::temp_dir().join(format!("apiferry-pick-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(dir.join("sub"));
        let _ = std::fs::write(dir.join("x.csv"), "a\n1\n");
        let list = list_dir(&dir).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(list.len(), 2);
        assert!(list[0].dir && list[0].name == "sub");
        assert_eq!(list[1].size, 4);
    }
}
