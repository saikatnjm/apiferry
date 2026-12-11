//! WebSocket requests, as in Postman: a URL, Connect, a message composer and a message log.
//! Saved like any request with method "WS"; the server relays the connection (/api/ws-relay).
use crate::editors::*;
use crate::icons::icon;
use crate::store::*;
use crate::util::*;
use apiferry_core::resolve::{params_from_url, url_with_params};
use apiferry_core::*;
use leptos::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

pub const METHOD: &str = "WS";
const MAX_LOG: usize = 2000;

#[derive(Clone, Debug, PartialEq)]
pub enum Dir {
    Sent,
    Received,
    Info,
    Error,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WsMsg {
    pub dir: Dir,
    pub text: String,
    pub at: f64,
    pub binary: bool,
}

/// 0 = not connected, 1 = connecting, 2 = connected
pub type WsState = u8;

struct Conn {
    ws: web_sys::WebSocket,
    _cbs: (Closure<dyn FnMut()>, Closure<dyn FnMut(web_sys::MessageEvent)>, Closure<dyn FnMut()>),
}

/// See api::Socket: the handlers go before the callbacks they point to.
impl Drop for Conn {
    fn drop(&mut self) {
        crate::api::detach(&self.ws);
    }
}

thread_local! {
    static CONNS: RefCell<HashMap<u64, Conn>> = RefCell::new(HashMap::new());
}

fn push(tab: Tab, dir: Dir, text: String, binary: bool) {
    tab.ws_log.update(|l| {
        l.push(WsMsg { dir, text, at: js_sys::Date::now(), binary });
        if l.len() > MAX_LOG {
            l.drain(..l.len() - MAX_LOG);
        }
    });
}

fn relay_url() -> String {
    crate::api::ws_url().trim_end_matches("/ws").to_string() + "/ws-relay"
}

pub fn disconnect(key: u64) {
    if let Some(c) = CONNS.with(|m| m.borrow_mut().remove(&key)) {
        let _ = c.ws.send_with_str(r#"{"t":"close"}"#);
        let _ = c.ws.close();
    }
}

pub fn connect(tab: Tab) {
    let s = store();
    disconnect(tab.key);
    let Some(token) = crate::api::token() else {
        return s.error("Sign in to connect");
    };
    let draft = tab.draft.get_untracked();
    let vars = s.vars_for(&tab);
    // URL, params and headers resolved the way an HTTP request's are (no auth: as in Postman)
    let built = resolve::build_request(&RequestData { body: Body::None, ..draft.clone() }, &Auth::None, &vars);
    let url = built.url.replacen("http://", "ws://", 1);
    if !(url.starts_with("ws://") || url.starts_with("wss://")) {
        return s.error("A WebSocket URL starts with ws:// or wss://");
    }
    let insecure = draft.settings.ssl_verify.map(|v| !v).unwrap_or(s.settings.with_untracked(|x| x.insecure));
    let protocols: Vec<String> = built.headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("sec-websocket-protocol")).flat_map(|(_, v)| v.split(',').map(|p| p.trim().to_string()).collect::<Vec<_>>()).collect();
    let headers: Vec<(String, String)> = built.headers.into_iter().filter(|(k, _)| !k.eq_ignore_ascii_case("sec-websocket-protocol")).collect();
    let Ok(ws) = web_sys::WebSocket::new(&relay_url()) else {
        return s.error("Could not reach the Apiferry server");
    };
    tab.ws_state.set(1);
    push(tab, Dir::Info, format!("Connecting to {url}"), false);
    let hello = serde_json::json!({ "token": token, "url": url, "headers": headers, "protocols": protocols, "insecure": insecure }).to_string();
    let ws2 = ws.clone();
    let on_open = Closure::<dyn FnMut()>::new(move || {
        let _ = ws2.send_with_str(&hello);
    });
    let target = url.clone();
    let on_msg = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |e: web_sys::MessageEvent| {
        let Some(raw) = e.data().as_string() else { return };
        let v: serde_json::Value = serde_json::from_str(&raw).unwrap_or_default();
        let str_of = |k: &str| v[k].as_str().unwrap_or("").to_string();
        match v["t"].as_str() {
            Some("open") => {
                tab.ws_state.set(2);
                let hs: Vec<String> = v["headers"].as_array().into_iter().flatten().filter_map(|h| Some(format!("{}: {}", h[0].as_str()?, h[1].as_str()?))).collect();
                push(tab, Dir::Info, format!("Connected to {target}\n\nHandshake details ({}):\n{}", v["status"], hs.join("\n")), false);
            }
            Some("msg") => push(tab, Dir::Received, str_of("text"), false),
            Some("bin") => push(tab, Dir::Received, str_of("b64"), true),
            Some("close") => {
                let reason = str_of("reason");
                push(tab, Dir::Info, format!("Disconnected from {target} ({}{})", v["code"], if reason.is_empty() { String::new() } else { format!(": {reason}") }), false);
                tab.ws_state.set(0);
                disconnect(tab.key);
            }
            Some("error") => {
                push(tab, Dir::Error, str_of("msg"), false);
                tab.ws_state.set(0);
                disconnect(tab.key);
            }
            _ => {}
        }
    });
    let on_close = Closure::<dyn FnMut()>::new(move || {
        if tab.ws_state.get_untracked() != 0 {
            tab.ws_state.set(0);
            push(tab, Dir::Info, "Disconnected".into(), false);
        }
        CONNS.with(|m| m.borrow_mut().remove(&tab.key));
    });
    ws.set_onopen(Some(on_open.as_ref().unchecked_ref()));
    ws.set_onmessage(Some(on_msg.as_ref().unchecked_ref()));
    ws.set_onclose(Some(on_close.as_ref().unchecked_ref()));
    CONNS.with(|m| m.borrow_mut().insert(tab.key, Conn { ws, _cbs: (on_open, on_msg, on_close) }));
}

pub fn close(tab: Tab) {
    disconnect(tab.key);
    if tab.ws_state.get_untracked() != 0 {
        tab.ws_state.set(0);
        push(tab, Dir::Info, "Disconnected".into(), false);
    }
}

fn message_text(d: &RequestData) -> String {
    match &d.body {
        Body::Raw { text, .. } => text.clone(),
        _ => String::new(),
    }
}

/// Send the composed message ({{variables}} filled in).
pub fn send_message(tab: Tab) {
    let s = store();
    let text = s.vars_for(&tab).apply(&tab.draft.with_untracked(message_text));
    if text.is_empty() {
        return;
    }
    let sent = CONNS.with(|m| m.borrow().get(&tab.key).map(|c| c.ws.send_with_str(&serde_json::json!({ "t": "msg", "text": text }).to_string()).is_ok()));
    if sent == Some(true) && tab.ws_state.get_untracked() == 2 {
        push(tab, Dir::Sent, text, false);
    } else {
        s.error("Connect first, then send messages");
    }
}

/// Ctrl+Enter / the Send shortcut: connect, or send the message when connected.
pub fn primary(tab: Tab) {
    match tab.ws_state.get_untracked() {
        0 => connect(tab),
        2 => send_message(tab),
        _ => {}
    }
}

fn pretty(t: &str) -> String {
    match serde_json::from_str::<serde_json::Value>(t) {
        Ok(v) if v.is_object() || v.is_array() => serde_json::to_string_pretty(&v).unwrap_or_else(|_| t.to_string()),
        _ => t.to_string(),
    }
}

#[component]
pub fn WsView(tab: Tab) -> impl IntoView {
    let s = store();
    let draft = tab.draft;
    let editable = Memo::new(move |_| s.can_edit_item(tab.item_id.get().as_deref()));
    let readonly = move || !editable.get();
    let section = RwSignal::new("message");
    let filter = RwSignal::new(String::new());
    let open_row = RwSignal::new(None::<usize>);
    let state = tab.ws_state;
    let set_url = move |url: String| draft.update(|d| {
        d.params = params_from_url(&url, &d.params);
        d.url = url;
    });
    let set_params = Callback::new(move |params: Vec<KV>| draft.update(|d| {
        d.url = url_with_params(&d.url, &params);
        d.params = params;
    }));
    let lang = move || draft.with(|d| match &d.body { Body::Raw { lang, .. } if lang == "json" => "json", _ => "text" });
    let set_msg = Callback::new(move |t: String| draft.update(|d| {
        let lang = match &d.body { Body::Raw { lang, .. } => lang.clone(), _ => "text".into() };
        d.body = Body::Raw { text: t, lang };
    }));
    let on_key = move |ev: leptos::ev::KeyboardEvent| {
        if ev.key() == "Enter" && !ev.shift_key() && !ev.ctrl_key() && !ev.meta_key() && !ev.is_composing() {
            ev.prevent_default();
            if state.get_untracked() == 0 { connect(tab) }
        }
    };
    let rows = Memo::new(move |_| {
        let f = filter.get().to_lowercase();
        tab.ws_log.with(|l| l.iter().enumerate().filter(|(_, m)| f.is_empty() || m.text.to_lowercase().contains(&f)).map(|(i, m)| (i, m.clone())).rev().collect::<Vec<_>>())
    });
    view! {
        <div class="request ws-request">
            <div class="req-head">
                <div class="crumbs"><span class="crumb current">{move || tab.name.get()}</span></div>
                <div class="head-actions">
                    {crate::collab::comments_button(s, move || tab.item_id.get())}
                    {crate::collab::changelog_button(s, move || tab.item_id.get())}
                    <button class="btn save" disabled=readonly on:click=ev_fn(leptos::ev::click, move |_| s.save(tab, false))>
                        <span class="ico">{icon("save")}</span>"Save"
                    </button>
                </div>
            </div>
            <div class="url-bar">
                <span class="method m-other ws-badge" title="WebSocket request">"WS"</span>
                <input class="url ws-url" spellcheck="false" placeholder="Enter URL (ws:// or wss://)" disabled=rx(move || state.get() != 0)
                    prop:value=rx(move || draft.with(|d| d.url.clone())) on:input=ev_fn(leptos::ev::input, move |ev| set_url(event_target_value(&ev))) on:keydown=ev_fn(leptos::ev::keydown, on_key) />
                <button class="btn send" class:cancel=rx(move || state.get() != 0)
                    on:click=ev_fn(leptos::ev::click, move |_| if state.get_untracked() == 0 { connect(tab) } else { close(tab) })>
                    {move || match state.get() { 0 => "Connect", 1 => "Cancel", _ => "Disconnect" }}
                </button>
            </div>
            <div class="subtabs">
                {[("message", "Message"), ("params", "Params"), ("headers", "Headers")].into_iter().map(|(id, label)| view! {
                    <button class="subtab" class:active=rx(move || section.get() == id) on:click=ev_fn(leptos::ev::click, move |_| section.set(id))>{label}
                        {move || { let n = draft.with(|d| match id { "params" => d.params.iter().filter(|p| p.enabled && !p.key.is_empty()).count(), "headers" => d.headers.iter().filter(|p| p.enabled && !p.key.is_empty()).count(), _ => 0 }); (n > 0).then(|| view! { <sup class="count">{n}</sup> }) }}
                    </button>
                }).collect_view()}
            </div>
            <div class="section ws-section">
                {move || match section.get() {
                    "params" => view! { <KvTable rows=Signal::derive(move || draft.with(|d| d.params.clone())) on_change=set_params readonly=readonly() /> }.into_any(),
                    "headers" => view! {
                        <KvTable rows=Signal::derive(move || draft.with(|d| d.headers.clone())) on_change=Callback::new(move |h| draft.update(|d| d.headers = h)) readonly=readonly() />
                        <p class="muted small">"Sent with the connection request. Sec-WebSocket-Protocol sets the subprotocols."</p>
                    }.into_any(),
                    _ => view! {
                        <div class="ws-compose">
                            <CodeArea value=Signal::derive(move || draft.with(message_text)) on_change=set_msg placeholder="Compose message" readonly=readonly() />
                            <div class="ws-compose-bar">
                                <select prop:value=lang on:change=ev_fn(leptos::ev::change, move |ev| { let l = event_target_value(&ev); draft.update(|d| { let t = message_text(d); d.body = Body::Raw { text: t, lang: l } }) })>
                                    <option value="text">"Text"</option>
                                    <option value="json">"JSON"</option>
                                </select>
                                <span class="spacer"></span>
                                <button class="btn primary" disabled=rx(move || state.get() != 2) on:click=ev_fn(leptos::ev::click, move |_| send_message(tab)) title="Send (Ctrl+Enter)">"Send"</button>
                            </div>
                        </div>
                    }.into_any(),
                }}
            </div>
            <div class="ws-log">
                <div class="ws-log-head">
                    <b>"Response"</b>
                    <span class=rx(move || format!("ws-dot s{}", state.get()))></span>
                    <span class="muted small">{move || match state.get() { 0 => "Not connected", 1 => "Connecting…", _ => "Connected" }}</span>
                    <span class="spacer"></span>
                    <input class="json-filter" placeholder="Search messages" prop:value=rx(move || filter.get()) on:input=ev_fn(leptos::ev::input, move |ev| filter.set(event_target_value(&ev))) />
                    <button class="btn small" on:click=ev_fn(leptos::ev::click, move |_| { tab.ws_log.set(vec![]); open_row.set(None) })>"Clear"</button>
                </div>
                <When when=rx(move || tab.ws_log.with(|l| l.is_empty()))>
                    <p class="muted center">"Messages you send and receive appear here."</p>
                </When>
                <ul class="ws-msgs">
                    {each(move || rows.get(), |(i, m)| (*i, m.at.to_bits()), move |row| view! {
                        {
                            let (i, m) = row;
                            let (cls, arrow) = match m.dir { Dir::Sent => ("sent", "↑"), Dir::Received => ("recv", "↓"), Dir::Info => ("info", "•"), Dir::Error => ("err", "!") };
                            let first = m.text.lines().next().unwrap_or("").chars().take(200).collect::<String>();
                            let full = if m.binary { format!("Binary message ({} bytes, base64):\n{}", m.text.len() * 3 / 4, m.text) } else { pretty(&m.text) };
                            let size = fmt_size(m.text.len() as u64);
                            view! {
                                <li class=format!("ws-msg {cls}") class:open=rx(move || open_row.get() == Some(i))>
                                    <div class="ws-row" on:click=ev_fn(leptos::ev::click, move |_| open_row.update(|o| *o = if *o == Some(i) { None } else { Some(i) }))>
                                        <span class="ws-arrow">{arrow}</span>
                                        <span class="ws-text">{if m.binary { "Binary message".to_string() } else { first }}</span>
                                        <span class="muted small">{size}</span>
                                        <span class="muted small">{clock(m.at)}</span>
                                    </div>
                                    <When when=rx(move || open_row.get() == Some(i))>
                                        <pre class="ws-full">{full.clone()}</pre>
                                    </When>
                                </li>
                            }
                        }
                    })}
                </ul>
            </div>
        </div>
    }
}
