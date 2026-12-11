//! The gRPC screen, as in Postman: the server URL with a TLS switch and Invoke; the method
//! picker (from server reflection or the pasted .proto); Message (JSON, with "Use example
//! message"), Metadata, Service definition and Settings; below, the status, time and each
//! message sent and received (streams appear as they arrive), the response metadata and trailers.
use super::{TitleAct, UrlAct};
use crate::proto::{grpc as g, Kind, Session};
use crate::state::{State, Tab};
use crate::theme::{self, p};
use crate::ui;
use crate::widgets::{self, CodeEditor, KvTable, Lang, TabItem, VarState};
use apiferry_core::Body;
use eframe::egui::{self, RichText, Ui};

#[derive(Default)]
struct Acts {
    title: TitleAct,
    url: UrlAct,
    reload: bool,
    example: bool,
}

/// Draw the screen for tab `key`.
pub fn show(ui: &mut Ui, st: &mut State, key: u64) {
    g::load_methods(st, key, true); // reads the service once per URL and definition
    let Some(t) = st.tab(key) else { return };
    let vars = st.vars_for(t.item_id.as_deref());
    let names = vars.names();
    let crumbs = t.item_id.as_deref().map(|id| st.path_of(id)).unwrap_or_default();
    let focus_url = std::mem::take(&mut st.focus_url);
    let lookup = super::var_state(&vars);
    let status = st.proto.status(key);
    let mut acts = Acts::default();
    let rect = ui.max_rect();
    let split_id = egui::Id::unique("proto-split");
    let mut frac = ui.data_mut(|d| *d.get_temp_mut_or(split_id, 0.45f32));
    let (top, bottom, _) = super::split(ui, rect, &mut frac, egui::Id::unique(("proto-split-handle", key)));
    ui.data_mut(|d| d.insert_temp(split_id, frac));
    let Some(t) = st.tabs.iter_mut().find(|t| t.key == key) else {
        return;
    };
    let s = st.proto.entry(key);
    let mut up = ui.new_child(egui::UiBuilder::new().max_rect(top).id_salt(("grpc-top", key)));
    up.set_clip_rect(top.expand(2.0));
    acts.title = super::title_row(&mut up, t, &crumbs, "gRPC");
    up.add_space(6.0);
    if focus_url {
        up.memory_mut(|m| m.request_focus(egui::Id::unique(("proto-url", key))));
    }
    acts.url = super::url_row(&mut up, t, Kind::Grpc, status, &vars, tls_switch);
    up.add_space(6.0);
    method_row(&mut up, t, s, &mut acts);
    up.add_space(4.0);
    sections(&mut up, t, s, &lookup, &names);
    let mut down = ui.new_child(egui::UiBuilder::new().max_rect(bottom).id_salt(("grpc-bottom", key)));
    down.set_clip_rect(bottom);
    response(&mut down, s, key);
    super::title_actions(st, key, acts.title);
    if acts.reload {
        g::reload_methods(st, key);
    }
    if acts.example {
        use_example(st, key);
    }
    if acts.url.primary {
        super::primary(st, key);
    }
}

/// The TLS switch inside the URL box (rewrites grpc:// and grpcs://).
fn tls_switch(ui: &mut Ui, t: &mut Tab) {
    let mut on = g::target(&t.draft.url).map(|x| x.tls).unwrap_or(false);
    let r = ui
        .checkbox(&mut on, RichText::new("TLS").color(p().text_weak).small())
        .on_hover_text("Use a secure connection (grpcs://)");
    if r.changed() {
        t.draft.url = g::with_tls(&t.draft.url, on);
        t.edited();
    }
    ui.add_space(8.0);
}

fn method_row(ui: &mut Ui, t: &mut Tab, s: &mut Session, acts: &mut Acts) {
    let key = t.key;
    let gs = &s.grpc;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Method").color(p().text_weak));
        let cur = t.draft.settings.grpc_method.clone();
        let shown = if cur.is_empty() {
            if gs.loading {
                "Reading the service…".to_string()
            } else {
                "Select a method".to_string()
            }
        } else {
            cur.clone()
        };
        egui::ComboBox::from_id_salt(("grpc-method", key))
            .selected_text(RichText::new(shown).font(theme::mono(12.5)))
            .width(380.0)
            .height(360.0)
            .show_ui(ui, |ui| {
                let Some(svc) = &gs.service else {
                    ui.label(
                        RichText::new("No methods yet: enter the server URL, or paste a .proto under Service definition.")
                            .color(p().text_faint),
                    );
                    return;
                };
                for m in &svc.methods {
                    let text = RichText::new(format!("{}   ({})", m.name, m.shape())).font(theme::mono(12.5));
                    if ui.selectable_label(cur == m.name, text).clicked() && cur != m.name {
                        t.draft.settings.grpc_method = m.name.clone();
                        t.edited();
                    }
                }
            });
        if ui::icon_button(ui, "refresh", "Read the service again").clicked() {
            acts.reload = true;
        }
        let info = gs.service.as_ref().and_then(|svc| svc.methods.iter().find(|m| m.name == cur));
        if let Some(m) = info {
            ui.label(RichText::new(m.shape()).color(p().accent2).small());
        }
        if ui::link(ui, "Use example message")
            .on_hover_text("Fill the message with every field")
            .clicked()
        {
            acts.example = true;
        }
    });
    if let Some(e) = &gs.load_error {
        ui.label(RichText::new(e).color(p().err).small());
    }
}

fn use_example(st: &mut State, key: u64) {
    let Some(method) = st.tab(key).map(|t| t.draft.settings.grpc_method.clone()) else {
        return;
    };
    let ex = st.proto.entry(key).grpc.service.as_ref().and_then(|s| s.example(&method));
    let Some(ex) = ex else {
        return st.error("Choose a method first (the service must be read).");
    };
    if let Some(t) = st.tab_mut(key) {
        t.draft.body = Body::Raw {
            text: ex,
            lang: "json".into(),
        };
        t.edited();
    }
}

fn sections(ui: &mut Ui, t: &mut Tab, s: &mut Session, lookup: &dyn Fn(&str) -> VarState, names: &[String]) {
    let key = t.key;
    let d = &t.draft;
    let items = [
        TabItem::new("Message"),
        TabItem::new("Metadata").count(d.headers.iter().filter(|h| h.enabled && !h.key.is_empty()).count()),
        TabItem::new("Service definition").dot(!d.settings.grpc_proto.trim().is_empty()),
        TabItem::new("Settings"),
    ];
    let mut sel = s.view.section.min(items.len() - 1);
    widgets::sub_tabs(ui, &mut sel, &items);
    s.view.section = sel;
    ui.add_space(6.0);
    let mut changed = false;
    match sel {
        0 => {
            if !matches!(t.draft.body, Body::Raw { .. }) {
                t.draft.body = Body::Raw {
                    text: "{}".into(),
                    lang: "json".into(),
                };
            }
            if let Body::Raw { text, .. } = &mut t.draft.body {
                changed |= CodeEditor::new(("grpc-msg", key), text)
                    .lang(Lang::Json)
                    .vars(lookup)
                    .var_names(names)
                    .hint("The message as JSON. For client streaming, a JSON array: one message per element.")
                    .show(ui)
                    .changed();
            }
        }
        1 => {
            egui::ScrollArea::vertical()
                .id_salt(("grpc-md", key))
                .auto_shrink(false)
                .show(ui, |ui| {
                    changed |= KvTable::new(("grpc-metadata", key), &mut t.draft.headers)
                        .vars(lookup)
                        .var_names(names)
                        .placeholder_key("authorization")
                        .show(ui)
                        .changed();
                    ui.label(RichText::new("Sent with the call, like headers.").color(p().text_faint).small());
                });
        }
        2 => {
            ui.label(
                RichText::new("Paste the service's .proto file (and the files it imports, below it). Leave empty to ask the server (server reflection).")
                    .color(p().text_weak)
                    .small(),
            );
            changed |= CodeEditor::new(("grpc-proto", key), &mut t.draft.settings.grpc_proto)
                .lang(Lang::Text)
                .hint("syntax = \"proto3\";")
                .show(ui)
                .changed();
        }
        _ => {
            egui::Grid::new(("grpc-settings", key))
                .num_columns(2)
                .spacing([24.0, 10.0])
                .show(ui, |ui| {
                    ui.label(RichText::new("Deadline").color(p().text_weak));
                    let mut ms = t.draft.settings.timeout_ms.unwrap_or(0);
                    if ui
                        .add(egui::DragValue::new(&mut ms).range(0..=3_600_000).suffix(" ms").speed(100))
                        .on_hover_text("0: 30 s for single calls, none for streams")
                        .changed()
                    {
                        t.draft.settings.timeout_ms = (ms > 0).then_some(ms);
                        changed = true;
                    }
                    ui.end_row();
                    changed |= super::ssl_setting(ui, key, &mut t.draft.settings.ssl_verify);
                });
            ui.add_space(8.0);
            ui.label(
                RichText::new("JSON follows the protobuf JSON mapping: 64-bit numbers as strings, enums by name, bytes as base64.")
                    .color(p().text_faint)
                    .small(),
            );
        }
    }
    if changed {
        t.edited();
    }
}

fn response(ui: &mut Ui, s: &mut Session, key: u64) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("Response").color(p().text).strong());
        super::status_line(ui, s.status, Kind::Grpc);
        if let Some(d) = &s.grpc.done {
            let color = if d.status == 0 { p().ok } else { p().err };
            widgets::status_pill(ui, if d.status == 0 { 200 } else { 500 }, &d.status_text());
            ui.label(RichText::new(format!("{} ms", d.time_ms)).color(p().text_weak).small());
            if !d.message.is_empty() {
                ui.label(RichText::new(&d.message).color(color).small());
            }
        }
        ui.add_space(12.0);
        super::pane_tabs(ui, &mut s.view.pane, &["Messages", "Metadata", "Trailers"]);
    });
    ui.add_space(4.0);
    match s.view.pane {
        1 | 2 => {
            let pairs = match (&s.grpc.done, s.view.pane) {
                (Some(d), 1) => d.headers.clone(),
                (Some(d), _) => d.trailers.clone(),
                _ => vec![],
            };
            if pairs.is_empty() {
                ui.label(RichText::new("Nothing yet.").color(p().text_faint));
            } else {
                egui::ScrollArea::vertical()
                    .id_salt(("grpc-pairs", key))
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        super::header_grid(ui, ("grpc-pairs-grid", key), &pairs);
                    });
            }
        }
        _ => super::message_log(ui, s, key, "Invoke a method: what is sent and every answer appear here."),
    }
}
