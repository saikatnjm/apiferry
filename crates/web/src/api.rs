//! Talking to the server (REST + WebSocket) and, in the desktop app, to the native side.
use apiferry_core::*;
use gloo_net::http::{Request, RequestBuilder};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

#[derive(Clone, Debug)]
pub struct ApiErr {
    pub status: u16,
    pub msg: String,
    pub body: Value,
}

impl std::fmt::Display for ApiErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.msg)
    }
}

pub type Res<T> = Result<T, ApiErr>;

/// The server API this app speaks (`api` in /api/info). A server from another release
/// answers with a different number, and the sign-in screen says so.
pub const API_LEVEL: u64 = 2;

pub fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

pub fn ls_get(key: &str) -> Option<String> {
    storage()?.get_item(key).ok().flatten()
}

pub fn ls_set(key: &str, val: &str) {
    if let Some(s) = storage() {
        let _ = s.set_item(key, val);
    }
}

pub fn ls_del(key: &str) {
    if let Some(s) = storage() {
        let _ = s.remove_item(key);
    }
}

/// True inside the desktop app (Tauri injects this object).
pub fn is_desktop() -> bool {
    web_sys::window()
        .and_then(|w| js_sys::Reflect::get(&w, &JsValue::from_str("__TAURI_INTERNALS__")).ok())
        .is_some_and(|v| !v.is_undefined())
}

/// Server base URL: empty (same origin) on the web, the configured URL in the desktop app.
/// The server address to put in links for other people (invites, MCP commands). On the
/// server PC itself the page is usually opened as localhost, which is useless to anyone
/// else, so the server's team address is used instead.
pub fn share_origin() -> leptos::prelude::RwSignal<String> {
    use leptos::prelude::*;
    let b = base();
    let o = if b.is_empty() { web_sys::window().and_then(|w| w.location().origin().ok()).unwrap_or_default() } else { b };
    let sig = RwSignal::new(o.clone());
    let host = o.split("://").nth(1).unwrap_or("").split([':', '/']).next().unwrap_or("").to_string();
    if host == "localhost" || host.starts_with("127.") || host == "[" {
        leptos::task::spawn_local(async move {
            if let Ok(v) = get::<serde_json::Value>("/info").await {
                if let Some(t) = v.get("team_url").and_then(|t| t.as_str()) {
                    sig.set(t.to_string());
                }
            }
        });
    }
    sig
}

pub fn base() -> String {
    if is_desktop() {
        let b = ls_get("af.server").unwrap_or_default().trim().trim_end_matches('/').to_string();
        // "192.168.1.10:8080" → "http://192.168.1.10:8080"
        if !b.is_empty() && !b.contains("://") { format!("http://{b}") } else { b }
    } else {
        String::new()
    }
}

pub fn token() -> Option<String> {
    ls_get("af.token")
}

/// After signing in to a server, keep the session with its saved entry too.
pub fn set_token(t: &str) {
    ls_set("af.token", t);
    remember_token();
}

fn url(path: &str) -> String {
    format!("{}/api{}", base(), path)
}

fn auth(b: RequestBuilder) -> RequestBuilder {
    match token() {
        Some(t) => b.header("Authorization", &format!("Bearer {t}")),
        None => b,
    }
}

/// The status and text of a successful answer, or the error. Not generic: one copy for every
/// call; only the small parse step below is made per response type.
async fn finish_text(r: Result<gloo_net::http::Response, gloo_net::Error>) -> Res<(u16, String)> {
    let r = r.map_err(|e| ApiErr { status: 0, msg: format!("Can't reach the server ({e})"), body: Value::Null })?;
    let status = r.status();
    let text = r.text().await.unwrap_or_default();
    if (200..300).contains(&status) {
        Ok((status, text))
    } else {
        let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        let msg = body.get("error").and_then(|e| e.as_str()).map(|s| s.to_string()).unwrap_or_else(|| format!("Server error {status}"));
        if status == 401 {
            crate::store::on_unauthorized();
        }
        Err(ApiErr { status, msg, body })
    }
}

fn parse<T: DeserializeOwned>((status, text): (u16, String)) -> Res<T> {
    apiferry_core::de::from_json(if text.trim().is_empty() { "null" } else { &text }).map_err(|e| ApiErr { status, msg: format!("Unexpected response: {e}"), body: Value::Null })
}

async fn get_text(path: &str) -> Res<(u16, String)> {
    finish_text(auth(Request::get(&url(path))).send().await).await
}

pub async fn get<T: DeserializeOwned>(path: &str) -> Res<T> {
    parse(get_text(path).await?)
}

async fn body_text(b: RequestBuilder, json: String) -> Res<(u16, String)> {
    match auth(b).header("Content-Type", "application/json").body(json) {
        Ok(r) => finish_text(r.send().await).await,
        Err(e) => Err(ApiErr { status: 0, msg: e.to_string(), body: Value::Null }),
    }
}

pub async fn post<T: DeserializeOwned>(path: &str, body: &impl Serialize) -> Res<T> {
    let json = serde_json::to_string(body).unwrap_or_default();
    parse(body_text(Request::post(&url(path)), json).await?)
}

pub async fn put<T: DeserializeOwned>(path: &str, body: &impl Serialize) -> Res<T> {
    let json = serde_json::to_string(body).unwrap_or_default();
    parse(body_text(Request::put(&url(path)), json).await?)
}

pub async fn del(path: &str) -> Res<Value> {
    parse(finish_text(auth(Request::delete(&url(path))).send().await).await?)
}

// ---------- sending a request ----------

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = ["window", "__TAURI_INTERNALS__"], js_name = invoke, catch)]
    async fn tauri_invoke(cmd: &str, args: JsValue) -> Result<JsValue, JsValue>;
}

/// Desktop: send from this PC (reaches localhost and the office LAN directly).
/// Web: send through the server, since browsers block cross-origin calls.
pub async fn send(req: SendRequest) -> Result<SendResponse, String> {
    if is_desktop() {
        let args = serde_json::json!({ "req": req }).to_string();
        let args = js_sys::JSON::parse(&args).map_err(|_| "bad args".to_string())?;
        let out = tauri_invoke("send_request", args).await.map_err(|e| e.as_string().unwrap_or_else(|| "Request failed".into()))?;
        let s = js_sys::JSON::stringify(&out).map(String::from).unwrap_or_default();
        return apiferry_core::de::from_json(&s).map_err(|e| e.to_string());
    }
    // Deserialize straight into the response: no intermediate Value copy of a large body.
    #[derive(serde::Deserialize)]
    struct Out {
        ok: Option<SendResponse>,
        error: Option<String>,
    }
    let v: Out = post("/send", &req).await.map_err(|e| e.msg)?;
    match (v.ok, v.error) {
        (_, Some(e)) => Err(e),
        (Some(r), None) => Ok(r),
        _ => Err("Empty response from the server".into()),
    }
}

// ---------- WebSocket ----------

pub struct Socket {
    ws: web_sys::WebSocket,
    _on_open: Closure<dyn FnMut()>,
    _on_msg: Closure<dyn FnMut(web_sys::MessageEvent)>,
    _on_close: Closure<dyn FnMut()>,
}

impl Socket {
    pub fn close(&self) {
        let _ = self.ws.close();
    }
}

/// Unhook the browser's handlers before the callbacks are freed. The close event comes later,
/// and without this it would call a dropped callback (a console error on every reconnect).
impl Drop for Socket {
    fn drop(&mut self) {
        detach(&self.ws);
        let _ = self.ws.close();
    }
}

/// Remove a WebSocket's open / message / close handlers.
pub fn detach(ws: &web_sys::WebSocket) {
    ws.set_onopen(None);
    ws.set_onmessage(None);
    ws.set_onclose(None);
}

pub fn ws_url() -> String {
    let b = base();
    let origin = if b.is_empty() { web_sys::window().and_then(|w| w.location().origin().ok()).unwrap_or_default() } else { b };
    let origin = origin.replacen("https://", "wss://", 1).replacen("http://", "ws://", 1);
    format!("{origin}/api/ws")
}

pub fn connect(on_msg: impl Fn(String) + 'static, on_close: impl Fn() + 'static) -> Option<Socket> {
    let t = token()?;
    let ws = web_sys::WebSocket::new(&ws_url()).ok()?;
    let ws2 = ws.clone();
    let on_open = Closure::<dyn FnMut()>::new(move || {
        let _ = ws2.send_with_str(&t);
    });
    let on_message = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |e: web_sys::MessageEvent| {
        if let Some(s) = e.data().as_string() {
            on_msg(s);
        }
    });
    let on_close_cb = Closure::<dyn FnMut()>::new(on_close);
    ws.set_onopen(Some(on_open.as_ref().unchecked_ref()));
    ws.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
    ws.set_onclose(Some(on_close_cb.as_ref().unchecked_ref()));
    Some(Socket { ws, _on_open: on_open, _on_msg: on_message, _on_close: on_close_cb })
}

// ---------- small helpers that live in index.html ----------

/// Call `window.<name>(...args)` if index.html defines it (notifications, the alert sound).
/// Plain JS there keeps those browser APIs out of the WebAssembly bundle.
pub fn js_call(name: &str, args: &[&str]) -> JsValue {
    let Some(w) = web_sys::window() else { return JsValue::UNDEFINED };
    let Some(f) = js_sys::Reflect::get(&w, &JsValue::from_str(name)).ok().and_then(|f| f.dyn_into::<js_sys::Function>().ok()) else {
        return JsValue::UNDEFINED;
    };
    let list = js_sys::Array::new();
    for a in args {
        list.push(&JsValue::from_str(a));
    }
    f.apply(&w, &list).unwrap_or(JsValue::UNDEFINED)
}

// ---------- files ----------

pub fn download(name: &str, text: &str) {
    download_typed(name, text, "application/json");
}

/// Save a response body as a file: text as it is, a binary (base64) body as its bytes.
pub fn download_response(name: &str, r: &apiferry_core::SendResponse) {
    let mime = r.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("content-type")).map(|(_, v)| v.clone()).unwrap_or_else(|| "application/octet-stream".into());
    if !r.body_is_base64 {
        return download_typed(name, &r.body, &mime);
    }
    let Some(w) = web_sys::window() else { return };
    let Ok(bin) = w.atob(&r.body) else { return };
    let bytes: Vec<u8> = bin.chars().map(|c| c as u32 as u8).collect();
    let Some(doc) = w.document() else { return };
    let arr = js_sys::Uint8Array::from(bytes.as_slice());
    let parts = js_sys::Array::of1(&arr);
    let opts = web_sys::BlobPropertyBag::new();
    opts.set_type(&mime);
    let Ok(blob) = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &opts) else { return };
    let Ok(href) = web_sys::Url::create_object_url_with_blob(&blob) else { return };
    if let Ok(a) = doc.create_element("a") {
        let a: web_sys::HtmlAnchorElement = a.unchecked_into();
        a.set_href(&href);
        a.set_download(name);
        a.click();
    }
    leptos::prelude::set_timeout(move || { let _ = web_sys::Url::revoke_object_url(&href); }, std::time::Duration::from_secs(30));
}

/// A file name for a response: Content-Disposition, else the URL's last part, else "response".
pub fn response_file_name(url: &str, r: &apiferry_core::SendResponse) -> String {
    let cd = r.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("content-disposition")).map(|(_, v)| v.as_str()).unwrap_or("");
    let from_cd = cd.split(';').map(str::trim).find_map(|p| p.strip_prefix("filename=")).map(|f| f.trim_matches('"').to_string());
    let from_url = url.split(['?', '#']).next().unwrap_or("").rsplit('/').next().filter(|s| s.contains('.') && s.len() < 120).map(String::from);
    let name = from_cd.or(from_url).unwrap_or_else(|| {
        let ct = r.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("content-type")).map(|(_, v)| v.to_lowercase()).unwrap_or_default();
        let ext = if ct.contains("json") { "json" } else if ct.contains("html") { "html" } else if ct.contains("xml") { "xml" } else if ct.contains("text") { "txt" } else { "bin" };
        format!("response.{ext}")
    });
    // no folders in a download name
    name.replace(['/', '\\'], "_")
}

pub fn download_typed(name: &str, text: &str, mime: &str) {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return };
    let parts = js_sys::Array::of1(&JsValue::from_str(text));
    let opts = web_sys::BlobPropertyBag::new();
    opts.set_type(mime);
    let Ok(blob) = web_sys::Blob::new_with_str_sequence_and_options(&parts, &opts) else { return };
    let Ok(href) = web_sys::Url::create_object_url_with_blob(&blob) else { return };
    if let Ok(a) = doc.create_element("a") {
        let a: web_sys::HtmlAnchorElement = a.unchecked_into();
        a.set_href(&href);
        a.set_download(name);
        a.click();
    }
    // Revoking right away can cancel the download in some browsers.
    leptos::prelude::set_timeout(move || { let _ = web_sys::Url::revoke_object_url(&href); }, std::time::Duration::from_secs(30));
}

/// A Copy button's click: copies `text`, and the button shows "✓ Copied" (or "✕ Copy failed")
/// for 2.5 s through `data-copied` (style.css). Every click copies again and restarts the time.
pub fn copy_from(ev: web_sys::MouseEvent, text: String) {
    let b = ev.current_target().and_then(|t| t.dyn_into::<web_sys::Element>().ok());
    leptos::task::spawn_local(async move {
        let ok = copy_text(text).await;
        let Some(b) = b else { return };
        let v = format!("{}{}", if ok { "ok" } else { "no" }, js_sys::Date::now());
        let _ = b.set_attribute("data-copied", &v);
        leptos::prelude::set_timeout(move || if b.get_attribute("data-copied").as_deref() == Some(&v) { let _ = b.remove_attribute("data-copied"); }, std::time::Duration::from_millis(2500));
    });
}

/// Copy text; falls back to execCommand where the async Clipboard API is missing
/// (plain-HTTP LAN installs are not a secure context). Returns whether it worked.
pub async fn copy_text(text: String) -> bool {
    let Some(w) = web_sys::window() else { return false };
    let nav = w.navigator();
    let has_api = js_sys::Reflect::get(&nav, &JsValue::from_str("clipboard")).is_ok_and(|c| !c.is_undefined() && !c.is_null());
    if has_api && wasm_bindgen_futures::JsFuture::from(nav.clipboard().write_text(&text)).await.is_ok() {
        return true;
    }
    let Some(doc) = w.document() else { return false };
    let Ok(el) = doc.create_element("textarea") else { return false };
    let ta: web_sys::HtmlTextAreaElement = el.unchecked_into();
    ta.set_value(&text);
    let _ = ta.set_attribute("style", "position:fixed;left:-9999px;top:0;opacity:0");
    let Some(body) = doc.body() else { return false };
    let _ = body.append_child(&ta);
    ta.select();
    let ok = js_sys::Reflect::get(&doc, &JsValue::from_str("execCommand"))
        .ok()
        .and_then(|f| f.dyn_into::<js_sys::Function>().ok())
        .and_then(|f| f.call1(&doc, &JsValue::from_str("copy")).ok())
        .is_some_and(|r| r.as_bool() == Some(true));
    ta.remove();
    ok
}

pub fn now_ms() -> f64 {
    js_sys::Date::now()
}

// ---------- connections (desktop): this computer, and any number of team servers ----------

/// A team server the desktop app knows. "This computer" isn't one of these: it's built in.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct Conn {
    pub id: String,
    pub name: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
}

pub const LOCAL: &str = "local";

pub fn conns() -> Vec<Conn> {
    ls_get("af.conns").and_then(|t| apiferry_core::de::from_json(&t).ok()).unwrap_or_default()
}

fn save_conns(v: &[Conn]) {
    ls_set("af.conns", &serde_json::to_string(v).unwrap_or_default());
}

/// The open connection: "local" (this computer) or a server's id.
pub fn active_conn() -> String {
    ls_get("af.conn").unwrap_or_else(|| LOCAL.into())
}

/// Desktop app in "This computer" mode: no server, everything stays on this PC.
pub fn is_local() -> bool {
    is_desktop() && active_conn() == LOCAL
}

/// A short name for a server address: its host.
pub fn host_of(url: &str) -> String {
    url.split("://").nth(1).unwrap_or(url).split('/').next().unwrap_or(url).to_string()
}

/// Before the app starts (desktop only): point it at the open connection. For this computer
/// that means asking the app for its built-in server's address and a fresh session.
pub async fn prepare() {
    if !is_desktop() {
        return;
    }
    // older versions knew one server: it becomes the first entry, and stays open
    if ls_get("af.conn").is_none() {
        let old = ls_get("af.server").unwrap_or_default();
        if old.trim().is_empty() {
            ls_set("af.conn", LOCAL);
        } else {
            let id = format!("s{}", now_ms() as u64);
            save_conns(&[Conn { id: id.clone(), name: host_of(&old), url: old, token: token() }]);
            ls_set("af.conn", &id);
        }
    }
    if active_conn() != LOCAL {
        return;
    }
    let out = tauri_invoke("local_server", js_sys::Object::new().into()).await;
    let v = out.ok().and_then(|o| js_sys::JSON::stringify(&o).ok()).map(String::from).and_then(|s| serde_json::from_str::<Value>(&s).ok());
    match v.as_ref().and_then(|v| Some((v.get("url")?.as_str()?, v.get("token")?.as_str()?))) {
        Some((url, tok)) => {
            ls_set("af.server", url);
            ls_set("af.token", tok);
        }
        None => {
            // shouldn't happen: the sign-in screen then offers the team-server form
            ls_del("af.server");
            ls_del("af.token");
        }
    }
}

/// Keep the open server's sign-in with its entry, so switching back needs no new sign-in.
fn remember_token() {
    let cur = active_conn();
    if cur == LOCAL {
        return;
    }
    let mut v = conns();
    if let Some(c) = v.iter_mut().find(|c| c.id == cur) {
        c.token = token();
        save_conns(&v);
    }
}

/// Open another connection ("local" or a server id). The app restarts on it.
pub fn switch_conn(id: &str) {
    remember_token();
    ls_set("af.conn", id);
    if id != LOCAL {
        match conns().into_iter().find(|c| c.id == id) {
            Some(c) => {
                ls_set("af.server", &c.url);
                match &c.token {
                    Some(t) => ls_set("af.token", t),
                    None => ls_del("af.token"),
                }
            }
            None => return switch_conn(LOCAL),
        }
    }
    if let Some(w) = web_sys::window() {
        let _ = w.location().reload();
    }
}

/// "Add a team server": the sign-in screen with an empty address.
pub fn add_server() {
    remember_token();
    ls_set("af.conn", "new");
    ls_del("af.server");
    ls_del("af.token");
    if let Some(w) = web_sys::window() {
        let _ = w.location().reload();
    }
}

/// The sign-in screen connected to `url`: it becomes a saved server (once) and the open one.
pub fn use_server(url: &str) {
    let url = url.trim().trim_end_matches('/');
    // "192.168.1.10:8080" → "http://192.168.1.10:8080"
    let url = if url.contains("://") { url.to_string() } else { format!("http://{url}") };
    let mut v = conns();
    let id = match v.iter().find(|c| c.url == url) {
        Some(c) => c.id.clone(),
        None => {
            let id = format!("s{}", now_ms() as u64);
            v.push(Conn { id: id.clone(), name: host_of(&url), url: url.clone(), token: None });
            save_conns(&v);
            id
        }
    };
    ls_set("af.conn", &id);
    ls_set("af.server", &url);
}

/// Forget a saved server (and its sign-in on this PC).
pub fn remove_server(id: &str) {
    let v: Vec<Conn> = conns().into_iter().filter(|c| c.id != id).collect();
    save_conns(&v);
    if active_conn() == id {
        switch_conn(LOCAL);
    }
}
