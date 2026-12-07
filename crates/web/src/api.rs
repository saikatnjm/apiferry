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
pub fn base() -> String {
    if is_desktop() {
        ls_get("af.server").unwrap_or_default().trim_end_matches('/').to_string()
    } else {
        String::new()
    }
}

pub fn token() -> Option<String> {
    ls_get("af.token")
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

async fn finish<T: DeserializeOwned>(r: Result<gloo_net::http::Response, gloo_net::Error>) -> Res<T> {
    let r = r.map_err(|e| ApiErr { status: 0, msg: format!("Can't reach the server ({e})"), body: Value::Null })?;
    let status = r.status();
    let text = r.text().await.unwrap_or_default();
    if (200..300).contains(&status) {
        serde_json::from_str(&text).map_err(|e| ApiErr { status, msg: format!("Unexpected response: {e}"), body: Value::Null })
    } else {
        let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        let msg = body.get("error").and_then(|e| e.as_str()).map(|s| s.to_string()).unwrap_or_else(|| format!("Server error {status}"));
        if status == 401 {
            crate::store::on_unauthorized();
        }
        Err(ApiErr { status, msg, body })
    }
}

pub async fn get<T: DeserializeOwned>(path: &str) -> Res<T> {
    finish(auth(Request::get(&url(path))).send().await).await
}

async fn with_body<T: DeserializeOwned>(b: RequestBuilder, body: &impl Serialize) -> Res<T> {
    let json = serde_json::to_string(body).unwrap_or_default();
    let req = auth(b).header("Content-Type", "application/json").body(json);
    match req {
        Ok(r) => finish(r.send().await).await,
        Err(e) => Err(ApiErr { status: 0, msg: e.to_string(), body: Value::Null }),
    }
}

pub async fn post<T: DeserializeOwned>(path: &str, body: &impl Serialize) -> Res<T> {
    with_body(Request::post(&url(path)), body).await
}

pub async fn put<T: DeserializeOwned>(path: &str, body: &impl Serialize) -> Res<T> {
    with_body(Request::put(&url(path)), body).await
}

pub async fn del(path: &str) -> Res<Value> {
    finish(auth(Request::delete(&url(path))).send().await).await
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
        return serde_json::from_str(&s).map_err(|e| e.to_string());
    }
    let v: Value = post("/send", &req).await.map_err(|e| e.msg)?;
    if let Some(err) = v.get("error").and_then(|e| e.as_str()) {
        return Err(err.to_string());
    }
    serde_json::from_value(v.get("ok").cloned().unwrap_or(Value::Null)).map_err(|e| e.to_string())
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

pub fn ws_url() -> String {
    let b = base();
    let origin = if b.is_empty() { web_sys::window().and_then(|w| w.location().origin().ok()).unwrap_or_default() } else { b };
    let origin = origin.replacen("https://", "wss://", 1).replacen("http://", "ws://", 1);
    format!("{origin}/api/ws")
}

pub fn connect(on_msg: impl Fn(String) + 'static, on_close: impl Fn() + 'static) -> Option<Socket> {
    let ws = web_sys::WebSocket::new(&ws_url()).ok()?;
    let t = token()?;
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

// ---------- files ----------

pub fn download(name: &str, text: &str) {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return };
    let parts = js_sys::Array::of1(&JsValue::from_str(text));
    let opts = web_sys::BlobPropertyBag::new();
    opts.set_type("application/json");
    let Ok(blob) = web_sys::Blob::new_with_str_sequence_and_options(&parts, &opts) else { return };
    let Ok(href) = web_sys::Url::create_object_url_with_blob(&blob) else { return };
    if let Ok(a) = doc.create_element("a") {
        let a: web_sys::HtmlAnchorElement = a.unchecked_into();
        a.set_href(&href);
        a.set_download(name);
        a.click();
    }
    let _ = web_sys::Url::revoke_object_url(&href);
}

pub fn now_ms() -> f64 {
    js_sys::Date::now()
}
