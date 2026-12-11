//! A collection's team dialogs (ports of crates/web/src/collab.rs, specsync.rs and tools.rs):
//! a version compared with now (and restore), fork, fork status with pull and merge, the
//! merge summary, the read-only share link, the mock server, the monitor and per-person roles.
use super::{accent_if, copy_line, danger_button, frame, hint, loaded, section, side::diff_view, Act, Job};
use crate::state::State;
use crate::team::{self, Dialog, ForkDlg, ForkStatusDlg, LinkDlg, Load, MergeDlg, MonitorDlg, RolesDlg, Then, VersionDlg};
use crate::theme::{self, p};
use crate::ui;
use apiferry_core::ItemData;
use eframe::egui::{self, RichText, Ui};

/// Close and the main action at the bottom right. True when the action was clicked.
fn foot(ui: &mut Ui, label: &str, on: bool, close: &mut bool) -> bool {
    let mut go = false;
    ui.add_space(10.0);
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        go = accent_if(ui, on, label);
        if ui::button(ui, "Close").clicked() {
            *close = true;
        }
    });
    go
}

fn collection_name(st: &State, id: &str) -> Option<String> {
    st.collection(id).map(|c| c.name.clone())
}

fn missing(ui: &mut Ui) {
    hint(ui, "This collection isn't in the open workspace any more.");
}

// ---------------------------------------------------------------------------------------------
// a version

/// A version compared with the current state, and Restore.
pub fn version(ctx: &egui::Context, st: &State, d: &mut VersionDlg, todo: &mut Vec<Job>) -> bool {
    let title = match d.ver.ready() {
        Some(v) => format!(
            "{}: {} by {}, {}",
            v.name,
            team::verb(&v.action),
            v.by,
            team::ago(v.at, team::now_s())
        ),
        None => "Version".into(),
    };
    let mut close = false;
    let closed = frame(ctx, "version", &title, 720.0, false, |ui| {
        if loaded(ui, &d.ver) {
            if let Some(v) = d.ver.ready() {
                if v.action == "delete" {
                    let n = v.data.get("items").and_then(|i| i.as_array()).map(|a| a.len()).unwrap_or(0);
                    let what = match v.kind.as_str() {
                        "collection" => format!("The collection \"{}\" with {n} requests and folders.", v.name),
                        "folder" => format!("The folder \"{}\" with {} requests and folders in it.", v.name, n.saturating_sub(1)),
                        "environment" => format!("The environment \"{}\".", v.name),
                        _ => format!("The request \"{}\".", v.name),
                    };
                    ui.label(RichText::new(format!("{what} Restore puts it back where it was.")).color(p().text));
                } else {
                    match team::current_text(st, &v.kind, &v.doc_id) {
                        None => hint(ui, "This isn't in the open workspace any more."),
                        Some(now) => {
                            if d.diff.as_ref().is_none_or(|(n, _)| *n != now) {
                                let was = team::version_text(&v.kind, &v.data);
                                let lines = team::diff(&was, &now);
                                d.diff = Some((now, lines));
                            }
                            let lines = d.diff.as_ref().map(|x| x.1.as_slice()).unwrap_or_default();
                            if lines.iter().all(|l| l.0 == team::Line::Same) {
                                hint(ui, "This version is the same as the current one.");
                            } else {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("-  this version").font(theme::mono(12.0)).color(p().err));
                                    ui.label(RichText::new("+  now").font(theme::mono(12.0)).color(p().ok));
                                    hint(ui, "Restore brings back the - lines.");
                                });
                                ui.add_space(4.0);
                                diff_view(ui, lines);
                            }
                        }
                    }
                }
            }
        }
        let can = st.can_edit() && !d.busy && d.ver.ready().is_some();
        let label = if d.ver.ready().is_some_and(|v| v.action == "delete") {
            "Restore"
        } else {
            "Restore this version"
        };
        if foot(ui, label, can, &mut close) {
            let id = d.id;
            todo.push(Box::new(move |st| team::restore(st, id)));
        }
    });
    closed || close
}

// ---------------------------------------------------------------------------------------------
// fork and merge

/// "Create a fork": a name and the workspace it goes to.
pub fn fork(ctx: &egui::Context, st: &State, d: &mut ForkDlg, todo: &mut Vec<Job>) -> bool {
    let spaces = super::editable_workspaces(st);
    let mut close = false;
    let closed = frame(ctx, "fork", "Create a fork", 460.0, false, |ui| {
        if st.collection(&d.collection).is_none() {
            return missing(ui);
        }
        hint(
            ui,
            "A copy you can change on your own. Later, Merge sends your changes back to the original, and Pull brings in what changed there. You see a summary before anything is written.",
        );
        ui.add_space(8.0);
        ui.label(RichText::new("Name").color(p().text_weak).small());
        ui.add(egui::TextEdit::singleline(&mut d.name).desired_width(f32::INFINITY));
        ui.add_space(6.0);
        ui.label(RichText::new("Workspace").color(p().text_weak).small());
        let shown = d
            .workspace
            .as_ref()
            .and_then(|w| spaces.iter().find(|x| &x.0 == w))
            .map(|x| x.1.clone())
            .unwrap_or_else(|| "Pick a workspace".into());
        egui::ComboBox::from_id_salt("fork-ws")
            .selected_text(shown)
            .width(420.0)
            .show_ui(ui, |ui| {
                for (id, name) in &spaces {
                    if ui.selectable_label(d.workspace.as_ref() == Some(id), name).clicked() {
                        d.workspace = Some(id.clone());
                    }
                }
            });
        if foot(ui, "Fork collection", !d.busy && d.workspace.is_some(), &mut close) {
            todo.push(Box::new(team::fork));
        }
    });
    closed || close
}

/// Where a fork came from, with Pull and Merge.
pub fn fork_status(ctx: &egui::Context, st: &State, d: &mut ForkStatusDlg, todo: &mut Vec<Job>) -> bool {
    let name = collection_name(st, &d.collection).unwrap_or_default();
    frame(ctx, "fork-status", &format!("Fork: {name}"), 460.0, false, |ui| {
        if !loaded(ui, &d.info) {
            return;
        }
        let Some(f) = d.info.ready() else { return };
        let id = d.collection.clone();
        if !f.fork {
            hint(
                ui,
                "This collection isn't a fork. Create a fork to change a copy on your own and merge it back later.",
            );
            if f.forks > 0 {
                hint(ui, &format!("{} forks were made from it.", f.forks));
            }
            ui.add_space(8.0);
            if ui::button(ui, "Create a fork").clicked() {
                todo.push(Box::new(move |st| super::run(st, Act::Fork(id))));
            }
            return;
        }
        let from = match (&f.source_name, f.source_gone) {
            (_, true) => "The collection it was forked from has been deleted.".to_string(),
            (Some(n), _) => format!("Forked from \"{n}\"."),
            (None, _) => "Forked from a collection in a workspace you can't open.".into(),
        };
        ui.label(RichText::new(from).color(p().text));
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            let ok = !f.source_gone;
            for (pull, label, tip) in [
                (true, "Pull changes", "Bring the source's changes into this fork"),
                (false, "Merge changes", "Send this fork's changes to the source"),
            ] {
                if ui
                    .add_enabled(ok, egui::Button::new(label).min_size(egui::vec2(0.0, 28.0)))
                    .on_hover_text(tip)
                    .clicked()
                {
                    let id = id.clone();
                    todo.push(Box::new(move |st| {
                        team::open(
                            st,
                            Dialog::Merge(MergeDlg {
                                collection: id,
                                pull,
                                plan: Load::Loading,
                                busy: false,
                            }),
                        )
                    }));
                }
            }
        });
    })
}

/// What a merge or pull would change, then the write.
pub fn merge(ctx: &egui::Context, _st: &State, d: &mut MergeDlg, todo: &mut Vec<Job>) -> bool {
    let title = if d.pull {
        "Pull changes from the source"
    } else {
        "Merge changes into the source"
    };
    let mut close = false;
    let closed = frame(ctx, "merge", title, 520.0, false, |ui| {
        let mut empty = true;
        if loaded(ui, &d.plan) {
            if let Some(plan) = d.plan.ready() {
                empty = plan.is_empty();
                if empty {
                    hint(ui, "Nothing to do: both are the same.");
                } else {
                    hint(
                        ui,
                        if d.pull {
                            "These changes from the source will be written into this fork:"
                        } else {
                            "These changes from this fork will be written into the source:"
                        },
                    );
                    names(ui, "Changed", &plan.changed, p().warn);
                    names(ui, "Added", &plan.added, p().ok);
                    names(ui, "Removed", &plan.removed, p().err);
                    if plan.settings {
                        ui.label("The collection's description, authorization, variables or scripts change too.");
                    }
                    ui.add_space(6.0);
                    hint(
                        ui,
                        "Each request keeps its earlier version in its Changelog, so you can undo this request by request.",
                    );
                }
            }
        }
        let label = if d.pull { "Pull changes" } else { "Merge changes" };
        if foot(ui, label, !d.busy && !empty, &mut close) {
            todo.push(Box::new(team::merge));
        }
    });
    closed || close
}

fn names(ui: &mut Ui, title: &str, list: &[String], color: egui::Color32) {
    if list.is_empty() {
        return;
    }
    section(ui, &format!("{title} ({})", list.len()));
    for n in list.iter().take(200) {
        ui.label(RichText::new(format!("  {n}")).color(color));
    }
    if list.len() > 200 {
        hint(ui, &format!("and {} more", list.len() - 200));
    }
}

// ---------------------------------------------------------------------------------------------
// share link and mock server

/// A read-only link to a collection's documentation, for anyone (no sign-in), and export.
pub fn share(ctx: &egui::Context, st: &State, d: &mut LinkDlg, todo: &mut Vec<Job>) -> bool {
    let name = collection_name(st, &d.collection).unwrap_or_default();
    let can = st.can_edit();
    frame(ctx, "share", &format!("Share \"{name}\""), 520.0, false, |ui| {
        if st.collection(&d.collection).is_none() {
            return missing(ui);
        }
        section(ui, "Read-only link");
        hint(
            ui,
            "Anyone with the link sees this collection's documentation without signing in, and can download it. Auth values, secret-looking headers and variable values are hidden; everything else in the requests (URLs, bodies, examples) is visible. It stays up to date as the collection changes.",
        );
        ui.add_space(6.0);
        if loaded(ui, &d.token) {
            match d.token.ready().cloned().flatten() {
                Some(t) => {
                    let url = team::link(st, "share", &t);
                    if copy_line(ui, &url) {
                        todo.push(Box::new(|st| st.toast("Link copied")));
                    }
                    ui.horizontal(|ui| {
                        if ui::button(ui, "Open in the browser").clicked() {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(&url));
                        }
                        if can && danger_button(ui, "Revoke link").clicked() {
                            let id = d.collection.clone();
                            todo.push(Box::new(move |st| {
                                st.team.ask(
                                    "Revoke the link?",
                                    "Anyone who has it can no longer open this collection's documentation.",
                                    "Revoke",
                                    Then::RevokeShare(id),
                                )
                            }));
                        }
                    });
                }
                None => {
                    ui.label(RichText::new("Not shared.").color(p().text_weak));
                    if can {
                        ui.add_space(4.0);
                        if accent_if(ui, !d.busy, "Create link") {
                            let id = d.collection.clone();
                            todo.push(Box::new(move |st| team::link_call(st, &id, true, true)));
                        }
                    }
                }
            }
        }
        if !can {
            hint(ui, "Editors of this workspace can make or revoke the link.");
        }
        section(ui, "Export");
        hint(
            ui,
            "Save the collection as a file (collection v2.1 JSON) to share it any other way.",
        );
        if ui::button(ui, "Export as a file").clicked() {
            let (id, n) = (d.collection.clone(), name.clone());
            todo.push(Box::new(move |st| st.export("collection", &id, &n)));
        }
    })
}

/// A mock server: answers the collection's requests with their saved examples.
pub fn mock(ctx: &egui::Context, st: &State, d: &mut LinkDlg, todo: &mut Vec<Job>) -> bool {
    let Some(col) = st.collection(&d.collection) else {
        return frame(ctx, "mock", "Mock server", 520.0, false, missing);
    };
    let can = st.can_edit();
    let examples: usize = st
        .items
        .iter()
        .filter(|i| i.collection_id == col.id)
        .map(|i| match &i.data {
            ItemData::Request(r) => r.examples.len(),
            ItemData::Folder(_) => 0,
        })
        .sum();
    let has_base = col.variables.iter().any(|v| v.key == "baseUrl");
    let name = col.name.clone();
    frame(ctx, "mock", &format!("Mock \"{name}\""), 520.0, false, |ui| {
        hint(
            ui,
            "A mock server answers each request of this collection with its saved example (the method and path must match; :id and {{variables}} in the path match anything). Send the x-mock-response-name or x-mock-response-code header to pick an example. Anyone who can reach this server can call the mock, without signing in.",
        );
        if examples == 0 {
            ui.label(
                RichText::new("This collection has no saved examples yet. Send a request and save the response as an example.")
                    .color(p().warn)
                    .small(),
            );
        }
        ui.add_space(6.0);
        if !loaded(ui, &d.token) {
            return;
        }
        match d.token.ready().cloned().flatten() {
            Some(t) => {
                let url = team::link(st, "mock", &t);
                if copy_line(ui, &url) {
                    todo.push(Box::new(|st| st.toast("Mock URL copied")));
                }
                if team::is_local(st) {
                    hint(ui, "It runs inside Apiferry on this computer: it answers while the app is open.");
                }
                ui.add_space(4.0);
                let tail = if has_base {
                    "."
                } else {
                    ", and start the request URLs with {{baseUrl}}."
                };
                hint(
                    ui,
                    &format!("To call it from your requests, set baseUrl to the mock URL in an environment{tail}"),
                );
                ui.horizontal(|ui| {
                    if can && ui::button(ui, "Create an environment for it").clicked() {
                        let (n, u) = (format!("{name} (mock)"), url.clone());
                        todo.push(Box::new(move |st| team::mock_env(st, n, u)));
                    }
                    if can && danger_button(ui, "Delete mock server").clicked() {
                        let id = d.collection.clone();
                        todo.push(Box::new(move |st| {
                            st.team.ask(
                                "Delete the mock server?",
                                "Its address stops answering. You can make a new one (with a new address) later.",
                                "Delete",
                                Then::DeleteMock(id),
                            )
                        }));
                    }
                });
            }
            None => {
                ui.label(RichText::new("No mock server yet.").color(p().text_weak));
                if can {
                    ui.add_space(4.0);
                    if accent_if(ui, !d.busy, "Create mock server") {
                        let id = d.collection.clone();
                        todo.push(Box::new(move |st| team::link_call(st, &id, false, true)));
                    }
                } else {
                    hint(ui, "Editors of this workspace can make one.");
                }
            }
        }
    })
}

// ---------------------------------------------------------------------------------------------
// monitor

/// A collection's monitor: schedule, environment, run now, pause, delete, last result.
pub fn monitor(ctx: &egui::Context, st: &State, d: &mut MonitorDlg, todo: &mut Vec<Job>) -> bool {
    let name = collection_name(st, &d.collection).unwrap_or_default();
    let can = st.can_edit();
    frame(ctx, "monitor", &format!("Monitor \"{name}\""), 600.0, false, |ui| {
        if st.collection(&d.collection).is_none() {
            return missing(ui);
        }
        hint(
            ui,
            "The server runs this collection on a schedule with the environment you choose, and keeps the last result: catch a broken API before your users do.",
        );
        if !loaded(ui, &d.mon) {
            return;
        }
        ui.add_space(6.0);
        egui::Grid::new("monitor-form").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
            ui.label("Run");
            ui.add_enabled_ui(can, |ui| {
                egui::ComboBox::from_id_salt("monitor-every")
                    .selected_text(team::every_label(d.every))
                    .width(220.0)
                    .show_ui(ui, |ui| {
                        for (m, label) in team::EVERY {
                            ui.selectable_value(&mut d.every, m, label);
                        }
                    });
            });
            ui.end_row();
            ui.label("Environment");
            let shown = st.env(&d.env).map(|e| e.name.clone()).unwrap_or_else(|| "No environment".into());
            ui.add_enabled_ui(can, |ui| {
                egui::ComboBox::from_id_salt("monitor-env")
                    .selected_text(shown)
                    .width(220.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut d.env, String::new(), "No environment");
                        for e in &st.envs {
                            ui.selectable_value(&mut d.env, e.id.clone(), &e.name);
                        }
                    });
            });
            ui.end_row();
        });
        let mon = d.mon.ready().cloned().flatten();
        let on = mon.as_ref().is_some_and(|m| m.enabled);
        if can {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let label = if on { "Save" } else { "Start monitoring" };
                if accent_if(ui, !d.busy, label) {
                    todo.push(Box::new(|st| team::monitor_call(st, "put", true)));
                }
                if mon.is_some() {
                    if super::button_if(ui, !d.busy, if d.busy { "Running…" } else { "Run now" }) {
                        todo.push(Box::new(|st| team::monitor_call(st, "run", true)));
                    }
                    if super::button_if(ui, !d.busy, if on { "Pause" } else { "Resume" }) {
                        todo.push(Box::new(move |st| team::monitor_call(st, "put", !on)));
                    }
                    if danger_button(ui, "Delete").clicked() {
                        let id = d.collection.clone();
                        todo.push(Box::new(move |st| {
                            st.team.ask(
                                "Delete the monitor?",
                                "The schedule and the last result are removed.",
                                "Delete",
                                Then::DeleteMonitor(id),
                            )
                        }));
                    }
                }
            });
        } else {
            hint(ui, "Editors of this workspace can set up the monitor.");
        }
        let Some(m) = mon else { return };
        let label = if m.last_run == 0 {
            "Not run yet".to_string()
        } else {
            let res = if m.last_ok { "passed" } else { "failed" };
            format!("Last run {}: {res}", team::ago(m.last_run, team::now_s()))
        };
        section(ui, &label);
        if !m.enabled {
            hint(ui, "Paused: it runs only when you press Run now.");
        }
        let text = m.report_text();
        if !text.is_empty() {
            egui::ScrollArea::both()
                .id_salt("monitor-report")
                .max_height(260.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(RichText::new(text).font(theme::mono(11.5)).color(if m.last_ok {
                            p().text_weak
                        } else {
                            p().text
                        }))
                        .extend(),
                    );
                });
        }
    })
}

// ---------------------------------------------------------------------------------------------
// roles on one collection

/// Give one person Editor or Viewer on this collection, over their workspace role.
pub fn roles(ctx: &egui::Context, st: &State, d: &mut RolesDlg, todo: &mut Vec<Job>) -> bool {
    let name = collection_name(st, &d.collection).unwrap_or_default();
    let manage = team::my_ws_role(st).is_some_and(|r| r.can_manage());
    frame(ctx, "roles", &format!("Roles on \"{name}\""), 600.0, false, |ui| {
        if st.collection(&d.collection).is_none() {
            return missing(ui);
        }
        hint(
            ui,
            "Someone can have a different role on this collection than in the workspace: make a viewer an editor here, or keep an editor from changing it. Workspace admins and owners can always edit.",
        );
        if !manage {
            hint(ui, "Only workspace admins can change these.");
        }
        ui.add_space(6.0);
        if !loaded(ui, &d.members) {
            return;
        }
        egui::Grid::new("col-roles")
            .num_columns(3)
            .striped(true)
            .spacing([16.0, 6.0])
            .show(ui, |ui| {
                for h in ["Person", "Workspace role", "On this collection"] {
                    ui.label(RichText::new(h).color(p().text_faint).small());
                }
                ui.end_row();
                for m in d.members.ready().map(Vec::as_slice).unwrap_or_default() {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(&m.name).color(p().text));
                        ui.label(RichText::new(&m.email).color(p().text_faint).small());
                    });
                    ui.label(team::role_label(m.role));
                    if m.role.can_manage() {
                        ui.label(RichText::new("Can always edit").color(p().text_faint));
                    } else {
                        let cur = d.own.get(&m.user_id).cloned().unwrap_or_default();
                        let ws = if m.role.can_edit() { "Editor" } else { "Viewer" };
                        let same = format!("Same as workspace ({ws})");
                        let shown = match cur.as_str() {
                            "editor" => "Editor".to_string(),
                            "viewer" => "Viewer".into(),
                            _ => same.clone(),
                        };
                        ui.add_enabled_ui(manage, |ui| {
                            egui::ComboBox::from_id_salt(("col-role", &m.user_id))
                                .selected_text(shown)
                                .width(200.0)
                                .show_ui(ui, |ui| {
                                    for (v, label) in [("", same.as_str()), ("editor", "Editor"), ("viewer", "Viewer")] {
                                        if ui.selectable_label(cur == v, label).clicked() && cur != v {
                                            let (c, u) = (d.collection.clone(), m.user_id.clone());
                                            todo.push(Box::new(move |st| team::set_collection_role(st, &c, &u, v)));
                                        }
                                    }
                                });
                        });
                    }
                    ui.end_row();
                }
            });
    })
}
