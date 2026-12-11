//! WebSocket requests, as in Postman: a URL, Connect, a message composer and a message log.
//! Saved like any request with method "WS"; the server relays the connection (/api/ws-relay).
//! Socket.IO requests (method "SIO") use the same view and relay; the Socket.IO protocol is
//! spoken here (apiferry_core::socketio), so no Socket.IO library is added.
use crate::editors::*;
use crate::icons::icon;
use crate::store::*;
use crate::util::*;
use apiferry_core::resolve::{params_from_url, url_with_params};
use apiferry_core::*;
use apiferry_core::socketio;
use leptos::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

pub const METHOD: &str = "WS";
pub const SIO: &str = "SIO";
pub const MQTT: &str = "MQTT";

/// A WebSocket, Socket.IO or MQTT request (no HTTP send, no runner).
pub fn is_socket(method: &str) -> bool {
    method == METHOD || method == SIO || method == MQTT
}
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
    /// Socket.IO event name (empty for plain WebSocket messages).
    pub event: String,
}

/// 0 = not connected, 1 = connecting, 2 = connected
pub type WsState = u8;

struct Conn {
    ws: web_sys::WebSocket,
    /// Socket.IO: the namespace and the last acknowledgement id used.
    sio: Option<(String, std::cell::Cell<u64>)>,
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
    push_event(tab, dir, String::new(), text, binary)
}

fn push_event(tab: Tab, dir: Dir, event: String, text: String, binary: bool) {
    tab.ws_log.update(|l| {
        l.push(WsMsg { dir, text, at: js_sys::Date::now(), binary, event });
        if l.len() > MAX_LOG {
            l.drain(..l.len() - MAX_LOG);
        }
    });
}

pub(crate) fn relay_url() -> String {
    crate::api::ws_url().trim_end_matches("/ws").to_string() + "/ws-relay"
}

pub fn disconnect(key: u64) {
    if let Some(c) = CONNS.with(|m| m.borrow_mut().remove(&key)) {
        if let Some((ns, _)) = &c.sio {
            relay_send(&c.ws, &format!("41{}", if ns == "/" { String::new() } else { format!("{ns},") }));
        }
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
    let is_sio = draft.method == SIO;
    let mqtt = draft.method == MQTT;
    let (url, ns) = if mqtt {
        (built.url.clone(), None)
    } else if is_sio {
        match socketio::handshake_url(&built.url, &draft.settings.sio_path) {
            Ok((u, ns)) => (u, Some(ns)),
            Err(e) => return s.error(&e),
        }
    } else {
        (built.url.replacen("http://", "ws://", 1).replacen("https://", "wss://", 1), None)
    };
    if mqtt && !(url.starts_with("mqtt://") || url.starts_with("mqtts://")) {
        return s.error("An MQTT broker URL starts with mqtt:// or mqtts://");
    }
    if !mqtt && !(url.starts_with("ws://") || url.starts_with("wss://")) {
        return s.error("A WebSocket URL starts with ws:// or wss://");
    }
    let shown = if is_sio { built.url.clone() } else { url.clone() };
    let insecure = draft.settings.ssl_verify.map(|v| !v).unwrap_or(s.settings.with_untracked(|x| x.insecure));
    let protocols: Vec<String> = built.headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("sec-websocket-protocol")).flat_map(|(_, v)| v.split(',').map(|p| p.trim().to_string()).collect::<Vec<_>>()).collect();
    let headers: Vec<(String, String)> = built.headers.into_iter().filter(|(k, _)| !k.eq_ignore_ascii_case("sec-websocket-protocol")).collect();
    let Ok(ws) = web_sys::WebSocket::new(&relay_url()) else {
        return s.error("Could not reach the Apiferry server");
    };
    tab.ws_state.set(1);
    push(tab, Dir::Info, format!("Connecting to {shown}"), false);
    let st = &draft.settings;
    let hello = serde_json::json!({ "token": token, "url": url, "headers": headers, "protocols": protocols, "insecure": insecure,
        "client_id": vars.apply(&st.mqtt_client), "username": vars.apply(&st.mqtt_user), "password": vars.apply(&st.mqtt_pass) }).to_string();
    let subs: Vec<String> = st.mqtt_subs.lines().map(|l| vars.apply(l.trim())).filter(|l| !l.is_empty()).collect();
    let qos = st.mqtt_qos;
    let ws2 = ws.clone();
    let on_open = Closure::<dyn FnMut()>::new(move || {
        let _ = ws2.send_with_str(&hello);
    });
    let target = shown;
    let ns2 = ns.clone();
    let ws3 = ws.clone();
    let on_msg = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |e: web_sys::MessageEvent| {
        let Some(raw) = e.data().as_string() else { return };
        let v: serde_json::Value = serde_json::from_str(&raw).unwrap_or_default();
        let str_of = |k: &str| v[k].as_str().unwrap_or("").to_string();
        match v["t"].as_str() {
            Some("open") => {
                if ns2.is_none() {
                    tab.ws_state.set(2);
                }
                if mqtt {
                    push(tab, Dir::Info, format!("Connected to {target}"), false);
                    for t in &subs {
                        let _ = ws3.send_with_str(&serde_json::json!({ "t": "sub", "topic": t, "qos": qos }).to_string());
                    }
                    return;
                }
                let hs: Vec<String> = v["headers"].as_array().into_iter().flatten().filter_map(|h| Some(format!("{}: {}", h[0].as_str()?, h[1].as_str()?))).collect();
                push(tab, Dir::Info, format!("Connected to {target}\n\nHandshake details ({}):\n{}", v["status"], hs.join("\n")), false);
            }
            Some("msg") if ns2.is_some() => on_sio(tab, &ws3, &str_of("text")),
            Some("msg") if mqtt => push_event(tab, Dir::Received, str_of("topic"), str_of("text"), false),
            Some("info") => push(tab, Dir::Info, str_of("msg"), false),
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
    let sio = ns.map(|n| (n, std::cell::Cell::new(0)));
    CONNS.with(|m| m.borrow_mut().insert(tab.key, Conn { ws, sio, _cbs: (on_open, on_msg, on_close) }));
}

/// Send one frame through the relay.
fn relay_send(ws: &web_sys::WebSocket, text: &str) -> bool {
    ws.send_with_str(&serde_json::json!({ "t": "msg", "text": text }).to_string()).is_ok()
}

/// A Socket.IO frame from the server: answer the protocol, log events.
fn on_sio(tab: Tab, ws: &web_sys::WebSocket, text: &str) {
    use socketio::Packet;
    let ns = CONNS.with(|m| m.borrow().get(&tab.key).and_then(|c| c.sio.as_ref().map(|x| x.0.clone()))).unwrap_or_else(|| "/".into());
    match socketio::parse(text) {
        Packet::Open => {
            relay_send(ws, &socketio::connect(&ns));
        }
        Packet::Ping => {
            relay_send(ws, "3");
        }
        Packet::Connect { ns, sid } => {
            tab.ws_state.set(2);
            push(tab, Dir::Info, format!("Connected to namespace {ns} (id {sid})"), false);
        }
        Packet::Event { name, args, id, .. } => {
            push_event(tab, Dir::Received, name, socketio::show_args(&args), false);
            if let Some(id) = id {
                // the server asked for an acknowledgement: send an empty one
                relay_send(ws, &format!("43{}{id}[]", if ns == "/" { String::new() } else { format!("{ns},") }));
            }
        }
        Packet::Ack { id, args, .. } => push_event(tab, Dir::Received, format!("ack {id}"), socketio::show_args(&args), false),
        Packet::ConnectError { message, .. } => {
            push(tab, Dir::Error, format!("Connection refused: {message}"), false);
            tab.ws_state.set(0);
            disconnect(tab.key);
        }
        Packet::Disconnect { ns } => {
            push(tab, Dir::Info, format!("The server closed namespace {ns}"), false);
            tab.ws_state.set(0);
            disconnect(tab.key);
        }
        Packet::Close => {
            tab.ws_state.set(0);
            disconnect(tab.key);
            push(tab, Dir::Info, "Disconnected".into(), false);
        }
        Packet::Binary => push(tab, Dir::Info, "A binary event arrived (binary events are not shown)".into(), false),
        Packet::Other => {}
    }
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
    let (event, ack, json, mqtt) = tab.draft.with_untracked(|d| (d.settings.sio_event.trim().to_string(), d.settings.sio_ack, matches!(&d.body, Body::Raw { lang, .. } if lang == "json"), (d.method == MQTT).then(|| (d.settings.mqtt_qos, d.settings.mqtt_retain))));
    if mqtt.is_some() && event.is_empty() {
        return s.error("Enter the topic to publish to");
    }
    let event = if event.is_empty() { "message".to_string() } else { s.vars_for(&tab).apply(&event) };
    let mut label = String::new();
    let sent = CONNS.with(|m| {
        let m = m.borrow();
        let c = m.get(&tab.key)?;
        Some(match &c.sio {
            Some((ns, next)) => {
                let arg = if json {
                    match serde_json::from_str(&text) {
                        Ok(v) => v,
                        Err(e) => {
                            s.error(&format!("The message is not valid JSON: {e}"));
                            return Some(false);
                        }
                    }
                } else {
                    serde_json::Value::String(text.clone())
                };
                let id = ack.then(|| {
                    next.set(next.get() + 1);
                    next.get()
                });
                label = match id { Some(i) => format!("{event} (ack {i})"), None => event.clone() };
                relay_send(&c.ws, &socketio::event(ns, id, &event, &[arg]))
            }
            None => match mqtt {
                Some((qos, retain)) => {
                    label = event.clone();
                    c.ws.send_with_str(&serde_json::json!({ "t": "msg", "topic": event, "text": text, "qos": qos, "retain": retain }).to_string()).is_ok()
                }
                None => relay_send(&c.ws, &text),
            },
        })
    });
    if sent == Some(true) && tab.ws_state.get_untracked() == 2 {
        push_event(tab, Dir::Sent, label, text, false);
    } else if sent == Some(false) && tab.ws_state.get_untracked() == 2 {
        // not valid JSON: already said so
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

/// Name, comments, changelog and Save: the head of a WebSocket, Socket.IO, MQTT or gRPC request.
#[component]
pub fn ReqHead(tab: Tab) -> impl IntoView {
    let s = store();
    let editable = Memo::new(move |_| s.can_edit_item(tab.item_id.get().as_deref()));
    view! {
            <div class="req-head">
                <div class="crumbs"><span class="crumb current">{move || tab.name.get()}</span></div>
                <div class="head-actions">
                    {crate::collab::comments_button(s, move || tab.item_id.get())}
                    {crate::collab::changelog_button(s, move || tab.item_id.get())}
                    <button class="btn save" disabled=move || !editable.get() on:click=ev_fn(leptos::ev::click, move |_| s.save(tab, false))>
                        <span class="ico">{icon("save")}</span>"Save"
                    </button>
                </div>
            </div>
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
    let kind = draft.with_untracked(|d| d.method.clone());
    let sio = kind == SIO;
    let mqtt = kind == MQTT;
    let named = sio || mqtt;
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
        tab.ws_log.with(|l| l.iter().enumerate().filter(|(_, m)| f.is_empty() || m.text.to_lowercase().contains(&f) || m.event.to_lowercase().contains(&f)).map(|(i, m)| (i, m.clone())).rev().collect::<Vec<_>>())
    });
    view! {
        <div class="request ws-request">
            <crate::wsreq::ReqHead tab=tab />
            <div class="url-bar">
                <span class="method m-other ws-badge" title=if mqtt { "MQTT request" } else if sio { "Socket.IO request" } else { "WebSocket request" }>{if mqtt { "MQTT" } else if sio { "SIO" } else { "WS" }}</span>
                <input class="url ws-url" spellcheck="false" placeholder=if mqtt { "Enter broker URL (mqtt://localhost:1883 or mqtts://)" } else if sio { "Enter URL (http://localhost:3000/namespace)" } else { "Enter URL (ws:// or wss://)" } disabled=rx(move || state.get() != 0)
                    prop:value=rx(move || draft.with(|d| d.url.clone())) on:input=ev_fn(leptos::ev::input, move |ev| set_url(event_target_value(&ev))) on:keydown=ev_fn(leptos::ev::keydown, on_key) />
                <button class="btn send" class:cancel=rx(move || state.get() != 0)
                    on:click=ev_fn(leptos::ev::click, move |_| if state.get_untracked() == 0 { connect(tab) } else { close(tab) })>
                    {move || match state.get() { 0 => "Connect", 1 => "Cancel", _ => "Disconnect" }}
                </button>
            </div>
            <div class="subtabs">
                {[("message", "Message"), ("topics", "Topics"), ("params", "Params"), ("headers", "Headers"), ("settings", "Settings")].into_iter()
                    .filter(move |(id, _)| match *id { "settings" => named, "topics" => mqtt, "params" | "headers" => !mqtt, _ => true }).map(|(id, label)| view! {
                    <button class="subtab" class:active=rx(move || section.get() == id) on:click=ev_fn(leptos::ev::click, move |_| section.set(id))>{label}
                        {move || { let n = draft.with(|d| match id { "params" => d.params.iter().filter(|p| p.enabled && !p.key.is_empty()).count(), "headers" => d.headers.iter().filter(|p| p.enabled && !p.key.is_empty()).count(), _ => 0 }); (n > 0).then(|| view! { <sup class="count">{n}</sup> }) }}
                    </button>
                }).collect_view()}
            </div>
            <div class="section ws-section">
                {move || match section.get() {
                    "topics" => view! {
                        <div class="ws-settings">
                            <label class="field"><span>"Subscribe to"</span>
                                <textarea class="mqtt-subs" rows="4" spellcheck="false" placeholder="sensors/+/temperature\nalerts/#" disabled=readonly() prop:value=rx(move || draft.with(|d| d.settings.mqtt_subs.clone()))
                                    on:input=ev_fn(leptos::ev::input, move |ev| { let v = event_target_value(&ev); draft.update(|d| d.settings.mqtt_subs = v) })></textarea>
                            </label>
                            <p class="muted small">"One topic per line, subscribed to when you connect. + matches one level, # the rest."</p>
                        </div>
                    }.into_any(),
                    "settings" if mqtt => {
                        let text = move |label: &'static str, ph: &'static str, ty: &'static str, get: fn(&ReqSettings) -> String, set: fn(&mut ReqSettings, String)| view! {
                            <label class="field"><span>{label}</span>
                                <input type=ty placeholder=ph spellcheck="false" disabled=readonly() prop:value=rx(move || draft.with(|d| get(&d.settings)))
                                    on:input=ev_fn(leptos::ev::input, move |ev| { let v = event_target_value(&ev); draft.update(|d| set(&mut d.settings, v)) }) />
                            </label>
                        };
                        view! {
                            <div class="ws-settings">
                                {text("Client ID", "apiferry-(random)", "text", |s| s.mqtt_client.clone(), |s, v| s.mqtt_client = v)}
                                {text("Username", "", "text", |s| s.mqtt_user.clone(), |s, v| s.mqtt_user = v)}
                                {text("Password", "", "password", |s| s.mqtt_pass.clone(), |s, v| s.mqtt_pass = v)}
                                <label class="field"><span>"QoS"</span>
                                    <select disabled=readonly() prop:value=rx(move || draft.with(|d| d.settings.mqtt_qos.to_string()))
                                        on:change=ev_fn(leptos::ev::change, move |ev| { let v = event_target_value(&ev).parse().unwrap_or(0); draft.update(|d| d.settings.mqtt_qos = v) })>
                                        <option value="0">"0: at most once"</option><option value="1">"1: at least once"</option><option value="2">"2: exactly once"</option>
                                    </select>
                                </label>
                                <p class="muted small">"MQTT 3.1.1. Username and password may use {{variables}}. QoS applies to subscriptions and to what you publish."</p>
                            </div>
                        }.into_any()
                    }
                    "settings" => view! {
                        <div class="ws-settings">
                            <label class="field"><span>"Handshake path"</span>
                                <input placeholder="/socket.io" disabled=readonly() prop:value=rx(move || draft.with(|d| d.settings.sio_path.clone()))
                                    on:input=ev_fn(leptos::ev::input, move |ev| { let v = event_target_value(&ev); draft.update(|d| d.settings.sio_path = v) }) />
                            </label>
                            <p class="muted small">"The path the Socket.IO server listens on. The URL's path is the namespace. Socket.IO v3 and v4 servers."</p>
                        </div>
                    }.into_any(),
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
                                <When when=rx(move || mqtt)>
                                    <input class="sio-event" placeholder="Topic" title="Topic to publish to" disabled=readonly() prop:value=rx(move || draft.with(|d| d.settings.sio_event.clone()))
                                        on:input=ev_fn(leptos::ev::input, move |ev| { let v = event_target_value(&ev); draft.update(|d| d.settings.sio_event = v) }) />
                                    <label class="sio-ack small" title="The broker keeps the last retained message for new subscribers">
                                        <input type="checkbox" disabled=readonly() prop:checked=rx(move || draft.with(|d| d.settings.mqtt_retain))
                                            on:change=ev_fn(leptos::ev::change, move |ev| { let v = event_target_checked(&ev); draft.update(|d| d.settings.mqtt_retain = v) }) />"Retain"
                                    </label>
                                </When>
                                <When when=rx(move || sio)>
                                    <input class="sio-event" placeholder="message" title="Event name" disabled=readonly() prop:value=rx(move || draft.with(|d| d.settings.sio_event.clone()))
                                        on:input=ev_fn(leptos::ev::input, move |ev| { let v = event_target_value(&ev); draft.update(|d| d.settings.sio_event = v) }) />
                                    <label class="sio-ack small" title="Ask the server to acknowledge this event">
                                        <input type="checkbox" disabled=readonly() prop:checked=rx(move || draft.with(|d| d.settings.sio_ack))
                                            on:change=ev_fn(leptos::ev::change, move |ev| { let v = event_target_checked(&ev); draft.update(|d| d.settings.sio_ack = v) }) />"Ack"
                                    </label>
                                </When>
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
                                        {(!m.event.is_empty()).then(|| view! { <span class="ws-event">{m.event.clone()}</span> })}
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
