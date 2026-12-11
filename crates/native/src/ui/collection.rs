//! The overview tab of a collection or folder (click its name in the sidebar), like Postman's:
//! the name, the description (Markdown), and the Authorization, Scripts and (collections)
//! Variables that every request inside uses. Requests set to "Inherit auth from parent" take
//! the nearest folder's or the collection's auth, and these scripts run before and after each
//! request inside, in Postman's order.
//!
//! The tab edits these through the ordinary tab fields: `draft.description`, `draft.auth`,
//! `draft.pre_request_script`, `draft.test_script` and (collections) `env_draft`.
use crate::net::Method;
use crate::state::{State, Tab, TabKind};
use crate::theme::p;
use crate::ui;
use crate::widgets::{self, KvTable, TabItem};
use apiferry_core::{Collection, Event, FolderData, Item, ItemData, RequestData, KV};
use eframe::egui::{self, RichText, Ui};
use serde_json::json;

/// The sub-tabs, in order.
const SECTIONS: [&str; 4] = ["Overview", "Authorization", "Scripts", "Variables"];

/// What the tab shows of its collection or folder: (name, draft, variables, rev, is a collection).
fn source(st: &State, id: &str) -> Option<(String, RequestData, Vec<KV>, i64, bool)> {
    if let Some(c) = st.collection(id) {
        let d = RequestData {
            description: c.description.clone(),
            auth: c.auth.clone(),
            pre_request_script: c.pre_request_script.clone(),
            test_script: c.test_script.clone(),
            ..Default::default()
        };
        return Some((c.name.clone(), d, c.variables.clone(), c.rev, true));
    }
    let it = st.item(id)?;
    let ItemData::Folder(f) = &it.data else { return None };
    let d = RequestData {
        description: f.description.clone(),
        auth: f.auth.clone(),
        pre_request_script: f.pre_request_script.clone(),
        test_script: f.test_script.clone(),
        ..Default::default()
    };
    Some((it.name.clone(), d, vec![], it.rev, false))
}

/// Open (or bring forward) the overview of a collection or folder. `preview`: a preview tab,
/// replaced by the next single click in the sidebar.
pub fn open(st: &mut State, id: &str, preview: bool) {
    let kind = TabKind::Overview(id.to_string());
    if let Some(t) = st.tabs.iter_mut().find(|t| t.kind == kind) {
        if !preview {
            t.preview = false;
        }
        st.active = Some(t.key);
        return;
    }
    let Some((name, draft, vars, rev, _)) = source(st, id) else {
        return;
    };
    let mut tab = st.new_tab(kind, None, name, draft, rev);
    tab.env_draft = vars.clone();
    tab.env_saved = vars;
    tab.preview = preview;
    tab.section = crate::state::ReqSection::Params;
    st.insert_tab(tab, preview);
}

/// Take in a newer saved version when the tab has no unsaved changes; close the tab when its
/// collection or folder is gone. False when the tab was closed.
fn refresh(st: &mut State, key: u64, id: &str) -> bool {
    let Some((name, draft, vars, rev, _)) = source(st, id) else {
        st.close_tab_now(key);
        return false;
    };
    if let Some(t) = st.tab_mut(key) {
        if t.rev != rev && !t.dirty && !t.saving {
            t.draft = draft.clone();
            t.saved = draft;
            t.env_draft = vars.clone();
            t.env_saved = vars;
            t.rev = rev;
        }
        if !t.dirty {
            t.name = name;
        }
    }
    true
}

/// Which sub-tab is open (kept per tab in egui memory).
fn section_id(key: u64) -> egui::Id {
    egui::Id::unique(("overview-section", key))
}

/// Draw the overview tab.
pub fn show(ui: &mut Ui, st: &mut State, key: u64) {
    let Some(TabKind::Overview(id)) = st.tab(key).map(|t| t.kind.clone()) else {
        return;
    };
    if !refresh(st, key, &id) {
        return;
    }
    let is_col = st.collection(&id).is_some();
    let can_edit = st.can_edit();
    let crumbs = if is_col { vec![] } else { st.path_of(&id) };
    let (reqs, folders) = counts(st, &id, is_col);
    let inherited = if is_col {
        "none".to_string()
    } else {
        st.inherited_auth(&id).label().to_string()
    };
    let names = st.vars_for(None).names();
    let mut sel: usize = ui.data(|d| d.get_temp(section_id(key))).unwrap_or(0);
    let mut act = Act::None;
    let Some(t) = st.tab_mut(key) else { return };
    title_row(ui, t, &crumbs, is_col, can_edit, &mut act);
    ui.add_space(6.0);
    let n_vars = t.env_draft.iter().filter(|v| v.enabled && !v.key.is_empty()).count();
    let items = [
        TabItem::new("Overview"),
        TabItem::new("Authorization").dot(!matches!(t.draft.auth, apiferry_core::Auth::Inherit | apiferry_core::Auth::None)),
        TabItem::new("Scripts").dot(!t.draft.pre_request_script.trim().is_empty() || !t.draft.test_script.trim().is_empty()),
        TabItem::new("Variables").count(n_vars),
    ];
    let shown = if is_col { &items[..] } else { &items[..3] };
    sel = sel.min(shown.len() - 1);
    widgets::sub_tabs(ui, &mut sel, shown);
    ui.data_mut(|d| d.insert_temp(section_id(key), sel));
    ui.add_space(6.0);
    let scroll = |ui: &mut Ui, add: &mut dyn FnMut(&mut Ui)| {
        egui::ScrollArea::vertical()
            .id_salt(("overview", key, sel))
            .auto_shrink(false)
            .show(ui, |ui| add(ui));
    };
    match SECTIONS[sel] {
        "Overview" => scroll(ui, &mut |ui| overview(ui, t, reqs, folders, is_col, can_edit, &mut act)),
        "Authorization" => scroll(ui, &mut |ui| {
            hint(
                ui,
                if is_col {
                    "Requests in this collection set to \"Inherit auth from parent\" use this."
                } else {
                    "Requests in this folder set to \"Inherit auth from parent\" use this."
                },
            );
            ui::request::auth(ui, t, &inherited);
        }),
        "Scripts" => {
            hint(
                ui,
                if is_col {
                    "These run before and after every request in this collection, before the folders' and the request's own."
                } else {
                    "These run before and after every request in this folder, after the collection's scripts."
                },
            );
            ui::request::scripts(ui, t, &names);
        }
        _ => scroll(ui, &mut |ui| {
            hint(
                ui,
                "Variables every request in this collection can use as {{name}}. An environment's value wins over these.",
            );
            if KvTable::new(("col-vars", key), &mut t.env_draft)
                .secrets(true)
                .read_only(!can_edit)
                .placeholder_key("Variable")
                .placeholder_value("Value")
                .show(ui)
                .changed()
            {
                t.edited();
            }
        }),
    }
    crate::oauth::pump(ui.ctx(), st, key);
    match act {
        Act::None => {}
        Act::Save => st.save(key, false),
        Act::Run => {
            let (col, folder) = run_target(st, &id, is_col);
            crate::runner::open(st, &col, folder.as_deref());
        }
        Act::AddRequest => {
            let (col, folder) = run_target(st, &id, is_col);
            st.add_item(&col, folder, false);
        }
        Act::Rename(name) => {
            let kind = if is_col { "collection" } else { "item" };
            st.rename(kind, id, name);
        }
    }
}

/// The collection, and the folder (for a folder's overview).
fn run_target(st: &State, id: &str, is_col: bool) -> (String, Option<String>) {
    if is_col {
        (id.to_string(), None)
    } else {
        (
            st.item(id).map(|i| i.collection_id.clone()).unwrap_or_default(),
            Some(id.to_string()),
        )
    }
}

/// (requests, folders) inside a collection or folder.
fn counts(st: &State, id: &str, is_col: bool) -> (usize, usize) {
    let (mut reqs, mut folders) = (0, 0);
    let mut stack = vec![if is_col { format!("c:{id}") } else { id.to_string() }];
    while let Some(k) = stack.pop() {
        for &i in st.children.get(&k).map(|v| v.as_slice()).unwrap_or(&[]) {
            let it = &st.items[i];
            if it.data.is_folder() {
                folders += 1;
                stack.push(it.id.clone());
            } else {
                reqs += 1;
            }
        }
    }
    (reqs, folders)
}

enum Act {
    None,
    Save,
    Run,
    AddRequest,
    Rename(String),
}

fn hint(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).color(p().text_faint).small());
    ui.add_space(6.0);
}

fn title_row(ui: &mut Ui, t: &mut Tab, crumbs: &[String], is_col: bool, can_edit: bool, act: &mut Act) {
    let name_id = egui::Id::unique(("overview-name", t.key));
    ui.horizontal(|ui| {
        ui.set_min_height(30.0);
        let icon = if is_col { "collection" } else { "folder" };
        let r = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover()).0;
        ui::icon_at(ui, icon, r, p().accent);
        for c in crumbs {
            ui.label(RichText::new(c).color(p().text_weak));
            ui.label(RichText::new("/").color(p().text_faint));
        }
        let mut editing: Option<String> = ui.data(|d| d.get_temp(name_id));
        match editing.as_mut() {
            Some(name) => {
                let r = ui.add(egui::TextEdit::singleline(name).desired_width(260.0));
                r.request_focus();
                if r.lost_focus() {
                    if ui.input(|i| !i.key_pressed(egui::Key::Escape)) && name.trim() != t.name && !name.trim().is_empty() {
                        *act = Act::Rename(name.trim().to_string());
                    }
                    editing = None;
                }
            }
            None => {
                let r = ui.add(egui::Label::new(RichText::new(&t.name).strong().size(15.0).color(p().text)).sense(egui::Sense::click()));
                if can_edit && r.on_hover_text("Double click to rename").double_clicked() {
                    editing = Some(t.name.clone());
                }
            }
        }
        match editing {
            Some(n) => {
                ui.data_mut(|d| d.insert_temp(name_id, n));
            }
            None => ui.data_mut(|d| d.remove::<String>(name_id)),
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if can_edit {
                let label = if t.saving { "Saving..." } else { "Save" };
                if ui::button(ui, label).on_hover_text("Save (Ctrl+S)").clicked() {
                    *act = Act::Save;
                }
            }
            if ui::button(ui, if is_col { "Run collection" } else { "Run folder" }).clicked() {
                *act = Act::Run;
            }
        });
    });
}

fn overview(ui: &mut Ui, t: &mut Tab, reqs: usize, folders: usize, is_col: bool, can_edit: bool, act: &mut Act) {
    let what = if is_col { "collection" } else { "folder" };
    ui.label(
        RichText::new(format!("{reqs} requests, {folders} folders"))
            .color(p().text_faint)
            .small(),
    );
    ui.add_space(8.0);
    let id = egui::Id::unique(("overview-desc-edit", t.key));
    let mut editing = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Description").strong().color(p().text));
        if can_edit && ui::link(ui, if editing { "Done" } else { "Edit" }).clicked() {
            editing = !editing;
        }
    });
    ui.add_space(4.0);
    if editing {
        let r = ui.add(
            egui::TextEdit::multiline(&mut t.draft.description)
                .hint_text(format!("Describe this {what}: what it is for, how to sign in, links. Markdown works: # headings, - lists, **bold**, `code`, [links](https://...)."))
                .desired_rows(12)
                .desired_width(f32::INFINITY),
        );
        if r.changed() {
            t.edited();
        }
    } else if t.draft.description.trim().is_empty() {
        ui.label(
            RichText::new(format!(
                "This {what} has no description yet.{}",
                if can_edit { " Click Edit to add one." } else { "" }
            ))
            .color(p().text_faint),
        );
    } else {
        egui::Frame::new().inner_margin(egui::Margin::symmetric(2, 4)).show(ui, |ui| {
            ui.set_max_width(760.0);
            ui::markdown::show(ui, &t.draft.description);
        });
    }
    ui.data_mut(|d| d.insert_temp(id, editing));
    ui.add_space(14.0);
    if can_edit && ui::button(ui, "Add a request").clicked() {
        *act = Act::AddRequest;
    }
    ui.add_space(6.0);
    ui.label(
        RichText::new("Changes here apply to every request inside once saved (Ctrl+S).")
            .color(p().text_faint)
            .small(),
    );
}

/// Save the overview tab: the collection's or the folder's description, auth, scripts and
/// variables.
pub fn save(st: &mut State, key: u64) {
    let Some(t) = st.tab(key) else { return };
    let TabKind::Overview(id) = t.kind.clone() else { return };
    if !st.can_edit() {
        return st.error("You can view this workspace but not change it.");
    }
    if t.saving {
        return;
    }
    let d = t.draft.clone();
    let sent = d.clone();
    let vars: Vec<KV> = t.env_draft.iter().filter(|v| !v.is_blank()).cloned().collect();
    let rev = t.rev;
    if let Some(t) = st.tab_mut(key) {
        t.saving = true;
    }
    if st.collection(&id).is_some() {
        let body = json!({
            "description": d.description, "auth": d.auth, "variables": &vars,
            "pre_request_script": d.pre_request_script, "test_script": d.test_script, "base_rev": rev,
        });
        st.net
            .call::<Collection>(Method::Put, &format!("/collections/{id}"), Some(body), move |st, res| match res {
                Ok(c) => {
                    saved(st, key, c.rev, sent, Some((vars, c.variables.clone())));
                    st.apply(Event::CollectionUpserted {
                        workspace_id: String::new(),
                        collection: c,
                    });
                }
                Err(e) => failed(st, key, e.status, e.msg),
            });
    } else {
        let data = ItemData::Folder(FolderData {
            auth: d.auth,
            description: d.description,
            pre_request_script: d.pre_request_script,
            test_script: d.test_script,
        });
        st.net.call::<Item>(
            Method::Put,
            &format!("/items/{id}"),
            Some(json!({ "data": data, "base_rev": rev })),
            move |st, res| match res {
                Ok(it) => {
                    saved(st, key, it.rev, sent, None);
                    st.apply(Event::ItemUpserted {
                        workspace_id: String::new(),
                        item: it,
                    });
                }
                Err(e) => failed(st, key, e.status, e.msg),
            },
        );
    }
}

/// The save went through. `sent`: the draft as sent; `vars`: (as sent, as the server keeps
/// them). Whatever was typed meanwhile stays an unsaved change.
fn saved(st: &mut State, key: u64, rev: i64, sent: RequestData, vars: Option<(Vec<KV>, Vec<KV>)>) {
    if let Some(t) = st.tab_mut(key) {
        t.saving = false;
        t.saved = sent;
        if let Some((sent, kept)) = vars {
            let typed: Vec<KV> = t.env_draft.iter().filter(|v| !v.is_blank()).cloned().collect();
            if typed == sent {
                t.env_draft = kept.clone();
            }
            t.env_saved = kept;
        }
        t.rev = rev;
        t.preview = false;
        t.edited();
    }
    st.toast("Saved");
}

fn failed(st: &mut State, key: u64, status: u16, msg: String) {
    if let Some(t) = st.tab_mut(key) {
        t.saving = false;
    }
    if status == 409 {
        st.error("Someone else saved a newer version. Copy your changes, close the tab and open it again.");
    } else {
        st.error(msg);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_while_a_save_is_on_its_way_stays_unsaved() {
        std::env::set_var(
            "APIFERRY_NATIVE_CONFIG",
            std::env::temp_dir().join(format!("apiferry-native-test-{}", std::process::id())),
        );
        let mut st = State::new(crate::net::Net::default(), vec![]);
        let mut tab = st.new_tab(TabKind::Overview("c".into()), None, "C".into(), RequestData::default(), 1);
        tab.draft.description = "sent".into();
        tab.env_draft = vec![KV::new("a", "1")];
        let key = tab.key;
        st.tabs.push(tab);
        let (sent, sent_vars) = st.tab(key).map(|t| (t.draft.clone(), t.env_draft.clone())).unwrap_or_default();
        // the person keeps typing before the reply comes
        if let Some(t) = st.tab_mut(key) {
            t.draft.description = "sent, and more".into();
            t.env_draft.push(KV::new("b", "2"));
            t.edited();
        }
        saved(&mut st, key, 2, sent, Some((sent_vars.clone(), sent_vars)));
        let t = st.tab(key).map(|t| (t.dirty, t.draft.description.clone(), t.env_draft.len()));
        assert_eq!(t, Some((true, "sent, and more".to_string(), 2)));
    }
}
