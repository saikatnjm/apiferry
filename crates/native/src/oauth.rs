//! OAuth 2.0 "Get New Access Token", as in Postman: client credentials, password, authorization
//! code (with or without PKCE) and implicit.
//!
//! The browser grants open the system browser on the sign-in page and wait for the answer on a
//! tiny one-shot web server on this computer (127.0.0.1, the callback URL's port, or a free one
//! when no callback URL is set). Nothing listens before you click and nothing after the answer
//! (or 5 minutes, or Cancel). Tokens are kept per request on this device (`oauth.json`, readable
//! only by you), and "Use Token" puts one into the request's auth.
//!
//! The shared auth (apiferry-core) has no fields for the sign-in page, callback URL, state and
//! PKCE method, so those are kept on this device too, next to the tokens.
use crate::persist;
use crate::state::{State, Tab};
use crate::theme::{self, p};
use crate::ui;
use apiferry_core::{Auth, SendBody, SendRequest, SendResponse};
use base64::Engine;
use eframe::egui::{self, RichText, Ui};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// Grant types: (stored value, label). The stored values are Postman's.
pub const GRANTS: [(&str, &str); 5] = [
    ("authorization_code", "Authorization Code"),
    ("authorization_code_with_pkce", "Authorization Code (With PKCE)"),
    ("implicit", "Implicit"),
    ("password", "Password Credentials"),
    ("client_credentials", "Client Credentials"),
];
/// How long the browser sign-in may take.
const WAIT: Duration = Duration::from_secs(300);
/// The path the loopback server answers when no callback URL is set.
const DEFAULT_PATH: &str = "/callback";
/// A request to this path stops the wait (the Cancel button).
const CANCEL_PATH: &str = "/__apiferry_cancel";
const FILE: &str = "oauth.json";
/// Width of the label column, so both grids line up.
const LABEL_W: f32 = 150.0;

/// Settings the shared auth has no field for (kept on this device, per request).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Extra {
    /// The provider's sign-in page (Auth URL).
    pub auth_url: String,
    /// Where the provider sends the browser back (Callback URL). Empty: a free local port.
    pub callback_url: String,
    /// The state value sent and checked. Empty: a random one per sign-in.
    pub state: String,
    /// PKCE "plain" instead of SHA-256.
    pub plain_challenge: bool,
}

/// A token the provider gave.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Token {
    /// A name to tell tokens apart.
    pub name: String,
    /// The access token.
    pub access_token: String,
    /// Usually "Bearer".
    pub token_type: String,
    /// The refresh token, when given.
    pub refresh_token: String,
    /// The OpenID Connect id token, when given.
    pub id_token: String,
    /// The scope granted.
    pub scope: String,
    /// Seconds the token lasts, when said.
    pub expires_in: Option<u64>,
    /// When it arrived (unix ms).
    pub got_at: u64,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Store {
    extra: HashMap<String, Extra>,
    tokens: HashMap<String, Vec<Token>>,
}

impl Store {
    /// Save, leaving out unsaved tabs (their keys don't outlive the app).
    fn save(&self) {
        let keep = |k: &String| !k.starts_with("tab-");
        let out = Store {
            extra: self
                .extra
                .iter()
                .filter(|(k, _)| keep(k))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
            tokens: self
                .tokens
                .iter()
                .filter(|(k, _)| keep(k))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        };
        persist::save(FILE, &out);
    }
}

/// A sign-in in progress (or its outcome), per tab.
#[derive(Default)]
struct Flow {
    /// "Get New Access Token" was clicked this frame.
    want: bool,
    busy: bool,
    /// Bumped by Cancel: an older run's answer is dropped.
    run: u64,
    note: String,
    err: bool,
    /// The token that just arrived (shown with "Use Token").
    fresh: Option<Token>,
    /// The sign-in page, to copy when the browser didn't open.
    link: Option<String>,
    /// The loopback port being listened on.
    port: Option<u16>,
}

type Shared<T> = Arc<Mutex<T>>;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn store(ctx: &egui::Context) -> Shared<Store> {
    let id = egui::Id::unique("apiferry-oauth-store");
    if let Some(s) = ctx.data(|d| d.get_temp::<Shared<Store>>(id)) {
        return s;
    }
    let s: Shared<Store> = Arc::new(Mutex::new(persist::load(FILE)));
    ctx.data_mut(|d| d.insert_temp(id, s.clone()));
    s
}

fn flow_id(key: u64) -> egui::Id {
    egui::Id::unique(("apiferry-oauth-flow", key))
}

fn flow(ctx: &egui::Context, key: u64) -> Shared<Flow> {
    let id = flow_id(key);
    if let Some(f) = ctx.data(|d| d.get_temp::<Shared<Flow>>(id)) {
        return f;
    }
    let f: Shared<Flow> = Arc::default();
    ctx.data_mut(|d| d.insert_temp(id, f.clone()));
    f
}

/// Who a tab's tokens belong to: the saved request, or the unsaved tab.
pub fn owner_of(t: &Tab) -> String {
    t.item_id.clone().unwrap_or_else(|| format!("tab-{}", t.key))
}

// ---------- the editor (inside Authorization) ----------

/// The OAuth 2.0 part of the Authorization tab. True when the auth changed.
pub fn editor(ui: &mut Ui, key: u64, owner: &str, auth: &mut Auth) -> bool {
    let Auth::OAuth2 {
        grant,
        token_url,
        client_id,
        client_secret,
        scope,
        username,
        password,
        client_auth,
        header_prefix,
        access_token,
    } = auth
    else {
        return false;
    };
    let store = store(ui.ctx());
    let fl = flow(ui.ctx(), key);
    let mut changed = false;
    heading(ui, "Current Token");
    let mut picked = None;
    egui::Grid::new(("oauth-current", key))
        .num_columns(2)
        .min_col_width(LABEL_W)
        .spacing([16.0, 8.0])
        .show(ui, |ui| {
            changed |= field(ui, "Access Token", access_token, false, "Get a token below, or paste one").0;
            changed |= field(ui, "Header Prefix", header_prefix, false, "Bearer").0;
            picked = saved_tokens(ui, key, &store, owner);
        });
    if let Some(t) = picked {
        use_token(access_token, &t);
        changed = true;
    }
    ui.add_space(10.0);
    heading(ui, "Configure New Token");
    let mut extra = lock(&store).extra.get(owner).cloned().unwrap_or_default();
    let mut save_extra = false;
    egui::Grid::new(("oauth-new", key))
        .num_columns(2)
        .min_col_width(LABEL_W)
        .spacing([16.0, 8.0])
        .show(ui, |ui| {
            ui.label(RichText::new("Grant Type").color(p().text_weak));
            let shown = GRANTS
                .iter()
                .find(|g| g.0 == grant.as_str())
                .map(|g| g.1)
                .unwrap_or("Client Credentials");
            egui::ComboBox::from_id_salt(("oauth-grant", key))
                .selected_text(shown)
                .width(260.0)
                .show_ui(ui, |ui| {
                    for (v, label) in GRANTS {
                        if ui.selectable_label(grant == v, label).clicked() && grant != v {
                            *grant = v.to_string();
                            changed = true;
                        }
                    }
                });
            ui.end_row();
            let browser = is_browser(grant);
            if browser {
                let (_, lost) = field(
                    ui,
                    "Callback URL",
                    &mut extra.callback_url,
                    false,
                    "http://127.0.0.1:5005/callback (empty: any free port)",
                );
                save_extra |= lost;
                let (_, lost) = field(ui, "Auth URL", &mut extra.auth_url, false, "https://auth.example.com/authorize");
                save_extra |= lost;
            }
            if grant != "implicit" {
                changed |= field(ui, "Access Token URL", token_url, false, "https://auth.example.com/oauth/token").0;
            }
            changed |= field(ui, "Client ID", client_id, false, "").0;
            if grant != "implicit" {
                changed |= field(ui, "Client Secret", client_secret, true, "").0;
            }
            if grant == "authorization_code_with_pkce" {
                ui.label(RichText::new("Code Challenge Method").color(p().text_weak));
                ui.horizontal(|ui| {
                    save_extra |= ui.radio_value(&mut extra.plain_challenge, false, "SHA-256").changed();
                    save_extra |= ui.radio_value(&mut extra.plain_challenge, true, "Plain").changed();
                });
                ui.end_row();
            }
            if grant == "password" {
                changed |= field(ui, "Username", username, false, "").0;
                changed |= field(ui, "Password", password, true, "").0;
            }
            changed |= field(ui, "Scope", scope, false, "e.g. read:org").0;
            if browser {
                save_extra |= field(ui, "State", &mut extra.state, false, "made up for you when empty").1;
            }
            if grant != "implicit" {
                ui.label(RichText::new("Client Authentication").color(p().text_weak));
                let body = client_auth == "body";
                egui::ComboBox::from_id_salt(("oauth-client-auth", key))
                    .selected_text(if body {
                        "Send client credentials in body"
                    } else {
                        "Send as Basic Auth header"
                    })
                    .width(260.0)
                    .show_ui(ui, |ui| {
                        for (v, label) in [("header", "Send as Basic Auth header"), ("body", "Send client credentials in body")] {
                            if ui.selectable_label((v == "body") == body, label).clicked() && client_auth != v {
                                *client_auth = v.to_string();
                                changed = true;
                            }
                        }
                    });
                ui.end_row();
            }
        });
    {
        let mut s = lock(&store);
        if s.extra.get(owner) != Some(&extra) {
            s.extra.insert(owner.to_string(), extra);
        }
        if save_extra {
            s.save();
        }
    }
    ui.add_space(8.0);
    actions(ui, &fl);
    if let Some(t) = fresh(ui, &fl) {
        use_token(access_token, &t);
        changed = true;
    }
    changed
}

fn heading(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).color(p().text).strong());
    ui.add_space(4.0);
}

/// A label and a text box in a two-column grid. Returns (changed, lost focus).
fn field(ui: &mut Ui, label: &str, value: &mut String, secret: bool, hint: &str) -> (bool, bool) {
    ui.label(RichText::new(label).color(p().text_weak));
    let r = if secret {
        crate::ui::secret_edit(ui, label, value, 380.0, hint, Some(theme::mono(12.5)))
    } else {
        ui.add(
            egui::TextEdit::singleline(value)
                .hint_text(hint)
                .desired_width(380.0)
                .font(theme::mono(12.5)),
        )
    };
    ui.end_row();
    (r.changed(), r.lost_focus())
}

fn use_token(access_token: &mut String, t: &Token) {
    *access_token = t.access_token.clone();
}

/// The tokens kept for this request (a grid row): pick one to use it, or delete it.
fn saved_tokens(ui: &mut Ui, key: u64, store: &Shared<Store>, owner: &str) -> Option<Token> {
    let list = lock(store).tokens.get(owner).cloned().unwrap_or_default();
    if list.is_empty() {
        return None;
    }
    let mut picked = None;
    let mut delete = None;
    ui.label(RichText::new("Saved tokens").color(p().text_weak));
    {
        egui::ComboBox::from_id_salt(("oauth-saved", key))
            .selected_text(format!("{} kept", list.len()))
            .width(260.0)
            .show_ui(ui, |ui| {
                for (i, t) in list.iter().enumerate() {
                    ui.horizontal(|ui| {
                        if ui
                            .selectable_label(false, format!("Use {}", t.name))
                            .on_hover_text(token_summary(t))
                            .clicked()
                        {
                            picked = Some(t.clone());
                        }
                        if ui::icon_button(ui, "trash", "Delete this token").clicked() {
                            delete = Some(i);
                        }
                    });
                }
            });
    }
    ui.end_row();
    if let Some(i) = delete {
        let mut s = lock(store);
        if let Some(v) = s.tokens.get_mut(owner) {
            if i < v.len() {
                v.remove(i);
            }
        }
        s.save();
    }
    picked
}

fn token_summary(t: &Token) -> String {
    let mut s = format!("Type: {}", if t.token_type.is_empty() { "Bearer" } else { &t.token_type });
    if let Some(e) = t.expires_in {
        s.push_str(&format!("\nLasts {e} s from when it arrived"));
    }
    if !t.scope.is_empty() {
        s.push_str(&format!("\nScope: {}", t.scope));
    }
    if !t.refresh_token.is_empty() {
        s.push_str("\nHas a refresh token");
    }
    s
}

/// Get New Access Token / Cancel, and what happened.
fn actions(ui: &mut Ui, fl: &Shared<Flow>) {
    let mut f = lock(fl);
    ui.horizontal(|ui| {
        if f.busy {
            ui.add(egui::Spinner::new().color(p().accent));
            ui.label(
                RichText::new(if f.port.is_some() {
                    "Waiting for you to sign in in the browser…"
                } else {
                    "Getting a token…"
                })
                .color(p().text_weak),
            );
            if ui::button(ui, "Cancel").clicked() {
                cancel(&mut f);
            }
            if let Some(link) = f.link.clone() {
                if ui::link(ui, "Copy sign-in link")
                    .on_hover_text("Open it in any browser on this computer")
                    .clicked()
                {
                    ui.ctx().copy_text(link);
                }
            }
        } else if ui::accent_button(ui, "Get New Access Token", 180.0).clicked() {
            f.want = true;
        }
    });
    if !f.busy && !f.note.is_empty() {
        ui.label(RichText::new(&f.note).color(if f.err { p().err } else { p().text_weak }));
    }
}

fn cancel(f: &mut Flow) {
    f.run += 1;
    f.busy = false;
    f.note = "Cancelled.".into();
    f.err = false;
    if let Some(port) = f.port.take() {
        // wake the waiting server so it lets go of the port now
        if let Ok(mut s) = std::net::TcpStream::connect(("127.0.0.1", port)) {
            use std::io::Write;
            let _ = s.write_all(format!("GET {CANCEL_PATH} HTTP/1.0\r\n\r\n").as_bytes());
        }
    }
}

/// The token that just arrived, with Use Token.
fn fresh(ui: &mut Ui, fl: &Shared<Flow>) -> Option<Token> {
    let t = lock(fl).fresh.clone()?;
    let mut used = None;
    egui::Frame::new()
        .fill(p().raised)
        .stroke(egui::Stroke::new(1.0, theme::alpha(p().accent, 0.5)))
        .corner_radius(theme::RADIUS)
        .inner_margin(10)
        .show(ui, |ui| {
            ui.label(RichText::new(format!("New token: {}", t.name)).strong().color(p().text));
            let short: String = t.access_token.chars().take(64).collect();
            let more = if t.access_token.chars().count() > 64 { "…" } else { "" };
            ui.label(RichText::new(format!("{short}{more}")).font(theme::mono(12.0)).color(p().text_weak));
            ui.label(RichText::new(token_summary(&t)).color(p().text_faint).small());
            ui.horizontal(|ui| {
                if ui::accent_button(ui, "Use Token", 100.0).clicked() {
                    used = Some(t.clone());
                }
                if ui::button(ui, "Copy").clicked() {
                    ui.ctx().copy_text(t.access_token.clone());
                }
                if ui::link(ui, "Close").clicked() {
                    lock(fl).fresh = None;
                }
            });
        });
    if used.is_some() {
        let mut f = lock(fl);
        f.fresh = None;
        f.note = "Token in use. Save the request to keep it.".into();
        f.err = false;
    }
    used
}

fn is_browser(grant: &str) -> bool {
    matches!(grant, "authorization_code" | "authorization_code_with_pkce" | "implicit")
}

// ---------- getting a token ----------

/// Everything a sign-in needs, variables filled in.
#[derive(Clone, Debug, Default)]
struct Config {
    grant: String,
    token_url: String,
    client_id: String,
    client_secret: String,
    scope: String,
    username: String,
    password: String,
    body_auth: bool,
    auth_url: String,
    state: String,
    plain: bool,
    insecure: bool,
}

/// Start a sign-in when "Get New Access Token" was clicked in tab `key` (call after drawing).
pub fn pump(ctx: &egui::Context, st: &mut State, key: u64) {
    let Some(fl) = ctx.data(|d| d.get_temp::<Shared<Flow>>(flow_id(key))) else {
        return;
    };
    if !std::mem::take(&mut lock(&fl).want) {
        return;
    }
    let store = store(ctx);
    if let Err(e) = start(st, key, &fl, &store) {
        let mut f = lock(&fl);
        f.busy = false;
        f.note = e;
        f.err = true;
    }
}

fn config(st: &State, key: u64, store: &Shared<Store>) -> Option<(Config, String)> {
    let t = st.tab(key)?;
    let Auth::OAuth2 {
        grant,
        token_url,
        client_id,
        client_secret,
        scope,
        username,
        password,
        client_auth,
        ..
    } = &t.draft.auth
    else {
        return None;
    };
    let owner = owner_of(t);
    let extra = lock(store).extra.get(&owner).cloned().unwrap_or_default();
    let vars = st.vars_for(t.item_id.as_deref());
    let v = |s: &str| vars.apply(s.trim());
    let cfg = Config {
        grant: if grant.is_empty() {
            "client_credentials".into()
        } else {
            grant.clone()
        },
        token_url: v(token_url),
        client_id: v(client_id),
        client_secret: v(client_secret),
        scope: v(scope),
        username: v(username),
        password: v(password),
        body_auth: client_auth == "body",
        auth_url: v(&extra.auth_url),
        state: if extra.state.trim().is_empty() {
            random_text(16)
        } else {
            v(&extra.state)
        },
        plain: extra.plain_challenge,
        insecure: st.settings.insecure,
    };
    Some((cfg, extra.callback_url))
}

fn start(st: &mut State, key: u64, fl: &Shared<Flow>, store: &Shared<Store>) -> Result<(), String> {
    let (cfg, callback) = config(st, key, store).ok_or("This request doesn't use OAuth 2.0.")?;
    let owner = st.tab(key).map(owner_of).unwrap_or_default();
    lock(store).save();
    let run = {
        let mut f = lock(fl);
        f.run += 1;
        f.busy = true;
        f.note.clear();
        f.err = false;
        f.fresh = None;
        f.link = None;
        f.port = None;
        f.run
    };
    let done = {
        let (fl, store) = (fl.clone(), store.clone());
        move |_: &mut State, res: Result<Token, String>| arrived(&fl, &store, &owner, run, res)
    };
    if !is_browser(&cfg.grant) {
        if cfg.token_url.is_empty() {
            return Err("Enter the Access Token URL first.".into());
        }
        let req = token_request(&cfg, &[]);
        st.net.run(async move { got_token(apiferry_core::engine::send(req).await) }, done);
        return Ok(());
    }
    if cfg.auth_url.is_empty() {
        return Err("Enter the Auth URL (the provider's sign-in page) first.".into());
    }
    if cfg.grant != "implicit" && cfg.token_url.is_empty() {
        return Err("Enter the Access Token URL first.".into());
    }
    let (listener, redirect, path) = listen(&callback)?;
    let port = listener.local_addr().map(|a| a.port()).ok();
    let verifier = (cfg.grant == "authorization_code_with_pkce").then(|| random_text(48));
    let challenge = verifier.as_deref().map(|v| {
        if cfg.plain {
            ("plain", v.to_string())
        } else {
            ("S256", pkce_challenge(v))
        }
    });
    let url = authorize_url(&cfg, &redirect, challenge.as_ref().map(|(m, c)| (*m, c.as_str())));
    let opened = open_in_browser(&url);
    {
        let mut f = lock(fl);
        f.link = Some(url);
        f.port = port;
        if !opened {
            f.note = "Couldn't open the browser: use Copy sign-in link.".into();
        }
    }
    st.net.run(browser_wait(listener, path, redirect, cfg, verifier), done);
    Ok(())
}

/// A token (or an error) arrived: keep it and show it.
fn arrived(fl: &Shared<Flow>, store: &Shared<Store>, owner: &str, run: u64, res: Result<Token, String>) {
    let mut f = lock(fl);
    if f.run != run {
        return; // cancelled or started again
    }
    f.busy = false;
    f.port = None;
    f.link = None;
    match res {
        Ok(mut t) => {
            let mut s = lock(store);
            let list = s.tokens.entry(owner.to_string()).or_default();
            t.name = format!("Token {}", list.len() + 1);
            t.got_at = crate::state::now_ms();
            list.push(t.clone());
            if list.len() > 20 {
                list.remove(0);
            }
            s.save();
            f.note = match t.expires_in {
                Some(e) => format!("Got a new access token; it lasts {e} s."),
                None => "Got a new access token.".into(),
            };
            f.err = false;
            f.fresh = Some(t);
        }
        Err(e) => {
            f.note = e;
            f.err = true;
        }
    }
}

/// The POST to the token URL: the grant's fields plus `extra`, with the client's credentials
/// in a Basic header or in the body.
fn token_request(cfg: &Config, extra: &[(&str, &str)]) -> SendRequest {
    let grant = match cfg.grant.as_str() {
        "password" => "password",
        "client_credentials" => "client_credentials",
        _ => "authorization_code",
    };
    let mut form: Vec<(String, String)> = vec![("grant_type".into(), grant.into())];
    if grant == "password" {
        form.push(("username".into(), cfg.username.clone()));
        form.push(("password".into(), cfg.password.clone()));
    }
    if !cfg.scope.is_empty() && grant != "authorization_code" {
        form.push(("scope".into(), cfg.scope.clone()));
    }
    form.extend(extra.iter().map(|(k, v)| (k.to_string(), v.to_string())));
    let mut headers = vec![("Accept".to_string(), "application/json".to_string())];
    if cfg.body_auth || cfg.client_secret.is_empty() {
        form.push(("client_id".into(), cfg.client_id.clone()));
        if !cfg.client_secret.is_empty() {
            form.push(("client_secret".into(), cfg.client_secret.clone()));
        }
    } else {
        let raw = format!("{}:{}", cfg.client_id, cfg.client_secret);
        let b64 = base64::engine::general_purpose::STANDARD.encode(raw);
        headers.push(("Authorization".into(), format!("Basic {b64}")));
    }
    SendRequest {
        method: "POST".into(),
        url: cfg.token_url.clone(),
        headers,
        body: SendBody::Form(form),
        insecure: cfg.insecure,
        timeout_ms: 30_000,
        follow_redirects: true,
        files: vec![],
        net: Default::default(),
        sign: None,
    }
}

fn got_token(res: Result<SendResponse, String>) -> Result<Token, String> {
    let r = res.map_err(|e| format!("Couldn't reach the token URL: {e}"))?;
    parse_token(r.status, &r.status_text, &r.body)
}

/// Read a token answer: JSON, or form-encoded (some providers answer that way).
pub fn parse_token(status: u16, status_text: &str, body: &str) -> Result<Token, String> {
    let map: BTreeMap<String, String> = match serde_json::from_str::<serde_json::Value>(body) {
        Ok(serde_json::Value::Object(o)) => o
            .into_iter()
            .map(|(k, v)| {
                let s = match v {
                    serde_json::Value::String(s) => s,
                    other => other.to_string(),
                };
                (k, s)
            })
            .collect(),
        _ => parse_query(body),
    };
    match map.get("access_token").filter(|t| !t.is_empty()) {
        Some(at) if (200..300).contains(&status) => Ok(token_from(at, &map)),
        _ => {
            let why = map
                .get("error_description")
                .or_else(|| map.get("error"))
                .cloned()
                .unwrap_or_else(|| body.chars().take(200).collect());
            Err(format!("The server answered {status} {status_text}: {why}"))
        }
    }
}

fn token_from(access: &str, m: &BTreeMap<String, String>) -> Token {
    let get = |k: &str| m.get(k).cloned().unwrap_or_default();
    Token {
        access_token: access.to_string(),
        token_type: get("token_type"),
        refresh_token: get("refresh_token"),
        id_token: get("id_token"),
        scope: get("scope"),
        expires_in: m.get("expires_in").and_then(|e| e.trim_matches('"').parse().ok()),
        ..Default::default()
    }
}

/// The provider's sign-in page with this request's values.
fn authorize_url(cfg: &Config, redirect: &str, challenge: Option<(&str, &str)>) -> String {
    let response_type = if cfg.grant == "implicit" { "token" } else { "code" };
    let mut q = vec![
        ("response_type", response_type.to_string()),
        ("client_id", cfg.client_id.clone()),
        ("redirect_uri", redirect.to_string()),
        ("state", cfg.state.clone()),
    ];
    if !cfg.scope.is_empty() {
        q.push(("scope", cfg.scope.clone()));
    }
    if let Some((method, c)) = challenge {
        q.push(("code_challenge", c.to_string()));
        q.push(("code_challenge_method", method.to_string()));
    }
    let query: Vec<String> = q.iter().map(|(k, v)| format!("{k}={}", pct(v))).collect();
    let sep = if cfg.auth_url.contains('?') { '&' } else { '?' };
    format!("{}{sep}{}", cfg.auth_url, query.join("&"))
}

/// PKCE S256: base64url(sha256(verifier)), no padding (RFC 7636).
pub fn pkce_challenge(verifier: &str) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(crate::script::hash::sha256(verifier.as_bytes()))
}

/// `n` random bytes as base64url text (a PKCE verifier from 48 bytes is 64 characters).
fn random_text(n: usize) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(random_bytes(n))
}

/// Random bytes from the system (/dev/urandom), else from the standard library's random hash keys.
fn random_bytes(n: usize) -> Vec<u8> {
    #[cfg(unix)]
    {
        use std::io::Read;
        let mut buf = vec![0u8; n];
        if std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut buf)).is_ok() {
            return buf;
        }
    }
    use std::hash::{BuildHasher, Hasher};
    let mut out = Vec::with_capacity(n + 8);
    let mut i = 0u64;
    while out.len() < n {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(i);
        h.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0),
        );
        out.extend_from_slice(&h.finish().to_le_bytes());
        i += 1;
    }
    out.truncate(n);
    out
}

/// Percent-encode everything but the unreserved characters (RFC 3986).
pub fn pct(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `a=1&b=x%20y` (also with `+` for spaces) as a map.
pub fn parse_query(q: &str) -> BTreeMap<String, String> {
    q.trim_start_matches(['?', '#'])
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (unpct(k), unpct(v))
        })
        .collect()
}

fn unpct(s: &str) -> String {
    let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => match (hex(b[i + 1]), hex(b[i + 2])) {
                (Some(h), Some(l)) => {
                    out.push(h * 16 + l);
                    i += 2;
                }
                _ => out.push(b'%'),
            },
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A callback URL on this computer: (port, path). Ok(None): empty (use a free port).
pub fn loopback(url: &str) -> Result<Option<(u16, String)>, String> {
    let url = url.trim();
    if url.is_empty() {
        return Ok(None);
    }
    let rest = url
        .strip_prefix("http://")
        .ok_or("The callback URL must start with http:// and point to this computer (127.0.0.1 or localhost).")?;
    let (host_port, path) = match rest.find(['/', '?', '#']) {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    // "[::1]:5005": the colons inside the brackets aren't the port's
    let port_at = match host_port.rfind(']') {
        Some(b) => host_port[b..].find(':').map(|i| b + i),
        None => host_port.rfind(':'),
    };
    let (host, port) = match port_at {
        Some(i) => (
            &host_port[..i],
            host_port[i + 1..]
                .parse::<u16>()
                .map_err(|_| "The callback URL's port isn't a number.")?,
        ),
        None => (host_port, 80),
    };
    if !matches!(host, "127.0.0.1" | "localhost" | "[::1]") {
        return Err(format!(
            "The callback URL must point to this computer (127.0.0.1 or localhost), not \"{host}\": Apiferry listens there for the answer."
        ));
    }
    let path = path.split(['?', '#']).next().unwrap_or("/");
    Ok(Some((port, if path.is_empty() { "/".into() } else { path.to_string() })))
}

/// The address to listen on for a callback URL: ::1 when it names it, else 127.0.0.1.
fn listen_ip(callback: &str) -> std::net::IpAddr {
    if callback.trim().starts_with("http://[::1]") {
        std::net::Ipv6Addr::LOCALHOST.into()
    } else {
        std::net::Ipv4Addr::LOCALHOST.into()
    }
}

/// Bind the loopback server: (listener, redirect URL to send, path to expect).
fn listen(callback: &str) -> Result<(std::net::TcpListener, String, String), String> {
    let (port, path, redirect) = match loopback(callback)? {
        Some((port, path)) => (port, path, Some(callback.trim().to_string())),
        None => (0, DEFAULT_PATH.to_string(), None),
    };
    let l = std::net::TcpListener::bind((listen_ip(callback), port))
        .map_err(|e| format!("Couldn't listen on port {port} for the answer: {e}. Is another app using it?"))?;
    let port = l.local_addr().map_err(|e| e.to_string())?.port();
    l.set_nonblocking(true).map_err(|e| e.to_string())?;
    let redirect = redirect.unwrap_or_else(|| format!("http://127.0.0.1:{port}{DEFAULT_PATH}"));
    Ok((l, redirect, path))
}

const DONE_PAGE: &str = "<!doctype html><meta charset=utf-8><title>Apiferry</title><body style=\"font-family:sans-serif;margin:3em;color:#333\"><h2>Signed in</h2><p>Apiferry got the answer. You can close this tab and go back to the app.</p>";
/// The implicit grant puts the token after `#`, which browsers don't send: this page sends it
/// back as a query.
const FRAGMENT_PAGE: &str = "<!doctype html><meta charset=utf-8><title>Apiferry</title><body style=\"font-family:sans-serif;margin:3em;color:#333\"><p>One moment…</p><script>var h=location.hash.slice(1);location.replace(location.pathname+'?'+(h||'error=no_token&error_description=The+answer+had+no+token'));</script>";

/// Wait for the browser to come back, then (code grants) trade the code for a token.
async fn browser_wait(
    listener: std::net::TcpListener,
    path: String,
    redirect: String,
    cfg: Config,
    verifier: Option<String>,
) -> Result<Token, String> {
    let l = tokio::net::TcpListener::from_std(listener).map_err(|e| e.to_string())?;
    let implicit = cfg.grant == "implicit";
    let params = tokio::time::timeout(WAIT, wait_redirect(&l, &path, implicit))
        .await
        .map_err(|_| "No answer from the browser in 5 minutes. Try again.".to_string())??;
    drop(l);
    if params.contains_key("_cancel") {
        return Err("Cancelled.".into());
    }
    if let Some(e) = params.get("error") {
        let why = params.get("error_description").unwrap_or(e);
        return Err(format!("The sign-in page said: {why}"));
    }
    if params.get("state").map(String::as_str) != Some(cfg.state.as_str()) {
        return Err("The answer's state didn't match the one sent, so it was not used. Try again.".into());
    }
    if implicit {
        return match params.get("access_token") {
            Some(t) => Ok(token_from(t, &params)),
            None => Err("The answer had no access token.".into()),
        };
    }
    let code = params.get("code").ok_or("The answer had no code.")?;
    let mut extra = vec![("code", code.as_str()), ("redirect_uri", redirect.as_str())];
    if let Some(v) = &verifier {
        extra.push(("code_verifier", v.as_str()));
    }
    let req = token_request(&cfg, &extra);
    got_token(apiferry_core::engine::send(req).await)
}

/// Accept connections until one brings the answer to `path` (or the cancel path).
async fn wait_redirect(l: &tokio::net::TcpListener, path: &str, implicit: bool) -> Result<BTreeMap<String, String>, String> {
    loop {
        let (s, _) = l.accept().await.map_err(|e| e.to_string())?;
        // browsers open spare connections that never send anything: don't wait on them
        let Ok(head) = tokio::time::timeout(Duration::from_secs(3), read_head(&s)).await else {
            continue;
        };
        let target = head.split_whitespace().nth(1).unwrap_or("").to_string();
        let (p, query) = target.split_once('?').unwrap_or((&target, ""));
        if p == CANCEL_PATH {
            return Ok(BTreeMap::from([("_cancel".to_string(), String::new())]));
        }
        if p != path {
            reply(&s, "404 Not Found", "Not here.").await;
            continue;
        }
        if query.is_empty() && implicit {
            reply(&s, "200 OK", FRAGMENT_PAGE).await;
            continue;
        }
        let params = parse_query(query);
        if ["code", "access_token", "error"].iter().any(|k| params.contains_key(*k)) {
            reply(&s, "200 OK", DONE_PAGE).await;
            return Ok(params);
        }
        reply(&s, "400 Bad Request", "This address waits for a sign-in answer.").await;
    }
}

/// Read a request's head (up to 16 KB), without tokio's io-util.
async fn read_head(s: &tokio::net::TcpStream) -> String {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 2048];
    loop {
        if s.readable().await.is_err() {
            break;
        }
        match s.try_read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if buf.windows(4).any(|w| w == b"\r\n\r\n") || buf.len() > 16 * 1024 {
                    break;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => continue,
            Err(_) => break,
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

async fn reply(s: &tokio::net::TcpStream, status: &str, body: &str) {
    let msg = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n{body}",
        body.len()
    );
    let data = msg.as_bytes();
    let mut off = 0;
    while off < data.len() {
        if s.writable().await.is_err() {
            return;
        }
        match s.try_write(&data[off..]) {
            Ok(n) => off += n,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => continue,
            Err(_) => return,
        }
    }
}

/// Open a web address in the system browser (http and https only). False when that failed.
pub fn open_in_browser(url: &str) -> bool {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return false;
    }
    let mut cmd = if cfg!(windows) {
        let mut c = std::process::Command::new("rundll32");
        c.args(["url.dll,FileProtocolHandler", url]);
        c
    } else if cfg!(target_os = "macos") {
        let mut c = std::process::Command::new("open");
        c.arg(url);
        c
    } else {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(url);
        c
    };
    use std::process::Stdio;
    match cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
        Ok(mut child) => {
            // reap it when it exits (the opener returns at once)
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            true
        }
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_matches_the_rfc_example() {
        // RFC 7636, appendix B
        assert_eq!(
            pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn verifiers_are_long_random_and_url_safe() {
        let a = random_text(48);
        let b = random_text(48);
        assert_eq!(a.len(), 64);
        assert_ne!(a, b);
        assert!(a.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_'));
    }

    #[test]
    fn loopback_urls() {
        assert_eq!(loopback(""), Ok(None));
        assert_eq!(loopback("http://127.0.0.1:5005/callback"), Ok(Some((5005, "/callback".into()))));
        assert_eq!(loopback("http://localhost:8123"), Ok(Some((8123, "/".into()))));
        assert_eq!(loopback("http://localhost/cb?x=1"), Ok(Some((80, "/cb".into()))));
        assert!(loopback("https://oauth.example.com/cb").is_err());
        assert!(loopback("http://example.com:5005/cb").is_err());
        assert!(loopback("http://127.0.0.1:abc/").is_err());
        // IPv6: the colons inside the brackets aren't a port, and it listens on ::1
        assert_eq!(loopback("http://[::1]/cb"), Ok(Some((80, "/cb".into()))));
        assert_eq!(loopback("http://[::1]:5005/cb"), Ok(Some((5005, "/cb".into()))));
        assert!(listen_ip("http://[::1]:5005/cb").is_ipv6());
        assert!(listen_ip("http://localhost:5005/cb").is_ipv4());
        assert!(listen_ip("").is_ipv4());
    }

    #[test]
    fn authorize_url_has_every_part() {
        let cfg = Config {
            grant: "authorization_code_with_pkce".into(),
            auth_url: "https://id.example.com/authorize?tenant=a".into(),
            client_id: "my app".into(),
            scope: "read write".into(),
            state: "s1".into(),
            ..Default::default()
        };
        let u = authorize_url(&cfg, "http://127.0.0.1:5005/callback", Some(("S256", "abc")));
        assert_eq!(
            u,
            "https://id.example.com/authorize?tenant=a&response_type=code&client_id=my%20app&redirect_uri=http%3A%2F%2F127.0.0.1%3A5005%2Fcallback&state=s1&scope=read%20write&code_challenge=abc&code_challenge_method=S256"
        );
    }

    #[test]
    fn token_requests_put_credentials_where_asked() {
        let mut cfg = Config {
            grant: "password".into(),
            token_url: "https://id.example.com/token".into(),
            client_id: "c".into(),
            client_secret: "s".into(),
            username: "u".into(),
            password: "p".into(),
            ..Default::default()
        };
        let r = token_request(&cfg, &[]);
        assert!(r.headers.iter().any(|(k, v)| k == "Authorization" && v == "Basic Yzpz"));
        let SendBody::Form(f) = &r.body else { panic!("form") };
        assert!(f.contains(&("grant_type".into(), "password".into())));
        cfg.body_auth = true;
        let r = token_request(&cfg, &[("code", "x")]);
        let SendBody::Form(f) = &r.body else { panic!("form") };
        assert!(f.contains(&("client_secret".into(), "s".into())) && f.contains(&("code".into(), "x".into())));
        assert!(!r.headers.iter().any(|(k, _)| k == "Authorization"));
    }

    #[test]
    fn token_answers_json_or_form() {
        let t = parse_token(200, "OK", r#"{"access_token":"abc","token_type":"Bearer","expires_in":3600}"#).unwrap_or_default();
        assert_eq!((t.access_token.as_str(), t.expires_in), ("abc", Some(3600)));
        let t = parse_token(200, "OK", "access_token=x%2By&scope=repo&token_type=bearer").unwrap_or_default();
        assert_eq!((t.access_token.as_str(), t.scope.as_str()), ("x+y", "repo"));
        let e = parse_token(
            400,
            "Bad Request",
            r#"{"error":"invalid_client","error_description":"Wrong secret"}"#,
        );
        assert_eq!(e, Err("The server answered 400 Bad Request: Wrong secret".into()));
    }

    #[test]
    fn queries_decode() {
        let q = parse_query("?code=a%20b&state=x+y&empty");
        assert_eq!(q.get("code").map(String::as_str), Some("a b"));
        assert_eq!(q.get("state").map(String::as_str), Some("x y"));
        assert_eq!(q.get("empty").map(String::as_str), Some(""));
        assert_eq!(unpct("100%"), "100%");
        assert_eq!(unpct("%zz"), "%zz");
    }

    #[test]
    fn the_loopback_server_takes_the_answer() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build();
        let Ok(rt) = rt else { return };
        let (l, redirect, path) = match listen("") {
            Ok(x) => x,
            Err(e) => panic!("{e}"),
        };
        let port = l.local_addr().map(|a| a.port()).unwrap_or(0);
        assert!(redirect.ends_with("/callback"));
        let client = std::thread::spawn(move || {
            use std::io::{Read, Write};
            let mut out = String::new();
            if let Ok(mut s) = std::net::TcpStream::connect(("127.0.0.1", port)) {
                let _ = s.write_all(b"GET /callback?code=c1&state=s HTTP/1.1\r\nHost: x\r\n\r\n");
                let _ = s.read_to_string(&mut out);
            }
            out
        });
        let got = rt.block_on(async move {
            let l = tokio::net::TcpListener::from_std(l).map_err(|e| e.to_string())?;
            wait_redirect(&l, &path, false).await
        });
        let page = client.join().unwrap_or_default();
        assert!(page.starts_with("HTTP/1.1 200"));
        let got = got.unwrap_or_default();
        assert_eq!(got.get("code").map(String::as_str), Some("c1"));
    }
}
