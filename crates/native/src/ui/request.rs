//! The request builder (port of crates/web/src/request.rs): breadcrumbs and Save, the method
//! dropdown joined to the URL bar ({{variables}} coloured, ?query synced with Params, a pasted
//! cURL command imported), Send with "Send and Download", and the sub-tabs Params,
//! Authorization, Headers, Body, Scripts and Settings.
use crate::state::{ReqSection, State, Tab, TabKind};
use crate::theme::{self, p};
use crate::ui;
use crate::widgets::{self, CodeEditor, KvTable, Lang, TabItem, VarState};
use apiferry_core::resolve::{params_from_url, url_with_params, Vars};
use apiferry_core::{ApiKeyIn, Auth, Body, FormField, KV};
use eframe::egui::{self, Color32, CornerRadius, RichText, Stroke, Ui, Vec2};

pub const METHODS: [&str; 7] = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];

/// What the person asked for in this frame; done after drawing (the tab is borrowed meanwhile).
#[derive(Default)]
struct Actions {
    send: bool,
    download: bool,
    save: bool,
    save_as: bool,
    take_theirs: bool,
    force_save: bool,
    cookies: bool,
    share_chat: bool,
}

/// The request half of a request tab.
pub fn show(ui: &mut Ui, st: &mut State, key: u64) {
    let Some(t) = st.tab(key) else { return };
    if !matches!(t.kind, TabKind::Request) {
        return;
    }
    let vars = st.vars_for(t.item_id.as_deref());
    let names = vars.names();
    let crumbs = t.item_id.as_deref().map(|id| st.path_of(id)).unwrap_or_default();
    let effective_auth = st.auth_for(t.item_id.as_deref(), &apiferry_core::RequestData::default()).label();
    // GraphQL body: the schema explorer's state, kept with the tab (see proto::graphql)
    let graphql = matches!(t.draft.body, Body::GraphQl { .. });
    let focus_url = std::mem::take(&mut st.focus_url);
    let mut act = Actions::default();
    ui::private::prepare(ui, st);
    if graphql {
        crate::proto::graphql::ensure_schema(st, key);
    }
    let mut gql = if graphql {
        std::mem::take(&mut st.proto.entry(key).gql)
    } else {
        Default::default()
    };
    let Some(t) = st.tab_mut(key) else { return };
    title_row(ui, t, &crumbs, &mut act);
    if let Some(by) = t.conflict.clone() {
        conflict_banner(ui, &by, &mut act);
    }
    ui.add_space(6.0);
    url_row(ui, t, &vars, focus_url, &mut act);
    ui.add_space(6.0);
    sections(ui, t, &vars, &names, effective_auth, &mut gql, &mut act);
    if graphql {
        crate::proto::graphql::after_draw(st, key, gql);
    }
    crate::oauth::pump(ui.ctx(), st, key);
    if act.send {
        st.send(key, act.download);
    }
    if act.save {
        st.save(key, false);
    }
    if act.force_save {
        st.save(key, true);
    }
    if act.save_as {
        st.ask_save_as(key);
    }
    if act.take_theirs {
        st.take_theirs(key);
    }
    if act.cookies {
        ui::cookies::open(st);
    }
    ui::private::finish(ui, st);
    if act.share_chat {
        if let Some(id) = st.tab(key).and_then(|t| t.item_id.clone()) {
            crate::chat::share_item(st, &id);
        }
    }
}

fn title_row(ui: &mut Ui, t: &mut Tab, crumbs: &[String], act: &mut Actions) {
    ui.horizontal(|ui| {
        ui.set_min_height(30.0);
        // Long names end in … so Save stays in the row (room kept for it and the labels after)
        let keep = if t.item_id.is_none() { 290.0 } else { 200.0 };
        let crumb_w = ((ui.available_width() - keep) * 0.25).clamp(60.0, 200.0);
        for c in crumbs {
            ui::label_max(ui, RichText::new(c).color(p().text_weak), crumb_w);
            ui.label(RichText::new("/").color(p().text_faint));
        }
        ui::label_max(ui, RichText::new(&t.name).color(p().text).strong(), ui.available_width() - keep);
        if t.item_id.is_none() {
            ui.label(RichText::new("not saved yet").color(p().text_faint).small());
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let r = CornerRadius {
                ne: theme::RADIUS,
                se: theme::RADIUS,
                nw: 0,
                sw: 0,
            };
            let more = ui::chevron_button(ui, p().raised, p().text_weak, r, 28.0);
            egui::Popup::menu(&more).show(|ui| {
                if ui::menu_item(ui, "save", "Save As...") {
                    act.save_as = true;
                }
                if t.item_id.is_some() && ui::menu_item(ui, "comment", "Share in chat") {
                    act.share_chat = true;
                }
            });
            let label = if t.saving { "Saving..." } else { "Save" };
            let save = ui.add(
                egui::Button::new(RichText::new(label).color(p().text))
                    .fill(p().raised)
                    .stroke(Stroke::new(1.0, p().border))
                    .corner_radius(CornerRadius {
                        nw: theme::RADIUS,
                        sw: theme::RADIUS,
                        ne: 0,
                        se: 0,
                    })
                    .min_size(Vec2::new(64.0, 28.0)),
            );
            if save.on_hover_text("Save (Ctrl+S)").clicked() {
                act.save = true;
            }
        });
    });
}

fn conflict_banner(ui: &mut Ui, by: &str, act: &mut Actions) {
    egui::Frame::new()
        .fill(theme::alpha(p().warn, 0.14))
        .stroke(Stroke::new(1.0, theme::alpha(p().warn, 0.5)))
        .corner_radius(theme::RADIUS)
        .inner_margin(8)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{by} saved a newer version of this request while you were editing.")).color(p().text));
                if ui::button(ui, "Keep mine").on_hover_text("Save your version over theirs").clicked() {
                    act.force_save = true;
                }
                if ui::button(ui, "Use theirs").on_hover_text("Drop your changes").clicked() {
                    act.take_theirs = true;
                }
            });
        });
}

fn var_state(vars: &Vars) -> impl Fn(&str) -> VarState + '_ {
    move |name: &str| vars.lookup(name).map_or(VarState::Undefined, VarState::Defined)
}

fn url_row(ui: &mut Ui, t: &mut Tab, vars: &Vars, focus: bool, act: &mut Actions) {
    let lookup = var_state(vars);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let h = 34.0;
        let send_w = 108.0;
        let avail = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(avail - send_w - 8.0, h), egui::Sense::hover());
        ui.painter().rect_filled(rect, CornerRadius::same(theme::RADIUS), p().surface);
        ui::outline(ui, rect, p().border);
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        method_dropdown(&mut child, t);
        child
            .painter()
            .vline(child.cursor().min.x, rect.y_range().shrink(6.0), Stroke::new(1.0, p().border));
        child.add_space(8.0);
        let mut url = t.draft.url.clone();
        let font = theme::mono(13.0);
        let plain = p().text;
        let mut layouter =
            |ui: &Ui, text: &dyn egui::TextBuffer, _w: f32| widgets::code::var_line_galley(ui, text.as_str(), Some(&lookup), plain, &font);
        let out = egui::TextEdit::singleline(&mut url)
            .id_salt(("url", t.key))
            .hint_text("Enter URL or paste a cURL command")
            .frame(egui::Frame::NONE)
            .desired_width(rect.width() - 110.0)
            .layouter(&mut layouter)
            .show(&mut child);
        let edit = out.response.clone();
        widgets::code::var_hover(&child, &out, &url, &lookup);
        if focus {
            edit.request_focus();
        }
        if edit.changed() {
            set_url(t, url);
        }
        // a single-line box gives up focus on Enter, so it has just lost it
        if (edit.has_focus() || edit.lost_focus()) && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.command) {
            act.send = true;
        }
        ui.add_space(8.0);
        send_button(ui, t, act);
    });
}

/// The URL changed: fill Params from its query, or import a pasted cURL command.
fn set_url(t: &mut Tab, url: String) {
    if apiferry_core::import::curl::looks_like_curl(&url) {
        if let Ok(r) = apiferry_core::import::import_text(&url, None) {
            if let Some(apiferry_core::ItemData::Request(req)) = r
                .collections
                .into_iter()
                .next()
                .and_then(|c| c.items.into_iter().next())
                .map(|i| i.data)
            {
                let keep_scripts = (t.draft.pre_request_script.clone(), t.draft.test_script.clone());
                t.draft = req;
                (t.draft.pre_request_script, t.draft.test_script) = keep_scripts;
                t.edited();
                return;
            }
        }
    }
    t.draft.params = params_from_url(&url, &t.draft.params);
    t.draft.url = url;
    t.edited();
}

fn method_dropdown(ui: &mut Ui, t: &mut Tab) {
    let m = t.draft.method.clone();
    let text = RichText::new(&m).font(theme::mono(13.0)).strong().color(theme::method_color(&m));
    egui::ComboBox::from_id_salt(("method", t.key))
        .selected_text(text)
        .width(96.0)
        .show_ui(ui, |ui| {
            for opt in METHODS {
                if ui
                    .selectable_label(m == opt, RichText::new(opt).font(theme::mono(13.0)).color(theme::method_color(opt)))
                    .clicked()
                    && m != opt
                {
                    t.draft.method = opt.to_string();
                    t.edited();
                }
            }
        });
}

fn send_button(ui: &mut Ui, t: &Tab, act: &mut Actions) {
    let label = if t.sending { "Sending" } else { "Send" };
    let send = ui::accent_button(ui, label, 76.0).on_hover_text("Send (Ctrl+Enter)");
    if send.clicked() && !t.sending {
        act.send = true;
    }
    ui.add_space(2.0);
    let more = ui::chevron_button(ui, p().accent2, p().on_accent, CornerRadius::same(theme::RADIUS), 30.0);
    egui::Popup::menu(&more).show(|ui| {
        if ui::menu_item(ui, "download", "Send and Download") {
            act.send = true;
            act.download = true;
        }
    });
}

const SECTIONS: [ReqSection; 7] = [
    ReqSection::Params,
    ReqSection::Auth,
    ReqSection::Headers,
    ReqSection::Body,
    ReqSection::Scripts,
    ReqSection::Capture,
    ReqSection::Settings,
];

fn sections(
    ui: &mut Ui,
    t: &mut Tab,
    vars: &Vars,
    names: &[String],
    inherited: &str,
    gql: &mut crate::proto::graphql::GqlState,
    act: &mut Actions,
) {
    let d = &t.draft;
    let count = |v: &[KV]| v.iter().filter(|p| p.enabled && !p.key.is_empty()).count();
    let items = [
        TabItem::new("Params").count(count(&d.params)),
        TabItem::new("Authorization").dot(!matches!(d.auth, Auth::Inherit | Auth::None)),
        TabItem::new("Headers").count(count(&d.headers)),
        TabItem::new(if matches!(d.body, Body::GraphQl { .. }) { "Query" } else { "Body" }).dot(d.body != Body::None),
        TabItem::new("Scripts").dot(!d.pre_request_script.trim().is_empty() || !d.test_script.trim().is_empty()),
        TabItem::new("Save values").count(d.captures.iter().filter(|c| c.enabled && !c.var.trim().is_empty()).count()),
        TabItem::new("Settings").dot(!d.settings.is_default()),
    ];
    let mut sel = SECTIONS.iter().position(|s| *s == t.section).unwrap_or(0);
    let row = widgets::sub_tabs(ui, &mut sel, &items);
    if row.changed() {
        t.section = SECTIONS[sel];
    }
    // "Cookies" at the right end of the row, under Send (as in Postman)
    let link = egui::Rect::from_min_max(
        egui::pos2(ui.max_rect().max.x - 64.0, row.rect.min.y),
        egui::pos2(ui.max_rect().max.x, row.rect.max.y),
    );
    let r = ui.put(
        link,
        egui::Button::new(RichText::new("Cookies").color(p().accent).small()).frame(false),
    );
    if r.on_hover_text("Manage the cookies kept for each domain")
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
    {
        act.cookies = true;
    }
    ui.add_space(6.0);
    let lookup = var_state(vars);
    let key = t.key;
    let scroll = |ui: &mut Ui, add: &mut dyn FnMut(&mut Ui)| {
        egui::ScrollArea::vertical()
            .id_salt(("section", key))
            .auto_shrink(false)
            .show(ui, |ui| add(ui));
    };
    match t.section {
        ReqSection::Params => scroll(ui, &mut |ui| {
            ui.label(RichText::new("Query Params").color(p().text_weak).small());
            ui::private::note(ui, t);
            let hint = ui::private::row_hint(t, ui);
            let mut locks = std::mem::take(&mut t.draft.settings.private.params);
            let changed = KvTable::new(("params", key), &mut t.draft.params)
                .vars(&lookup)
                .var_names(names)
                .device_locks(&mut locks, false, hint)
                .show(ui)
                .changed();
            t.draft.settings.private.params = locks;
            if changed {
                t.draft.url = url_with_params(&t.draft.url, &t.draft.params);
                ui::private::touched(ui, t);
            }
        }),
        ReqSection::Auth => scroll(ui, &mut |ui| {
            ui::private::part(ui, t, ui::private::Part::Auth);
            auth(ui, t, inherited)
        }),
        ReqSection::Headers => scroll(ui, &mut |ui| {
            ui::private::note(ui, t);
            let hint = ui::private::row_hint(t, ui);
            let mut locks = std::mem::take(&mut t.draft.settings.private.headers);
            let changed = KvTable::new(("headers", key), &mut t.draft.headers)
                .vars(&lookup)
                .var_names(names)
                .device_locks(&mut locks, true, hint)
                .show(ui)
                .changed();
            t.draft.settings.private.headers = locks;
            if changed {
                ui::private::touched(ui, t);
            }
        }),
        ReqSection::Body => {
            ui::private::part(ui, t, ui::private::Part::Body);
            body(ui, t, &lookup, names, gql)
        }
        ReqSection::Scripts => scripts(ui, t, names),
        ReqSection::Capture => scroll(ui, &mut |ui| capture(ui, t)),
        ReqSection::Settings => scroll(ui, &mut |ui| settings(ui, t)),
    }
}

/// "Save values": copy parts of the response into variables after each send, with no script
/// (e.g. a sign-in's token into {{TOKEN}}). A table of variable / where from, and a guide.
fn capture(ui: &mut Ui, t: &mut Tab) {
    let guide = egui::Id::unique("capture-guide");
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("After each send, save parts of the response into variables. No script needed.")
                .color(p().text_weak)
                .small(),
        );
        if ui::link(ui, "How it works").clicked() {
            ui.ctx().data_mut(|d| d.insert_temp(guide, true));
        }
    });
    ui.add_space(4.0);
    let mut rows: Vec<KV> = t
        .draft
        .captures
        .iter()
        .map(|c| KV {
            key: c.var.clone(),
            value: c.from.clone(),
            enabled: c.enabled,
            ..Default::default()
        })
        .collect();
    let changed = KvTable::new(("captures", t.key), &mut rows)
        .placeholder_key("Variable")
        .placeholder_value("From the response (e.g. body.access)")
        .show(ui)
        .changed();
    if changed {
        t.draft.captures = rows
            .into_iter()
            .map(|k| apiferry_core::Capture {
                var: k.key.trim().trim_matches(['{', '}']).to_string(),
                from: k.value,
                enabled: k.enabled,
            })
            .collect();
    }
    let mut open = ui.ctx().data(|d| d.get_temp::<bool>(guide)).unwrap_or(false);
    if open {
        capture_guide(ui.ctx(), &mut open);
        ui.ctx().data_mut(|d| d.insert_temp(guide, open));
    }
}

/// The "How it works" page for saving response values.
fn capture_guide(ctx: &egui::Context, open: &mut bool) {
    let h = |ui: &mut Ui, s: &str| {
        ui.add_space(8.0);
        ui.label(RichText::new(s).strong());
    };
    let t = |ui: &mut Ui, s: &str| {
        ui.label(RichText::new(s).color(p().text_weak));
    };
    let code = |ui: &mut Ui, a: &str, b: &str| {
        ui.horizontal(|ui| {
            ui.add_sized([150.0, 18.0], egui::Label::new(RichText::new(a).monospace()));
            ui.label(RichText::new(b).color(p().text_weak).small());
        });
    };
    egui::Window::new("Saving response values")
        .open(open)
        .collapsible(false)
        .resizable(true)
        .default_width(520.0)
        .show(ctx, |ui| {
            egui::ScrollArea::vertical().max_height(480.0).show(ui, |ui| {
                h(ui, "Why");
                t(ui, "A sign-in answers with a token, and your other requests need it. Instead of copying it by hand after every sign-in, save it into a variable once, and every request that uses {{TOKEN}} gets the new one.");
                h(ui, "How");
                t(ui, "1. Open the sign-in request and go to the Save values tab.");
                t(ui, "2. Variable: a name, such as TOKEN.");
                t(ui, "3. From the response: where the value is, such as body.access for a reply like {\"access\": \"eyJ...\"}.");
                t(ui, "4. Send the request. The value is saved, and the response's Test Results tab lists what was saved.");
                t(ui, "5. Use it anywhere: in Authorization pick Bearer Token and type {{TOKEN}}, or in a header such as Authorization: Bearer {{TOKEN}}.");
                h(ui, "Where the value can come from");
                code(ui, "body.access", "a field of a JSON reply");
                code(ui, "body.data.user.id", "a field inside other fields");
                code(ui, "body.items[0].id", "the first item of a list");
                code(ui, "header.X-Token", "a response header");
                code(ui, "status", "the status code, such as 200");
                code(ui, "body", "the whole reply");
                h(ui, "Where it is saved");
                t(ui, "Into the selected environment, as your current value: on this device only, so a teammate's sign-in never replaces yours. With no environment selected, it goes into the collection's variables, which the team shares. Hover {{TOKEN}} in any request to see it.");
                h(ui, "Postman scripts still work");
                t(ui, "A Tests script like pm.environment.set(\"TOKEN\", pm.response.json().access) does the same thing. Save values is the same without code.");
            });
        });
}

const AUTHS: [&str; 8] = [
    "Inherit auth from parent",
    "No Auth",
    "Bearer Token",
    "Basic Auth",
    "API Key",
    "Digest Auth",
    "OAuth 2.0",
    "AWS Signature",
];

fn new_auth(label: &str) -> Auth {
    match label {
        "No Auth" => Auth::None,
        "Bearer Token" => Auth::Bearer { token: String::new() },
        "Basic Auth" => Auth::Basic {
            username: String::new(),
            password: String::new(),
        },
        "API Key" => Auth::ApiKey {
            key: String::new(),
            value: String::new(),
            location: ApiKeyIn::Header,
        },
        "Digest Auth" => Auth::Digest {
            username: String::new(),
            password: String::new(),
        },
        "OAuth 2.0" => Auth::OAuth2 {
            grant: "client_credentials".into(),
            token_url: String::new(),
            client_id: String::new(),
            client_secret: String::new(),
            scope: String::new(),
            username: String::new(),
            password: String::new(),
            client_auth: "header".into(),
            header_prefix: String::new(),
            access_token: String::new(),
        },
        "AWS Signature" => Auth::AwsV4 {
            access_key: String::new(),
            secret_key: String::new(),
            session_token: String::new(),
            region: String::new(),
            service: String::new(),
        },
        _ => Auth::Inherit,
    }
}

fn field(ui: &mut Ui, label: &str, value: &mut String, secret: bool) -> bool {
    ui.label(RichText::new(label).color(p().text_weak));
    let r = if secret {
        ui::secret_edit(ui, label, value, 360.0, "", Some(theme::mono(12.5)))
    } else {
        ui.add(egui::TextEdit::singleline(value).desired_width(360.0).font(theme::mono(12.5)))
    };
    ui.end_row();
    r.changed()
}

pub(crate) fn auth(ui: &mut Ui, t: &mut Tab, inherited: &str) {
    let cur = t.draft.auth.label();
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Auth Type").color(p().text_weak));
        egui::ComboBox::from_id_salt(("auth", t.key))
            .selected_text(cur)
            .width(220.0)
            .show_ui(ui, |ui| {
                for a in AUTHS {
                    if ui.selectable_label(cur == a, a).clicked() && cur != a {
                        t.draft.auth = new_auth(a);
                        changed = true;
                    }
                }
            });
    });
    ui.add_space(8.0);
    egui::Grid::new(("auth-grid", t.key))
        .num_columns(2)
        .spacing([16.0, 8.0])
        .show(ui, |ui| match &mut t.draft.auth {
            Auth::Inherit => {
                ui.label(
                    RichText::new(format!("This request uses the auth of its folder or collection: {inherited}.")).color(p().text_weak),
                );
                ui.end_row();
            }
            Auth::None => {
                ui.label(RichText::new("This request does not use any authorization.").color(p().text_weak));
                ui.end_row();
            }
            Auth::Bearer { token } => changed |= field(ui, "Token", token, false),
            Auth::Basic { username, password } | Auth::Digest { username, password } => {
                changed |= field(ui, "Username", username, false);
                changed |= field(ui, "Password", password, true);
            }
            Auth::ApiKey { key, value, location } => {
                changed |= field(ui, "Key", key, false);
                changed |= field(ui, "Value", value, false);
                ui.label(RichText::new("Add to").color(p().text_weak));
                ui.horizontal(|ui| {
                    changed |= ui.radio_value(location, ApiKeyIn::Header, "Header").changed();
                    changed |= ui.radio_value(location, ApiKeyIn::Query, "Query Params").changed();
                });
                ui.end_row();
            }
            Auth::OAuth2 { .. } => {} // below, in its own layout
            Auth::AwsV4 {
                access_key,
                secret_key,
                session_token,
                region,
                service,
            } => {
                changed |= field(ui, "Access Key", access_key, false);
                changed |= field(ui, "Secret Key", secret_key, true);
                changed |= field(ui, "Session Token", session_token, false);
                changed |= field(ui, "Region", region, false);
                changed |= field(ui, "Service Name", service, false);
            }
            Auth::Other { kind, .. } => {
                ui.label(RichText::new(format!("\"{kind}\" auth is kept as it is, but this app can't send it yet.")).color(p().text_weak));
                ui.end_row();
            }
        });
    if matches!(t.draft.auth, Auth::OAuth2 { .. }) {
        let owner = crate::oauth::owner_of(t);
        changed |= crate::oauth::editor(ui, t.key, &owner, &mut t.draft.auth);
    }
    if changed {
        t.edited();
    }
}

const BODY_MODES: [(&str, &str); 6] = [
    ("none", "none"),
    ("formdata", "form-data"),
    ("urlencoded", "x-www-form-urlencoded"),
    ("raw", "raw"),
    ("binary", "binary"),
    ("graphql", "GraphQL"),
];
const RAW_LANGS: [(&str, &str, Lang); 5] = [
    ("json", "JSON", Lang::Json),
    ("text", "Text", Lang::Text),
    ("javascript", "JavaScript", Lang::Js),
    ("html", "HTML", Lang::Html),
    ("xml", "XML", Lang::Xml),
];

/// What is wrong with a JSON body ("trailing comma (line 4, column 1)"), or None when it is fine
/// or empty. A `{{variable}}` counts as a value, in quotes or not, and keeps its width, so the
/// line and column still point at the right place.
fn json_problem(text: &str) -> Option<String> {
    if text.trim().is_empty() || text.len() > 2_000_000 {
        return None;
    }
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let Some(len) = rest[start + 2..].find("}}") else { break };
        plain.push_str(&rest[..start]);
        let token = &rest[start..start + 2 + len + 2];
        // "1000…" as wide as the token: a number outside quotes, plain text inside them
        for (i, _) in token.chars().enumerate() {
            plain.push(if i == 0 { '1' } else { '0' });
        }
        rest = &rest[start + 2 + len + 2..];
    }
    plain.push_str(rest);
    let e = serde_json::from_str::<serde_json::Value>(&plain).err()?;
    let what = e.to_string();
    let what = what.split(" at line ").next().unwrap_or(&what).to_string();
    Some(format!("{what} (line {}, column {})", e.line(), e.column()))
}

fn empty_body(mode: &str) -> Body {
    match mode {
        "formdata" => Body::FormData { fields: vec![] },
        "urlencoded" => Body::UrlEncoded { fields: vec![] },
        "raw" => Body::Raw {
            text: String::new(),
            lang: "json".into(),
        },
        "binary" => Body::Binary {
            file_name: String::new(),
            data: String::new(),
        },
        "graphql" => Body::GraphQl {
            query: String::new(),
            variables: String::new(),
        },
        _ => Body::None,
    }
}

fn body(ui: &mut Ui, t: &mut Tab, lookup: &dyn Fn(&str) -> VarState, names: &[String], gql: &mut crate::proto::graphql::GqlState) {
    let mut changed = false;
    let cur = t.draft.body.mode();
    ui.horizontal(|ui| {
        for (mode, label) in BODY_MODES {
            if ui.radio(cur == mode, label).clicked() && cur != mode {
                t.draft.body = empty_body(mode);
                changed = true;
            }
        }
        if let Body::Raw { lang, .. } = &mut t.draft.body {
            let shown = RAW_LANGS.iter().find(|l| l.0 == lang.as_str()).map(|l| l.1).unwrap_or("Text");
            egui::ComboBox::from_id_salt(("rawlang", t.key))
                .selected_text(RichText::new(shown).color(p().accent))
                .width(110.0)
                .show_ui(ui, |ui| {
                    for (id, label, _) in RAW_LANGS {
                        if ui.selectable_label(lang == id, label).clicked() && lang != id {
                            *lang = id.into();
                            changed = true;
                        }
                    }
                });
        }
    });
    ui.add_space(6.0);
    let key = t.key;
    match &mut t.draft.body {
        Body::None => {
            ui.label(RichText::new("This request does not have a body").color(p().text_faint));
        }
        Body::Raw { text, lang } => {
            let l = RAW_LANGS.iter().find(|x| x.0 == lang.as_str()).map(|x| x.2).unwrap_or(Lang::Text);
            if l == Lang::Json {
                // checked once per change of the text (kept with a hash of it), not every frame
                let id = ui.scope_id().with(("json-check", key));
                let h = {
                    use std::hash::{Hash, Hasher};
                    let mut x = std::collections::hash_map::DefaultHasher::new();
                    text.hash(&mut x);
                    x.finish()
                };
                let problem = match ui.data(|d| d.get_temp::<(u64, Option<String>)>(id)) {
                    Some((k, p)) if k == h => p,
                    _ => {
                        let p = json_problem(text);
                        ui.data_mut(|d| d.insert_temp(id, (h, p.clone())));
                        p
                    }
                };
                if let Some(msg) = problem {
                    ui.label(RichText::new(format!("⚠ Not valid JSON: {msg}")).color(p().err).small());
                }
            }
            changed |= CodeEditor::new(("raw", key), text)
                .lang(l)
                .vars(lookup)
                .var_names(names)
                .show(ui)
                .changed();
        }
        Body::UrlEncoded { fields } => {
            changed |= KvTable::new(("urlenc", key), fields)
                .vars(lookup)
                .var_names(names)
                .show(ui)
                .changed();
        }
        Body::FormData { fields } => changed |= form_data(ui, key, fields, lookup, names),
        Body::Binary { file_name, data } => changed |= binary(ui, key, file_name, data),
        Body::GraphQl { query, variables } => {
            changed |= crate::ui::proto::graphql::editor(ui, key, query, variables, gql, lookup, names);
        }
    }
    if changed {
        t.edited();
    }
}

/// form-data: text fields in the key/value table; file fields are kept and listed below it.
fn form_data(ui: &mut Ui, key: u64, fields: &mut Vec<FormField>, lookup: &dyn Fn(&str) -> VarState, names: &[String]) -> bool {
    let mut rows: Vec<KV> = fields
        .iter()
        .filter(|f| f.kind != "file")
        .map(|f| KV {
            key: f.key.clone(),
            value: f.value.clone(),
            enabled: f.enabled,
            ..Default::default()
        })
        .collect();
    let mut changed = false;
    if KvTable::new(("form", key), &mut rows)
        .vars(lookup)
        .var_names(names)
        .description(false)
        .show(ui)
        .changed()
    {
        let files: Vec<FormField> = fields.drain(..).filter(|f| f.kind == "file").collect();
        fields.extend(rows.into_iter().map(|r| FormField {
            key: r.key,
            value: r.value,
            enabled: r.enabled,
            kind: "text".into(),
            data: String::new(),
        }));
        fields.extend(files);
        changed = true;
    }
    let mut remove = None;
    for (i, f) in fields.iter_mut().enumerate().filter(|(_, f)| f.kind == "file") {
        ui.horizontal(|ui| {
            changed |= ui.checkbox(&mut f.enabled, "").changed();
            ui.label(RichText::new(&f.key).font(theme::mono(12.5)));
            ui.label(RichText::new(format!("file: {} ({})", f.value, ui::human_size(f.data.len() as u64 * 3 / 4))).color(p().text_weak));
            if ui::icon_button(ui, "trash", "Remove").clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        fields.remove(i);
        changed = true;
    }
    changed |= add_file_row(ui, key, fields);
    changed
}

/// "Add a file": a field name, then Select File (the file is read now and kept with the request).
fn add_file_row(ui: &mut Ui, key: u64, fields: &mut Vec<FormField>) -> bool {
    use crate::ui::filepick::{self, FilePick, Purpose};
    let id = egui::Id::unique(("form-file", key));
    let (mut name, mut err) = ui.data_mut(|d| d.get_temp::<(String, String)>(id)).unwrap_or_default();
    let mut added = false;
    if let Some(path) = filepick::take(ui.ctx(), id) {
        match read_file(&path.to_string_lossy()) {
            Ok((file_name, data)) => {
                fields.push(FormField {
                    key: name.trim().into(),
                    value: file_name,
                    enabled: true,
                    kind: "file".into(),
                    data,
                });
                name.clear();
                err.clear();
                added = true;
            }
            Err(e) => err = e,
        }
    }
    ui.horizontal(|ui| {
        ui.label(RichText::new("Add a file").color(p().text_weak).small());
        ui.add(egui::TextEdit::singleline(&mut name).hint_text("Key").desired_width(160.0));
        if ui::button(ui, "Select File").clicked() {
            if name.trim().is_empty() {
                err = "Enter the key first.".into();
            } else {
                err.clear();
                filepick::open(ui.ctx(), FilePick::open_file(Purpose::Field(id), "Select a file to send", &[]));
            }
        }
        if !err.is_empty() {
            ui.label(RichText::new(&err).color(p().err));
        }
    });
    ui.data_mut(|d| d.insert_temp(id, (name, err)));
    added
}

/// Largest file kept with a request (it is stored and synced with the request for the team).
const MAX_FILE: u64 = 10 * 1024 * 1024;

/// Read a file as (its name, its bytes in base64).
fn read_file(path: &str) -> Result<(String, String), String> {
    use base64::Engine;
    let path = path.trim();
    let size = std::fs::metadata(path).map_err(|e| format!("Couldn't read the file: {e}"))?.len();
    if size > MAX_FILE {
        return Err(format!(
            "The file is {}; files up to 10 MB can be kept with a request.",
            ui::human_size(size)
        ));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("Couldn't read the file: {e}"))?;
    let name = std::path::Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".into());
    Ok((name, base64::engine::general_purpose::STANDARD.encode(bytes)))
}

/// binary: one file, picked with Select File, sent as the whole body.
fn binary(ui: &mut Ui, key: u64, file_name: &mut String, data: &mut String) -> bool {
    use crate::ui::filepick::{self, FilePick, Purpose};
    let id = egui::Id::unique(("binary-file", key));
    let mut err = ui.data_mut(|d| d.get_temp::<String>(id)).unwrap_or_default();
    let mut changed = false;
    if let Some(path) = filepick::take(ui.ctx(), id) {
        match read_file(&path.to_string_lossy()) {
            Ok((n, d)) => {
                *file_name = n;
                *data = d;
                err.clear();
                changed = true;
            }
            Err(e) => err = e,
        }
    }
    ui.horizontal(|ui| {
        if !file_name.is_empty() {
            ui.label(RichText::new(format!("{} ({})", file_name, ui::human_size(data.len() as u64 * 3 / 4))).color(p().text));
        }
        let label = if file_name.is_empty() { "Select File" } else { "Replace" };
        if ui::button(ui, label).clicked() {
            filepick::open(ui.ctx(), FilePick::open_file(Purpose::Field(id), "Select the file to send", &[]));
        }
        if !err.is_empty() {
            ui.label(RichText::new(&err).color(p().err));
        }
    });
    ui.data_mut(|d| d.insert_temp(id, err));
    changed
}

pub(crate) fn scripts(ui: &mut Ui, t: &mut Tab, names: &[String]) {
    let key = t.key;
    ui.horizontal(|ui| {
        for (post, label) in [(false, "Pre-request"), (true, "Post-response")] {
            let on = t.post_script == post;
            let text = RichText::new(label).color(if on { p().text } else { p().text_weak });
            if ui
                .add(
                    egui::Button::new(text)
                        .fill(if on { p().raised } else { Color32::TRANSPARENT })
                        .stroke(Stroke::NONE),
                )
                .clicked()
            {
                t.post_script = post;
            }
        }
    });
    let (code, hint) = if t.post_script {
        (
            &mut t.draft.test_script,
            "Runs after the response arrives. For example: pm.test(\"Status is 200\", () => pm.response.to.have.status(200));",
        )
    } else {
        (
            &mut t.draft.pre_request_script,
            "Runs before the request is sent. For example: pm.environment.set(\"time\", Date.now());",
        )
    };
    if CodeEditor::new(("script", key, t.post_script), code)
        .lang(Lang::Js)
        .var_names(names)
        .hint(hint)
        .show(ui)
        .changed()
    {
        t.edited();
    }
}

fn tri_state(ui: &mut Ui, id: (&str, u64), label: &str, hint: &str, v: &mut Option<bool>) -> bool {
    let shown = match v {
        None => "Use app setting",
        Some(true) => "On",
        Some(false) => "Off",
    };
    let mut changed = false;
    ui.vertical(|ui| {
        ui.label(RichText::new(label).color(p().text));
        ui.label(RichText::new(hint).color(p().text_faint).small());
    });
    egui::ComboBox::from_id_salt(id)
        .selected_text(shown)
        .width(150.0)
        .show_ui(ui, |ui| {
            for (val, text) in [(None, "Use app setting"), (Some(true), "On"), (Some(false), "Off")] {
                if ui.selectable_label(*v == val, text).clicked() && *v != val {
                    *v = val;
                    changed = true;
                }
            }
        });
    ui.end_row();
    changed
}

fn settings(ui: &mut Ui, t: &mut Tab) {
    let key = t.key;
    let s = &mut t.draft.settings;
    let mut changed = false;
    egui::Grid::new(("req-settings", key))
        .num_columns(2)
        .spacing([32.0, 14.0])
        .show(ui, |ui| {
            changed |= tri_state(
                ui,
                ("ssl", key),
                "Check SSL certificates",
                "Stop when the server's certificate isn't valid.",
                &mut s.ssl_verify,
            );
            changed |= tri_state(
                ui,
                ("redir", key),
                "Follow redirects",
                "Go to the new address on 3xx answers.",
                &mut s.follow_redirects,
            );
            ui.vertical(|ui| {
                ui.label(RichText::new("Timeout").color(p().text));
                ui.label(
                    RichText::new("Give up after this long (0: use the app setting).")
                        .color(p().text_faint)
                        .small(),
                );
            });
            let mut ms = s.timeout_ms.unwrap_or(0);
            if ui
                .add(egui::DragValue::new(&mut ms).range(0..=3_600_000).suffix(" ms").speed(100))
                .changed()
            {
                s.timeout_ms = (ms > 0).then_some(ms);
                changed = true;
            }
            ui.end_row();
            ui.vertical(|ui| {
                ui.label(RichText::new("Don't use the cookie jar").color(p().text));
                ui.label(
                    RichText::new("Send and keep no stored cookies for this request.")
                        .color(p().text_faint)
                        .small(),
                );
            });
            changed |= ui.checkbox(&mut s.no_cookie_jar, "").changed();
            ui.end_row();
        });
    if changed {
        t.edited();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{BodyMode, RespSection};
    use apiferry_core::RequestData;

    fn tab() -> Tab {
        Tab {
            key: 1,
            kind: TabKind::Request,
            item_id: None,
            name: "t".into(),
            draft: RequestData::default(),
            saved: RequestData::default(),
            rev: 0,
            dirty: false,
            conflict: None,
            preview: true,
            saving: false,
            sending: false,
            send_id: 0,
            section: ReqSection::Params,
            resp_section: RespSection::Body,
            resp_mode: BodyMode::Pretty,
            post_script: false,
            response: None,
            captured: vec![],
            tests: vec![],
            visual: None,
            env_draft: vec![],
            env_saved: vec![],
            runner: None,
        }
    }

    #[test]
    fn typing_a_query_fills_params_and_pins_the_tab() {
        let mut t = tab();
        set_url(&mut t, "https://x.dev/a?q=1&b=two".into());
        assert_eq!(t.draft.params.len(), 2);
        assert_eq!(t.draft.params[1].value, "two");
        assert!(t.dirty && !t.preview);
    }

    #[test]
    fn params_rewrite_the_url() {
        let url = url_with_params("https://x.dev/a?q=1", &[KV::new("q", "2"), KV::new("n", "x")]);
        assert_eq!(url, "https://x.dev/a?q=2&n=x");
    }

    #[test]
    fn pasting_curl_imports_it() {
        let mut t = tab();
        set_url(&mut t, "curl -X POST https://x.dev/users -H 'X-A: 1' -d '{\"a\":1}'".into());
        assert_eq!(t.draft.method, "POST");
        assert_eq!(t.draft.url, "https://x.dev/users");
        assert!(t.draft.headers.iter().any(|h| h.key == "X-A"));
    }
}

#[cfg(test)]
mod json_check_tests {
    use super::json_problem;

    #[test]
    fn finds_the_trailing_comma_and_allows_variables() {
        let p = json_problem("{\n  \"email\": \"a@b\",\n  \"password\": \"x\",\n}").unwrap();
        assert!(p.starts_with("trailing comma"), "{p}");
        assert!(p.contains("line 4"), "{p}");
        assert_eq!(json_problem("{\"id\": {{id}}, \"name\": \"{{name}}\"}"), None);
        assert_eq!(json_problem("  "), None);
        assert!(json_problem("{\"a\": }").is_some());
        // a variable doesn't move the column of a later mistake
        let p = json_problem("{\"a\": {{long_name}} \"b\": 1}").unwrap();
        assert!(p.contains("column 21"), "{p}");
    }
}
