//! Requests that aren't plain HTTP: WebSocket, Socket.IO, MQTT and Server-Sent Events (connections
//! that stay open), gRPC calls, and GraphQL schemas. They are saved like any request and told apart
//! by their method, as the web app does: "WS", "SIO", "MQTT", "GRPC", plus "SSE" here.
//!
//! Each connection runs as one task on the app's tokio runtime and talks to the UI through a small
//! inbox ([`Sink`]): the task adds events, and wakes the window only if the inbox was empty, so a
//! busy stream costs one repaint per frame at most and an idle one costs nothing. The inbox and
//! the message log are both capped.
pub mod graphql;
pub mod grpc;
pub mod hex;
pub mod log;
pub mod mqtt;
pub mod sse;
pub mod tls;
pub mod ws;

use crate::net::Net;
use crate::state::{now_ms, State, Tab};
use apiferry_core::resolve::build_request;
use apiferry_core::{Auth, Body, RequestData};
pub use log::{Dir, DirFilter, Log, Msg, Payload};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// The kinds of request this module handles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ws,
    Sio,
    Mqtt,
    Sse,
    Grpc,
}

impl Kind {
    /// Every kind, in the order of the New menu.
    pub const ALL: [Kind; 5] = [Kind::Ws, Kind::Sio, Kind::Grpc, Kind::Mqtt, Kind::Sse];

    /// The kind a saved method stands for (None: an HTTP request).
    pub fn of(method: &str) -> Option<Kind> {
        Some(match method {
            "WS" => Kind::Ws,
            "SIO" => Kind::Sio,
            "MQTT" => Kind::Mqtt,
            "SSE" => Kind::Sse,
            "GRPC" => Kind::Grpc,
            _ => return None,
        })
    }

    /// The method it is saved with.
    pub fn method(self) -> &'static str {
        match self {
            Kind::Ws => "WS",
            Kind::Sio => "SIO",
            Kind::Mqtt => "MQTT",
            Kind::Sse => "SSE",
            Kind::Grpc => "GRPC",
        }
    }

    /// Its everyday name.
    pub fn label(self) -> &'static str {
        match self {
            Kind::Ws => "WebSocket",
            Kind::Sio => "Socket.IO",
            Kind::Mqtt => "MQTT",
            Kind::Sse => "Server-Sent Events",
            Kind::Grpc => "gRPC",
        }
    }

    /// One line for the New menu.
    pub fn hint(self) -> &'static str {
        match self {
            Kind::Ws => "Connect, send and receive messages",
            Kind::Sio => "Emit and listen to Socket.IO events",
            Kind::Mqtt => "Publish and subscribe to a broker's topics",
            Kind::Sse => "Watch a stream of server events live",
            Kind::Grpc => "Call a gRPC service's methods",
        }
    }

    /// Its icon.
    pub fn icon(self) -> &'static str {
        match self {
            Kind::Ws | Kind::Sio => "ws",
            Kind::Mqtt => "mqtt",
            Kind::Sse => "lightning",
            Kind::Grpc => "grpc",
        }
    }

    /// A new, empty request of this kind.
    pub fn new_request(self) -> RequestData {
        let body = match self {
            Kind::Grpc => Body::Raw {
                text: "{}".into(),
                lang: "json".into(),
            },
            Kind::Sse => Body::None,
            _ => Body::Raw {
                text: String::new(),
                lang: "text".into(),
            },
        };
        RequestData {
            method: self.method().into(),
            body,
            ..RequestData::default()
        }
    }

    /// The hint in an empty URL box.
    pub fn url_hint(self) -> &'static str {
        match self {
            Kind::Ws => "Enter URL (ws:// or wss://)",
            Kind::Sio => "Enter URL (http://localhost:3000/namespace)",
            Kind::Mqtt => "Enter broker URL (mqtt://localhost:1883 or mqtts://)",
            Kind::Sse => "Enter URL of the event stream (http:// or https://)",
            Kind::Grpc => "Enter server URL (localhost:50051, or grpcs:// for TLS)",
        }
    }
}

/// A new GraphQL request (an HTTP POST with a GraphQL body).
pub fn new_graphql() -> RequestData {
    RequestData {
        method: "POST".into(),
        body: Body::GraphQl {
            query: String::new(),
            variables: String::new(),
        },
        ..RequestData::default()
    }
}

/// Where a connection is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Closed,
    Connecting,
    Open,
}

/// What the UI asks a connection to do.
#[derive(Debug)]
pub enum Out {
    Text(String),
    Binary(Vec<u8>),
    /// MQTT: publish to a topic.
    Publish {
        topic: String,
        payload: Vec<u8>,
        qos: u8,
        retain: bool,
    },
    /// MQTT: subscribe while connected.
    Subscribe {
        topic: String,
        qos: u8,
    },
    /// MQTT: stop a subscription.
    Unsubscribe(String),
    /// End the connection politely.
    Close,
}

/// What a connection tells the UI.
#[derive(Debug)]
pub enum Ev {
    /// Connected. `status` and `headers` are the handshake's; `note` goes to the log.
    Opened {
        status: u16,
        headers: Vec<(String, String)>,
        note: String,
    },
    Msg(Msg),
    Info(String),
    /// Failed: the connection is over.
    Error(String),
    /// Ended (by either side): the reason goes to the log.
    Closed(String),
    /// A gRPC call finished.
    GrpcDone(grpc::Done),
}

/// How many events wait for the UI at most; past that the oldest messages are dropped.
const INBOX_CAP: usize = log::MAX_MESSAGES;

#[derive(Default)]
struct Inbox {
    q: Mutex<VecDeque<Ev>>,
    /// A wake-up is already on its way to the UI.
    woke: AtomicBool,
    dropped: AtomicU64,
}

/// The sending end of a connection's inbox (cheap to clone).
#[derive(Clone)]
pub struct Sink {
    inbox: Arc<Inbox>,
    net: Option<Net>,
    key: u64,
    id: u64,
}

impl Sink {
    fn new(net: Option<Net>, key: u64, id: u64) -> Sink {
        Sink {
            inbox: Arc::default(),
            net,
            key,
            id,
        }
    }

    /// Hand an event to the UI. Wakes the window once per batch.
    pub fn emit(&self, ev: Ev) {
        {
            let mut q = self.inbox.q.lock().unwrap_or_else(|e| e.into_inner());
            if q.len() >= INBOX_CAP {
                if let Some(i) = q.iter().position(|e| matches!(e, Ev::Msg(_))) {
                    q.remove(i);
                    self.inbox.dropped.fetch_add(1, Ordering::Relaxed);
                }
            }
            q.push_back(ev);
        }
        if !self.inbox.woke.swap(true, Ordering::AcqRel) {
            if let Some(net) = &self.net {
                let (sink, key, id) = (self.clone(), self.key, self.id);
                net.post(move |st: &mut State| {
                    let (evs, dropped) = sink.take();
                    st.proto.apply(key, id, evs, dropped);
                });
            }
        }
    }

    /// Everything waiting, and how many messages were dropped meanwhile.
    fn take(&self) -> (Vec<Ev>, u64) {
        self.inbox.woke.store(false, Ordering::Release);
        let evs = std::mem::take(&mut *self.inbox.q.lock().unwrap_or_else(|e| e.into_inner()));
        (evs.into(), self.inbox.dropped.swap(0, Ordering::Relaxed))
    }

    /// A received message.
    pub fn msg(&self, label: impl Into<String>, body: Payload) {
        self.emit(Ev::Msg(Msg::new(Dir::Received, label, body)));
    }
}

/// An open connection: its outbox and its task (stopped when this is dropped).
struct Conn {
    tx: tokio::sync::mpsc::UnboundedSender<Out>,
    task: tokio::task::AbortHandle,
}

impl Drop for Conn {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Counters and handshake details for "Connection info".
#[derive(Clone, Debug, Default)]
pub struct Info {
    pub url: String,
    pub status: u16,
    pub headers: Vec<(String, String)>,
    /// Unix ms; 0 when not connected yet.
    pub opened_at: u64,
    pub closed_at: u64,
    /// (messages, bytes)
    pub sent: (u64, u64),
    pub received: (u64, u64),
}

/// UI-only state of a request tab of this module (kept with the session, freed with the tab).
#[derive(Default)]
pub struct View {
    /// Selected sub-tab.
    pub section: usize,
    /// Search in the message log.
    pub filter: String,
    pub dirs: DirFilter,
    /// The message shown in full below the list.
    pub selected: Option<u64>,
    /// Tidy text of the selected message: (id, text).
    pub detail: Option<(u64, String)>,
    /// Name typed for "Save message".
    pub save_name: String,
    /// Topic typed in the Topics tab (MQTT).
    pub topic: String,
    /// Search results: (log version, query, filter) → ids.
    pub found: Option<(u64, String, DirFilter, Arc<Vec<u64>>)>,
    /// The response half shows: 0 messages, 1 connection info (2 trailers for gRPC).
    pub pane: usize,
}

impl View {
    /// Ids of the messages to list, cached until the log or the search changes.
    pub fn found(&mut self, log: &Log) -> Arc<Vec<u64>> {
        if let Some((v, q, d, ids)) = &self.found {
            if *v == log.version() && *q == self.filter && *d == self.dirs {
                return ids.clone();
            }
        }
        let ids = Arc::new(log.matching(&self.filter, self.dirs));
        self.found = Some((log.version(), self.filter.clone(), self.dirs, ids.clone()));
        ids
    }
}

/// One tab's connection, log and view state.
#[derive(Default)]
pub struct Session {
    pub status: Status,
    pub log: Log,
    pub info: Info,
    pub view: View,
    pub grpc: grpc::GrpcState,
    pub gql: graphql::GqlState,
    conn: Option<Conn>,
    conn_id: u64,
    /// Socket.IO: the namespace joined and the last acknowledgement id used.
    sio_ns: String,
    sio_ack: u64,
}

impl Session {
    fn note(&mut self, dir: Dir, text: impl Into<String>) {
        self.log.push(Msg::text(dir, "", text));
    }

    fn ended(&mut self) {
        self.status = Status::Closed;
        self.conn = None;
        self.info.closed_at = now_ms();
        self.grpc.calling = false;
    }

    fn on(&mut self, ev: Ev) {
        match ev {
            Ev::Opened { status, headers, note } => {
                self.status = Status::Open;
                self.info.status = status;
                self.info.headers = headers;
                self.info.opened_at = now_ms();
                self.note(Dir::Info, note);
            }
            Ev::Msg(m) => {
                let n = m.body.len() as u64;
                match m.dir {
                    Dir::Sent => self.info.sent = (self.info.sent.0 + 1, self.info.sent.1 + n),
                    Dir::Received => self.info.received = (self.info.received.0 + 1, self.info.received.1 + n),
                    _ => {}
                }
                self.log.push(m);
            }
            Ev::Info(t) => self.note(Dir::Info, t),
            Ev::Error(t) => {
                self.note(Dir::Error, t);
                self.ended();
            }
            Ev::Closed(t) => {
                self.note(Dir::Info, t);
                self.ended();
            }
            Ev::GrpcDone(d) => {
                self.info.headers = d.headers.clone();
                self.grpc.done = Some(d);
                self.ended();
            }
        }
    }
}

/// Every tab's session, plus what is shared between tabs (GraphQL schemas, gRPC services).
#[derive(Default)]
pub struct Sessions {
    map: HashMap<u64, Session>,
    next_id: u64,
    /// GraphQL schemas fetched this run, by URL as written.
    pub schemas: HashMap<String, Arc<apiferry_core::graphql::Schema>>,
    /// gRPC services read this run, by URL and service definition.
    pub services: HashMap<String, Arc<grpc::Service>>,
}

impl Sessions {
    /// A tab's session, made on first use.
    pub fn entry(&mut self, key: u64) -> &mut Session {
        self.map.entry(key).or_default()
    }

    /// Where a tab's connection is.
    pub fn status(&self, key: u64) -> Status {
        self.map.get(&key).map(|s| s.status).unwrap_or_default()
    }

    /// Let go of the sessions of tabs that were closed (their connections close with them).
    /// Called once per frame; nearly free when there are none.
    pub fn retain_open(&mut self, tabs: &[Tab]) {
        if self.map.len() > tabs.len() || self.map.keys().any(|k| !tabs.iter().any(|t| t.key == *k)) {
            self.map.retain(|k, _| tabs.iter().any(|t| t.key == *k));
        }
    }

    /// Events from connection `id` of tab `key`. Late events of an older connection are dropped.
    fn apply(&mut self, key: u64, id: u64, evs: Vec<Ev>, dropped: u64) {
        let Some(s) = self.map.get_mut(&key) else { return };
        if s.conn_id != id {
            return;
        }
        if dropped > 0 {
            s.log.dropped += dropped;
        }
        for ev in evs {
            s.on(ev);
        }
    }

    /// Start a new connection for tab `key` (dropping any old one); its events come through the sink.
    fn start(&mut self, net: &Net, key: u64, url: String) -> Sink {
        self.next_id += 1;
        let id = self.next_id;
        let s = self.entry(key);
        s.conn = None;
        s.conn_id = id;
        s.status = Status::Connecting;
        s.info = Info { url, ..Info::default() };
        Sink::new(Some(net.clone()), key, id)
    }
}

/// Spawn a connection task and keep its handle with the session.
fn spawn<F>(st: &mut State, key: u64, url: String, run: impl FnOnce(Sink, tokio::sync::mpsc::UnboundedReceiver<Out>) -> F)
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    let net = st.net.clone();
    let sink = st.proto.start(&net, key, url);
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Out>();
    let task = net.rt().spawn(run(sink, rx));
    st.proto.entry(key).conn = Some(Conn {
        tx,
        task: task.abort_handle(),
    });
}

/// Wait until the UI asks a connection to stop (or goes away). Other requests are ignored.
async fn stop_asked(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Out>) {
    while let Some(o) = rx.recv().await {
        if matches!(o, Out::Close) {
            return;
        }
    }
}

/// The message composer's text.
pub fn message_text(d: &RequestData) -> &str {
    match &d.body {
        Body::Raw { text, .. } => text,
        _ => "",
    }
}

/// The composer's format: "text", "json" or "hex".
pub fn message_lang(d: &RequestData) -> &str {
    match &d.body {
        Body::Raw { lang, .. } => lang,
        _ => "text",
    }
}

/// Is "Check SSL certificates" off for this request?
fn insecure(st: &State, d: &RequestData) -> bool {
    d.settings.ssl_verify.map(|v| !v).unwrap_or(st.settings.insecure)
}

/// Connect a tab (or invoke, for gRPC).
pub fn connect(st: &mut State, key: u64) {
    let Some(t) = st.tab(key) else { return };
    let Some(kind) = Kind::of(&t.draft.method) else { return };
    if kind == Kind::Grpc {
        return grpc::invoke(st, key);
    }
    if t.draft.url.trim().is_empty() {
        return st.error("Enter a URL first.");
    }
    let draft = t.draft.clone();
    let item_id = t.item_id.clone();
    let vars = st.vars_for(item_id.as_deref());
    // as in Postman, only Server-Sent Events (plain HTTP) use the request's auth
    let auth = if kind == Kind::Sse {
        st.auth_for(item_id.as_deref(), &draft)
    } else {
        Auth::None
    };
    let built = build_request(
        &RequestData {
            body: Body::None,
            ..draft.clone()
        },
        &auth,
        &vars,
    );
    let insecure = insecure(st, &draft);
    let url = built.url.clone();
    match kind {
        Kind::Ws | Kind::Sio => {
            let plan = match ws::plan(
                &url,
                built.headers,
                insecure,
                (kind == Kind::Sio).then_some(draft.settings.sio_path.as_str()),
            ) {
                Ok(p) => p,
                Err(e) => return st.error(e),
            };
            st.proto.entry(key).sio_ns = plan.sio_ns.clone().unwrap_or_default();
            st.proto.entry(key).sio_ack = 0;
            note_connecting(st, key, &url);
            spawn(st, key, url, |sink, rx| ws::run(plan, rx, sink));
        }
        Kind::Mqtt => {
            let s = &draft.settings;
            let plan = mqtt::Plan {
                url: vars.apply(draft.url.trim()),
                client_id: vars.apply(s.mqtt_client.trim()),
                user: vars.apply(&s.mqtt_user),
                pass: vars.apply(&s.mqtt_pass),
                subs: s
                    .mqtt_subs
                    .lines()
                    .map(|l| vars.apply(l.trim()))
                    .filter(|l| !l.is_empty())
                    .collect(),
                qos: s.mqtt_qos.min(2),
                insecure,
            };
            if !mqtt::is_mqtt(&plan.url) {
                return st.error("An MQTT broker URL starts with mqtt:// or mqtts://");
            }
            let shown = plan.url.clone();
            note_connecting(st, key, &shown);
            spawn(st, key, shown, |sink, rx| mqtt::run(plan, rx, sink));
        }
        Kind::Sse => {
            if !(url.starts_with("http://") || url.starts_with("https://")) {
                return st.error("An event stream URL starts with http:// or https://");
            }
            let plan = sse::Plan {
                url: url.clone(),
                headers: built.headers,
                insecure,
            };
            note_connecting(st, key, &url);
            spawn(st, key, url, |sink, rx| sse::run(plan, rx, sink));
        }
        Kind::Grpc => {}
    }
}

fn note_connecting(st: &mut State, key: u64, url: &str) {
    st.proto.entry(key).note(Dir::Info, format!("Connecting to {url}"));
}

/// Disconnect (or stop connecting, or cancel a gRPC call).
pub fn disconnect(st: &mut State, key: u64) {
    let s = st.proto.entry(key);
    match s.status {
        Status::Open => {
            let sent = s.conn.as_ref().map(|c| c.tx.send(Out::Close).is_ok()).unwrap_or(false);
            if !sent {
                s.note(Dir::Info, "Disconnected");
                s.ended();
            }
        }
        Status::Connecting => {
            s.conn_id = 0; // late events are dropped
            s.note(Dir::Info, if s.grpc.calling { "Call cancelled" } else { "Stopped connecting" });
            s.ended();
        }
        Status::Closed => {}
    }
}

/// Send the composer's message ({{variables}} filled in) on an open connection.
pub fn send_message(st: &mut State, key: u64) {
    let Some(t) = st.tab(key) else { return };
    let Some(kind) = Kind::of(&t.draft.method) else { return };
    let vars = st.vars_for(t.item_id.as_deref());
    let d = &t.draft;
    let text = vars.apply(message_text(d));
    let lang = message_lang(d).to_string();
    let event = vars.apply(d.settings.sio_event.trim());
    let (ack, qos, retain) = (d.settings.sio_ack, d.settings.mqtt_qos.min(2), d.settings.mqtt_retain);
    if st.proto.status(key) != Status::Open {
        return st.error("Connect first, then send messages.");
    }
    let s = st.proto.entry(key);
    let built = match compose(kind, &text, &lang, &event, ack, qos, retain, &s.sio_ns, &mut s.sio_ack) {
        Ok(b) => b,
        Err(e) => return st.error(e),
    };
    let Some((out, shown)) = built else { return };
    let s = st.proto.entry(key);
    let ok = s.conn.as_ref().map(|c| c.tx.send(out).is_ok()).unwrap_or(false);
    if ok {
        s.on(Ev::Msg(shown));
    } else {
        st.error("The connection is closed.");
    }
}

/// Turn the composer into what goes on the wire, and the log entry for it. None: nothing to send.
#[allow(clippy::too_many_arguments)]
fn compose(
    kind: Kind,
    text: &str,
    lang: &str,
    event: &str,
    ack: bool,
    qos: u8,
    retain: bool,
    sio_ns: &str,
    sio_ack: &mut u64,
) -> Result<Option<(Out, Msg)>, String> {
    if text.is_empty() && kind != Kind::Mqtt {
        return Ok(None);
    }
    let payload = |text: &str| -> Result<Payload, String> {
        if lang == "hex" {
            hex::decode(text)
                .map(Payload::Binary)
                .map_err(|e| format!("The message is not valid hex: {e}"))
        } else {
            Ok(Payload::Text(text.to_string()))
        }
    };
    Ok(Some(match kind {
        Kind::Ws => match payload(text)? {
            Payload::Binary(b) => (Out::Binary(b.clone()), Msg::new(Dir::Sent, "", Payload::Binary(b))),
            Payload::Text(t) => (Out::Text(t.clone()), Msg::text(Dir::Sent, "", t)),
        },
        Kind::Sio => {
            let arg = if lang == "json" {
                serde_json::from_str(text).map_err(|e| format!("The message is not valid JSON: {e}"))?
            } else {
                serde_json::Value::String(text.to_string())
            };
            let name = if event.is_empty() { "message" } else { event };
            let id = ack.then(|| {
                *sio_ack += 1;
                *sio_ack
            });
            let label = match id {
                Some(i) => format!("{name} (ack {i})"),
                None => name.to_string(),
            };
            let frame = apiferry_core::socketio::event(sio_ns, id, name, &[arg]);
            (Out::Text(frame), Msg::text(Dir::Sent, label, text))
        }
        Kind::Mqtt => {
            if event.is_empty() {
                return Err("Enter the topic to publish to.".into());
            }
            if event.contains(['+', '#']) {
                return Err("Publishing needs a topic without wildcards (+ or #).".into());
            }
            let body = payload(text)?;
            let bytes = match &body {
                Payload::Binary(b) => b.clone(),
                Payload::Text(t) => t.as_bytes().to_vec(),
            };
            let out = Out::Publish {
                topic: event.to_string(),
                payload: bytes,
                qos,
                retain,
            };
            (out, Msg::new(Dir::Sent, event, body))
        }
        Kind::Sse | Kind::Grpc => return Ok(None),
    }))
}

/// MQTT: subscribe to (or stop) a topic while connected.
pub fn subscribe(st: &mut State, key: u64, topic: String, on: bool) {
    let qos = st.tab(key).map(|t| t.draft.settings.mqtt_qos.min(2)).unwrap_or(0);
    let s = st.proto.entry(key);
    let out = if on {
        Out::Subscribe { topic, qos }
    } else {
        Out::Unsubscribe(topic)
    };
    if !s.conn.as_ref().map(|c| c.tx.send(out).is_ok()).unwrap_or(false) {
        st.error("Connect first.");
    }
}

/// Ctrl+Enter: connect, or send when connected (invoke for gRPC).
pub fn primary(st: &mut State, key: u64) {
    let kind = st.tab(key).and_then(|t| Kind::of(&t.draft.method));
    match (kind, st.proto.status(key)) {
        (Some(Kind::Grpc), Status::Closed) => grpc::invoke(st, key),
        (Some(_), Status::Closed) => connect(st, key),
        (Some(Kind::Sse | Kind::Grpc), _) => {}
        (Some(_), Status::Open) => send_message(st, key),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_round_trip_through_methods() {
        for k in Kind::ALL {
            assert_eq!(Kind::of(k.method()), Some(k));
            assert_eq!(Kind::of(&k.new_request().method), Some(k));
        }
        assert_eq!(Kind::of("GET"), None);
        assert!(matches!(new_graphql().body, Body::GraphQl { .. }));
    }

    #[test]
    fn composer_builds_frames() {
        let mut ack = 0;
        let (out, msg) = compose(Kind::Ws, "de ad", "hex", "", false, 0, false, "", &mut ack)
            .unwrap()
            .unwrap();
        assert!(matches!(out, Out::Binary(ref b) if b == &[0xde, 0xad]));
        assert_eq!(msg.body, Payload::Binary(vec![0xde, 0xad]));
        assert!(compose(Kind::Ws, "xyz", "hex", "", false, 0, false, "", &mut ack).is_err());
        assert!(compose(Kind::Ws, "", "text", "", false, 0, false, "", &mut ack).unwrap().is_none());
        let (out, msg) = compose(Kind::Sio, "{\"a\":1}", "json", "chat", true, 0, false, "/admin", &mut ack)
            .unwrap()
            .unwrap();
        assert!(matches!(out, Out::Text(ref t) if t == "42/admin,1[\"chat\",{\"a\":1}]"));
        assert_eq!(msg.label, "chat (ack 1)");
        assert!(compose(Kind::Sio, "{bad", "json", "", false, 0, false, "/", &mut ack).is_err());
        assert!(compose(Kind::Mqtt, "hi", "text", "", false, 0, false, "", &mut ack).is_err());
        assert!(compose(Kind::Mqtt, "hi", "text", "a/#", false, 0, false, "", &mut ack).is_err());
        let (out, _) = compose(Kind::Mqtt, "hi", "text", "a/b", false, 1, true, "", &mut ack)
            .unwrap()
            .unwrap();
        assert!(matches!(out, Out::Publish { ref topic, qos: 1, retain: true, .. } if topic == "a/b"));
    }

    #[test]
    fn events_update_the_session_and_late_ones_are_dropped() {
        let mut all = Sessions::default();
        let sink = Sink::new(None, 7, 1);
        all.entry(7).conn_id = 1;
        sink.emit(Ev::Opened {
            status: 101,
            headers: vec![("upgrade".into(), "websocket".into())],
            note: "Connected".into(),
        });
        sink.msg("", Payload::Text("hello".into()));
        let (evs, dropped) = sink.take();
        all.apply(7, 1, evs, dropped);
        let s = all.entry(7);
        assert_eq!(s.status, Status::Open);
        assert_eq!(s.info.received, (1, 5));
        assert_eq!(s.log.len(), 2);
        // an older connection's events don't touch the new one
        all.apply(7, 0, vec![Ev::Closed("old".into())], 0);
        assert_eq!(all.status(7), Status::Open);
        all.apply(7, 1, vec![Ev::Closed("bye".into())], 0);
        assert_eq!(all.status(7), Status::Closed);
    }

    #[test]
    fn inbox_is_capped_but_keeps_status_events() {
        let sink = Sink::new(None, 1, 1);
        sink.emit(Ev::Opened {
            status: 101,
            headers: vec![],
            note: String::new(),
        });
        for i in 0..INBOX_CAP + 10 {
            sink.msg("", Payload::Text(i.to_string()));
        }
        let (evs, dropped) = sink.take();
        assert_eq!(evs.len(), INBOX_CAP);
        assert_eq!(dropped, 11);
        assert!(matches!(evs[0], Ev::Opened { .. }));
    }
}
