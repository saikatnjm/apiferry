//! Trash: what was deleted lately in the open workspace (collections, folders, requests and
//! environments), newest first, each with Restore. Built on the server's activity feed: a
//! delete is in the Trash while nothing newer happened to that document. Works the same on
//! "This computer" (its built-in server keeps the same history).
use crate::net::Method;
use crate::state::State;
use crate::team::{self, Load};
use crate::theme::{self, p};
use crate::ui;
use apiferry_core::Version;
use eframe::egui::{self, vec2, RichText, Sense, Ui};
use serde_json::Value;

#[derive(Default)]
pub struct Trash {
    pub open: bool,
    /// The workspace the list belongs to.
    pub ws: String,
    /// The activity feed, newest first.
    pub load: Load<Vec<Version>>,
    pub more: bool,
    pub busy: bool,
    /// A page is being fetched (blocks a second "Look further back").
    pub loading: bool,
    /// Counts fetches, so an old reply can't overwrite a newer one.
    pub gen: u64,
}

/// Open the window and load the feed.
pub fn open(st: &mut State) {
    st.trash.open = true;
    st.trash.ws = st.workspace_id.clone().unwrap_or_default();
    st.trash.load = Load::Loading;
    st.trash.busy = false;
    fetch(st, None);
}

fn fetch(st: &mut State, before: Option<i64>) {
    let ws = st.trash.ws.clone();
    if ws.is_empty() {
        st.trash.load = Load::Ready(vec![]);
        return;
    }
    st.trash.gen += 1;
    st.trash.loading = true;
    let gen = st.trash.gen;
    let q = before.map(|b| format!("?before={b}")).unwrap_or_default();
    st.net
        .call::<Vec<Version>>(Method::Get, &format!("/workspaces/{ws}/activity{q}"), None, move |st, res| {
            if st.trash.ws != ws || st.trash.gen != gen {
                return;
            }
            st.trash.loading = false;
            if let Ok(v) = &res {
                st.trash.more = v.len() == 50;
            }
            match (before, res) {
                (Some(_), Ok(more)) => {
                    if let Some(l) = st.trash.load.ready_mut() {
                        l.extend(more);
                    }
                }
                (Some(_), Err(e)) => st.error(e.msg),
                (None, res) => st.trash.load = Load::from(res),
            }
        });
}

fn restore(st: &mut State, id: i64) {
    st.trash.busy = true;
    st.net
        .call::<Value>(Method::Post, &format!("/versions/{id}/restore"), None, move |st, res| {
            st.trash.busy = false;
            match res {
                Ok(_) => {
                    st.toast("Restored");
                    st.trash.load = Load::Loading;
                    fetch(st, None);
                }
                Err(e) => st.error(e.msg),
            }
        });
}

/// The deletions nothing newer has followed (a restore or a later edit takes it out).
pub fn deleted(feed: &[Version]) -> Vec<&Version> {
    let mut seen = std::collections::HashSet::new();
    feed.iter()
        .filter(|v| seen.insert(v.doc_id.as_str()) && v.action == "delete")
        .collect()
}

pub fn show(ctx: &egui::Context, st: &mut State) {
    if !st.trash.open {
        return;
    }
    let mut act: Option<Result<i64, i64>> = None; // Ok(restore id), Err(load more before id)
    let close = super::team::frame(ctx, "trash", "Trash", 560.0, false, |ui| body(ui, st, &mut act));
    match act {
        Some(Ok(id)) => restore(st, id),
        Some(Err(id)) if !st.trash.loading => fetch(st, Some(id)),
        Some(Err(_)) => {}
        None => {}
    }
    if close {
        st.trash.open = false;
    }
}

fn body(ui: &mut Ui, st: &State, act: &mut Option<Result<i64, i64>>) {
    super::team::hint(
        ui,
        "Collections, folders, requests and environments deleted from this workspace. Restore puts one back where it was.",
    );
    ui.add_space(8.0);
    let t = &st.trash;
    let feed = match &t.load {
        Load::Loading => return void(ui, "Loading..."),
        Load::Failed(e) => return void(ui, e),
        Load::Ready(f) => f,
    };
    let list = deleted(feed);
    if list.is_empty() {
        void(ui, "Nothing deleted lately.");
    }
    let can = st.can_edit() && !t.busy;
    let now = team::now_s();
    for v in list {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            let icon = match v.kind.as_str() {
                "collection" => "collection",
                "folder" => "folder",
                "environment" => "env",
                _ => "http",
            };
            ui::icon_at(ui, icon, r, p().err);
            ui.vertical(|ui| {
                ui.label(RichText::new(&v.name).color(p().text));
                ui.label(
                    RichText::new(format!("{} deleted by {}, {}", v.kind, v.by, team::ago(v.at, now)))
                        .font(theme::body(11.0))
                        .color(p().text_faint),
                );
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add_enabled(can, egui::Button::new("Restore")).clicked() {
                    *act = Some(Ok(v.id));
                }
            });
        });
        ui.separator();
    }
    if t.more {
        if let Some(last) = feed.last() {
            if t.loading {
                void(ui, "Loading...");
            } else if ui::link(ui, "Look further back").clicked() {
                *act = Some(Err(last.id));
            }
        }
    }
}

fn void(ui: &mut Ui, text: &str) {
    ui.add_space(8.0);
    ui.label(RichText::new(text).color(p().text_weak));
}

#[cfg(test)]
mod tests {
    use super::*;
    fn v(id: i64, doc: &str, action: &str) -> Version {
        Version {
            id,
            doc_id: doc.into(),
            action: action.into(),
            ..Default::default()
        }
    }
    #[test]
    fn only_unrestored_deletes_are_in_the_trash() {
        let feed = vec![
            v(5, "a", "restore"),
            v(4, "b", "delete"),
            v(3, "a", "delete"),
            v(2, "c", "update"),
            v(1, "c", "create"),
        ];
        let ids: Vec<i64> = deleted(&feed).iter().map(|x| x.id).collect();
        assert_eq!(ids, vec![4]);
    }
}
