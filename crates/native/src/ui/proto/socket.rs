//! The WebSocket, Socket.IO, MQTT and Server-Sent Events screen, as in Postman: the URL and
//! Connect on top, then Message (a composer for text, JSON or hex bytes, with saved messages),
//! Params, Headers, Topics (MQTT) and Settings; below, the live message log with search, a
//! direction filter, the selected message in full, and the connection's details.
use super::{TitleAct, UrlAct};
use crate::proto::{self, Kind, Session, Status};
use crate::state::{State, Tab};
use crate::theme::{self, p};
use crate::ui;
use crate::widgets::{self, CodeEditor, KvTable, Lang, TabItem, VarState};
use apiferry_core::resolve::url_with_params;
use apiferry_core::{Body, Example};
use eframe::egui::{self, RichText, Ui};

/// The sub-tabs of the request half.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sec {
    Message,
    Saved,
    Params,
    Headers,
    Topics,
    Settings,
}

fn sections(kind: Kind) -> &'static [Sec] {
    match kind {
        Kind::Mqtt => &[Sec::Message, Sec::Saved, Sec::Topics, Sec::Settings],
        Kind::Sse => &[Sec::Params, Sec::Headers, Sec::Settings],
        _ => &[Sec::Message, Sec::Saved, Sec::Params, Sec::Headers, Sec::Settings],
    }
}

/// What the person asked for this frame (done after drawing).
#[derive(Default)]
struct Acts {
    title: TitleAct,
    url: UrlAct,
    send: bool,
    /// Send saved message i.
    send_saved: Option<usize>,
    subscribe: Option<(String, bool)>,
}

/// Draw the screen for tab `key`.
pub fn show(ui: &mut Ui, st: &mut State, key: u64, kind: Kind) {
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
    let mut up = ui.new_child(egui::UiBuilder::new().max_rect(top).id_salt(("proto-top", key)));
    up.set_clip_rect(top.expand(2.0));
    acts.title = super::title_row(&mut up, t, &crumbs, kind.label());
    up.add_space(6.0);
    if focus_url {
        up.memory_mut(|m| m.request_focus(egui::Id::unique(("proto-url", key))));
    }
    acts.url = super::url_row(&mut up, t, kind, status, &vars, |_, _| {});
    up.add_space(6.0);
    request_sections(&mut up, t, s, kind, status, &lookup, &names, &mut acts);
    let mut down = ui.new_child(egui::UiBuilder::new().max_rect(bottom).id_salt(("proto-bottom", key)));
    down.set_clip_rect(bottom);
    response(&mut down, s, key, kind);
    super::title_actions(st, key, acts.title);
    if acts.url.primary {
        super::primary(st, key);
    }
    if let Some(i) = acts.send_saved {
        use_saved(st, key, i);
        acts.send = true;
    }
    if acts.send {
        proto::send_message(st, key);
    }
    if let Some((topic, on)) = acts.subscribe {
        proto::subscribe(st, key, topic, on);
    }
}

#[allow(clippy::too_many_arguments)]
fn request_sections(
    ui: &mut Ui,
    t: &mut Tab,
    s: &mut Session,
    kind: Kind,
    status: Status,
    lookup: &dyn Fn(&str) -> VarState,
    names: &[String],
    acts: &mut Acts,
) {
    let list = sections(kind);
    let d = &t.draft;
    let count = |v: &[apiferry_core::KV]| v.iter().filter(|p| p.enabled && !p.key.is_empty()).count();
    let items: Vec<TabItem> = list
        .iter()
        .map(|sec| match sec {
            Sec::Message => TabItem::new("Message"),
            Sec::Saved => TabItem::new("Saved messages").count(d.examples.len()),
            Sec::Params => TabItem::new("Params").count(count(&d.params)),
            Sec::Headers => TabItem::new("Headers").count(count(&d.headers)),
            Sec::Topics => TabItem::new("Topics").count(d.settings.mqtt_subs.lines().filter(|l| !l.trim().is_empty()).count()),
            Sec::Settings => TabItem::new("Settings"),
        })
        .collect();
    let mut sel = s.view.section.min(list.len() - 1);
    widgets::sub_tabs(ui, &mut sel, &items);
    s.view.section = sel;
    ui.add_space(6.0);
    let key = t.key;
    let scroll = |ui: &mut Ui, add: &mut dyn FnMut(&mut Ui)| {
        egui::ScrollArea::vertical()
            .id_salt(("proto-section", key))
            .auto_shrink(false)
            .show(ui, |ui| add(ui));
    };
    match list[sel] {
        Sec::Message => message(ui, t, s, kind, status, lookup, names, acts),
        Sec::Saved => scroll(ui, &mut |ui| saved(ui, t, status, acts)),
        Sec::Params => scroll(ui, &mut |ui| {
            if KvTable::new(("proto-params", key), &mut t.draft.params)
                .vars(lookup)
                .var_names(names)
                .show(ui)
                .changed()
            {
                t.draft.url = url_with_params(&t.draft.url, &t.draft.params);
                t.edited();
            }
        }),
        Sec::Headers => scroll(ui, &mut |ui| {
            if KvTable::new(("proto-headers", key), &mut t.draft.headers)
                .vars(lookup)
                .var_names(names)
                .show(ui)
                .changed()
            {
                t.edited();
            }
            let hint = match kind {
                Kind::Sse => "Sent with the request. The folder's or collection's authorization is used too.",
                _ => "Sent with the connection request. Sec-WebSocket-Protocol sets the subprotocols.",
            };
            ui.label(RichText::new(hint).color(p().text_faint).small());
        }),
        Sec::Topics => scroll(ui, &mut |ui| topics(ui, t, s, status, acts)),
        Sec::Settings => scroll(ui, &mut |ui| settings(ui, t, kind)),
    }
}

const FORMATS: [(&str, &str); 3] = [("text", "Text"), ("json", "JSON"), ("hex", "Binary (hex)")];

#[allow(clippy::too_many_arguments)]
fn message(
    ui: &mut Ui,
    t: &mut Tab,
    s: &mut Session,
    kind: Kind,
    status: Status,
    lookup: &dyn Fn(&str) -> VarState,
    names: &[String],
    acts: &mut Acts,
) {
    let key = t.key;
    if !matches!(t.draft.body, Body::Raw { .. }) {
        t.draft.body = Body::Raw {
            text: String::new(),
            lang: "text".into(),
        };
    }
    let mut changed = false;
    let mut save_now = false;
    ui.horizontal(|ui| {
        let Body::Raw { lang, .. } = &mut t.draft.body else { return };
        let shown = FORMATS.iter().find(|f| f.0 == lang.as_str()).map(|f| f.1).unwrap_or("Text");
        egui::ComboBox::from_id_salt(("proto-format", key))
            .selected_text(shown)
            .width(110.0)
            .show_ui(ui, |ui| {
                for (id, label) in FORMATS {
                    if id == "hex" && kind == Kind::Sio {
                        continue; // Socket.IO events carry text or JSON here
                    }
                    if ui.selectable_label(lang == id, label).clicked() && lang != id {
                        *lang = id.into();
                        changed = true;
                    }
                }
            });
        let st = &mut t.draft.settings;
        match kind {
            Kind::Sio => {
                ui.label(RichText::new("Event").color(p().text_weak));
                changed |= ui
                    .add(
                        egui::TextEdit::singleline(&mut st.sio_event)
                            .hint_text("message")
                            .desired_width(140.0),
                    )
                    .changed();
                changed |= ui
                    .checkbox(&mut st.sio_ack, "Ack")
                    .on_hover_text("Ask the server to acknowledge this event")
                    .changed();
            }
            Kind::Mqtt => {
                ui.label(RichText::new("Topic").color(p().text_weak));
                changed |= ui
                    .add(
                        egui::TextEdit::singleline(&mut st.sio_event)
                            .hint_text("sensors/kitchen")
                            .desired_width(180.0),
                    )
                    .changed();
                changed |= qos_combo(ui, key, &mut st.mqtt_qos);
                changed |= ui
                    .checkbox(&mut st.mqtt_retain, "Retain")
                    .on_hover_text("The broker keeps the last retained message for new subscribers")
                    .changed();
            }
            _ => {}
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let send = if status == Status::Open {
                ui::accent_button(ui, "Send", 76.0)
            } else {
                ui.add_enabled(false, egui::Button::new("Send").min_size(egui::vec2(76.0, 30.0)))
            };
            if send
                .on_hover_text("Send (Ctrl+Enter)")
                .on_disabled_hover_text("Connect first")
                .clicked()
            {
                acts.send = true;
            }
            let b = ui::button(ui, "Save message");
            egui::Popup::menu(&b)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    ui.set_min_width(240.0);
                    ui.label(RichText::new("Save this message to use it again").color(p().text_weak));
                    let r = ui.add(egui::TextEdit::singleline(&mut s.view.save_name).hint_text("Name"));
                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if ui::button(ui, "Save").clicked() || enter {
                        save_now = true;
                        ui.close();
                    }
                });
        });
    });
    if save_now {
        let name = std::mem::take(&mut s.view.save_name);
        save_message(t, name);
        s.view.section = sections(kind).iter().position(|x| *x == Sec::Saved).unwrap_or(0);
    }
    ui.add_space(4.0);
    let Body::Raw { text, lang } = &mut t.draft.body else { return };
    let l = if lang == "json" { Lang::Json } else { Lang::Text };
    let hint = if lang == "hex" {
        "Bytes in hex, for example: de ad be ef"
    } else {
        "Compose a message"
    };
    changed |= CodeEditor::new(("proto-msg", key), text)
        .lang(l)
        .vars(lookup)
        .var_names(names)
        .hint(hint)
        .show(ui)
        .changed();
    if changed {
        t.edited();
    }
}

fn qos_combo(ui: &mut Ui, key: u64, qos: &mut u8) -> bool {
    let mut changed = false;
    egui::ComboBox::from_id_salt(("proto-qos", key))
        .selected_text(format!("QoS {qos}"))
        .width(70.0)
        .show_ui(ui, |ui| {
            for (q, text) in [(0u8, "0: at most once"), (1, "1: at least once"), (2, "2: exactly once")] {
                if ui.selectable_label(*qos == q, text).clicked() && *qos != q {
                    *qos = q;
                    changed = true;
                }
            }
        });
    changed
}

/// Keep the composer as a saved message (with the request, like Postman's saved messages).
fn save_message(t: &mut Tab, name: String) {
    let (text, lang) = match &t.draft.body {
        Body::Raw { text, lang } => (text.clone(), lang.clone()),
        _ => return,
    };
    let name = if name.trim().is_empty() {
        format!("Message {}", t.draft.examples.len() + 1)
    } else {
        name.trim().to_string()
    };
    t.draft.examples.push(Example {
        name,
        status: 0,
        status_text: String::new(),
        headers: vec![("format".into(), lang)],
        body: text,
    });
    t.edited();
}

/// Put saved message `i` in the composer.
fn use_saved(st: &mut State, key: u64, i: usize) {
    if let Some(t) = st.tab_mut(key) {
        load_saved(t, i);
    }
}

fn load_saved(t: &mut Tab, i: usize) {
    let Some(ex) = t.draft.examples.get(i) else { return };
    let lang = ex
        .headers
        .iter()
        .find(|(k, _)| k == "format")
        .map(|(_, v)| v.clone())
        .unwrap_or_else(|| "text".into());
    t.draft.body = Body::Raw {
        text: ex.body.clone(),
        lang,
    };
    t.edited();
}

fn saved(ui: &mut Ui, t: &mut Tab, status: Status, acts: &mut Acts) {
    if t.draft.examples.is_empty() {
        ui.label(RichText::new("No saved messages yet. Write one under Message, then press Save message.").color(p().text_faint));
        return;
    }
    let mut remove = None;
    let mut load = None;
    for (i, ex) in t.draft.examples.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.label(RichText::new(&ex.name).color(p().text).strong());
            let preview: String = ex.body.lines().next().unwrap_or("").chars().take(80).collect();
            ui.label(RichText::new(preview).font(theme::mono(12.0)).color(p().text_weak));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui::icon_button(ui, "trash", "Delete").clicked() {
                    remove = Some(i);
                }
                if ui.add_enabled(status == Status::Open, egui::Button::new("Send")).clicked() {
                    acts.send_saved = Some(i);
                }
                if ui::button(ui, "Use").on_hover_text("Put it in the message editor").clicked() {
                    load = Some(i);
                }
            });
        });
        ui.separator();
    }
    if let Some(i) = load {
        load_saved(t, i);
    }
    if let Some(i) = remove {
        t.draft.examples.remove(i);
        t.edited();
    }
}

fn topics(ui: &mut Ui, t: &mut Tab, s: &mut Session, status: Status, acts: &mut Acts) {
    ui.label(
        RichText::new("Subscribe to these topics when connecting, one per line. + matches one level, # the rest.").color(p().text_weak),
    );
    ui.add_space(4.0);
    if ui
        .add(
            egui::TextEdit::multiline(&mut t.draft.settings.mqtt_subs)
                .hint_text("sensors/+/temperature\nalerts/#")
                .font(theme::mono(12.5))
                .desired_rows(4)
                .desired_width(f32::INFINITY),
        )
        .changed()
    {
        t.edited();
    }
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("While connected").color(p().text_weak));
        ui.add(
            egui::TextEdit::singleline(&mut s.view.topic)
                .hint_text("topic")
                .desired_width(220.0),
        );
        let ok = status == Status::Open && !s.view.topic.trim().is_empty();
        if ui.add_enabled(ok, egui::Button::new("Subscribe")).clicked() {
            acts.subscribe = Some((s.view.topic.trim().to_string(), true));
        }
        if ui.add_enabled(ok, egui::Button::new("Unsubscribe")).clicked() {
            acts.subscribe = Some((s.view.topic.trim().to_string(), false));
        }
    });
}

fn settings(ui: &mut Ui, t: &mut Tab, kind: Kind) {
    let key = t.key;
    let s = &mut t.draft.settings;
    let mut changed = false;
    egui::Grid::new(("proto-settings", key))
        .num_columns(2)
        .spacing([24.0, 10.0])
        .show(ui, |ui| {
            match kind {
                Kind::Sio => {
                    changed |= super::grid_field(ui, "Handshake path", "/socket.io", &mut s.sio_path, false);
                }
                Kind::Mqtt => {
                    changed |= super::grid_field(ui, "Client ID", "apiferry-(random)", &mut s.mqtt_client, false);
                    changed |= super::grid_field(ui, "Username", "", &mut s.mqtt_user, false);
                    changed |= super::grid_field(ui, "Password", "", &mut s.mqtt_pass, true);
                    ui.label(RichText::new("QoS").color(p().text_weak));
                    changed |= qos_combo(ui, key, &mut s.mqtt_qos);
                    ui.end_row();
                }
                _ => {}
            }
            changed |= super::ssl_setting(ui, key, &mut s.ssl_verify);
        });
    let note = match kind {
        Kind::Sio => "The path the Socket.IO server listens on. The URL's path is the namespace. Socket.IO v3 and v4 servers.",
        Kind::Mqtt => {
            "MQTT 3.1.1. Client ID, username and password may use {{variables}}. QoS applies to subscriptions and to what you publish."
        }
        Kind::Sse => "The connection stays open and each event the server sends appears below as it arrives.",
        _ => "The connection is made from this computer.",
    };
    ui.add_space(8.0);
    ui.label(RichText::new(note).color(p().text_faint).small());
    if changed {
        t.edited();
    }
}

/// The lower half: the message log or the connection's details.
fn response(ui: &mut Ui, s: &mut Session, key: u64, kind: Kind) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("Response").color(p().text).strong());
        super::status_line(ui, s.status, kind);
        ui.add_space(12.0);
        super::pane_tabs(ui, &mut s.view.pane, &["Messages", "Connection info"]);
    });
    ui.add_space(4.0);
    if s.view.pane == 1 {
        super::connection_info(ui, s, key, kind);
        return;
    }
    let hint = match kind {
        Kind::Sse => "Connect, and the events the server sends appear here.",
        Kind::Mqtt => "Connect, and messages on your topics appear here.",
        _ => "Messages you send and receive appear here.",
    };
    super::message_log(ui, s, key, hint);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_has_its_sections() {
        assert!(!sections(Kind::Sse).contains(&Sec::Message));
        assert!(sections(Kind::Mqtt).contains(&Sec::Topics) && !sections(Kind::Mqtt).contains(&Sec::Headers));
        assert_eq!(sections(Kind::Ws)[0], Sec::Message);
    }
}
