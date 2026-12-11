//! gRPC calls, made straight from this PC over HTTP/2 (hyper, already in the build). The service
//! is read from the request's `.proto` text, or asked of the server through server reflection;
//! `apiferry_core::proto` turns JSON into protobuf and back. Unary, server streaming (each answer
//! shown as it arrives), client streaming and bidirectional calls (a JSON array is sent as one
//! message per element).
use super::{Dir, Ev, Msg, Out, Payload, Sink, Status};
use crate::state::State;
use apiferry_core::proto::{self, Schema};
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper_util::rt::{TokioExecutor, TokioIo};
use serde_json::Value;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedReceiver;

/// Where to call.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub tls: bool,
    pub host: String,
    pub port: u16,
}

/// grpc://host:port, grpcs://, http(s):// or plain host:port (plain text, like most local services).
pub fn target(url: &str) -> Result<Target, String> {
    let u = url.trim();
    let (tls, rest) = match u.strip_prefix("grpcs://").or_else(|| u.strip_prefix("https://")) {
        Some(r) => (true, r),
        None => (false, u.strip_prefix("grpc://").or_else(|| u.strip_prefix("http://")).unwrap_or(u)),
    };
    let hostport = rest.split('/').next().unwrap_or("");
    if hostport.is_empty() {
        return Err("Enter the server address, e.g. localhost:50051".into());
    }
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) if !p.contains(']') => (
            h.trim_matches(['[', ']']).to_string(),
            p.parse().map_err(|_| format!("\"{p}\" is not a port number"))?,
        ),
        _ => (hostport.trim_matches(['[', ']']).to_string(), if tls { 443 } else { 80 }),
    };
    Ok(Target { tls, host, port })
}

/// The URL with TLS turned on or off (the TLS switch next to the URL).
pub fn with_tls(url: &str, on: bool) -> String {
    let u = url.trim();
    let rest = ["grpcs://", "https://", "grpc://", "http://"]
        .iter()
        .find_map(|p| u.strip_prefix(p))
        .unwrap_or(u);
    if on {
        format!("grpcs://{rest}")
    } else {
        rest.to_string()
    }
}

/// One method, as the picker shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct MethodInfo {
    /// "package.Service/Method"
    pub name: String,
    pub client_streaming: bool,
    pub server_streaming: bool,
    pub input: String,
    pub output: String,
}

impl MethodInfo {
    /// "unary", "server streaming"...
    pub fn shape(&self) -> &'static str {
        match (self.client_streaming, self.server_streaming) {
            (false, false) => "unary",
            (false, true) => "server streaming",
            (true, false) => "client streaming",
            (true, true) => "bidirectional streaming",
        }
    }
}

/// A service definition that was read: its schema and methods.
#[derive(Debug)]
pub struct Service {
    pub schema: Schema,
    pub methods: Vec<MethodInfo>,
}

impl Service {
    fn new(schema: Schema) -> Service {
        let methods = schema
            .services
            .iter()
            .flat_map(|s| {
                s.methods.iter().map(move |m| MethodInfo {
                    name: format!("{}/{}", s.name, m.name),
                    client_streaming: m.client_streaming,
                    server_streaming: m.server_streaming,
                    input: m.input.clone(),
                    output: m.output.clone(),
                })
            })
            .collect();
        Service { schema, methods }
    }

    /// An example message for a method, with every field (JSON, tidy).
    pub fn example(&self, method: &str) -> Option<String> {
        let m = self.methods.iter().find(|m| m.name == method)?;
        let v = self.schema.example(&m.input);
        let v = if m.client_streaming { Value::Array(vec![v]) } else { v };
        serde_json::to_string_pretty(&v).ok()
    }
}

/// How a call ended.
#[derive(Debug, Clone, Default)]
pub struct Done {
    pub status: i64,
    pub message: String,
    pub headers: Vec<(String, String)>,
    pub trailers: Vec<(String, String)>,
    pub time_ms: u64,
}

impl Done {
    /// "0 OK", "5 NOT_FOUND"...
    pub fn status_text(&self) -> String {
        format!("{} {}", self.status, status_name(self.status))
    }
}

/// A gRPC tab's state.
#[derive(Default)]
pub struct GrpcState {
    /// The service read for the current URL and definition.
    pub service: Option<Arc<Service>>,
    /// What `service` was read for.
    pub service_key: String,
    pub loading: bool,
    pub load_error: Option<String>,
    /// The last URL and definition reading was tried for (not retried by itself).
    pub tried: String,
    pub calling: bool,
    pub done: Option<Done>,
    /// When the running call started.
    pub started: Option<Instant>,
}

/// The key a service is cached under.
fn service_key(url: &str, proto: &str) -> String {
    format!("{}\n{}", url.trim(), proto.trim())
}

/// Read the service (from the .proto text, or by reflection) for tab `key`. `quiet`: no error toast.
pub fn load_methods(st: &mut State, key: u64, quiet: bool) {
    let Some(t) = st.tab(key) else { return };
    let vars = st.vars_for(t.item_id.as_deref());
    let url = vars.apply(t.draft.url.trim());
    let proto_text = t.draft.settings.grpc_proto.clone();
    let insecure = super::insecure(st, &t.draft);
    let metadata = metadata(&t.draft.headers, &vars);
    let timeout = timeout_of(t.draft.settings.timeout_ms, false);
    if url.is_empty() && proto_text.trim().is_empty() {
        if !quiet {
            st.error("Enter the server URL (for reflection) or add a .proto file under Service definition.");
        }
        return;
    }
    let skey = service_key(&url, &proto_text);
    let cached = st.proto.services.get(&skey).cloned();
    let g = &mut st.proto.entry(key).grpc;
    if g.service.is_some() && g.service_key == skey {
        return;
    }
    if let Some(s) = cached {
        g.service = Some(s);
        g.service_key = skey;
        g.load_error = None;
        return;
    }
    if g.loading || (quiet && g.tried == skey) {
        return;
    }
    g.tried = skey.clone();
    g.loading = true;
    let work = async move { read_service(&url, &proto_text, insecure, &metadata, timeout).await };
    st.net.run(work, move |st, res: Result<Service, String>| {
        let g = &mut st.proto.entry(key).grpc;
        g.loading = false;
        match res {
            Ok(s) => {
                let s = Arc::new(s);
                g.service = Some(s.clone());
                g.service_key = skey.clone();
                g.load_error = None;
                st.proto.services.insert(skey, s);
            }
            Err(e) => {
                g.load_error = Some(e.clone());
                if !quiet {
                    st.error(e);
                }
            }
        }
    });
}

/// Forget the read service (Refresh), then read it again.
pub fn reload_methods(st: &mut State, key: u64) {
    if let Some(t) = st.tab(key) {
        let url = st.vars_for(t.item_id.as_deref()).apply(t.draft.url.trim());
        let skey = service_key(&url, &t.draft.settings.grpc_proto);
        st.proto.services.remove(&skey);
    }
    let g = &mut st.proto.entry(key).grpc;
    g.service = None;
    g.service_key.clear();
    g.tried.clear();
    load_methods(st, key, false);
}

fn metadata(headers: &[apiferry_core::KV], vars: &apiferry_core::resolve::Vars) -> Vec<(String, String)> {
    headers
        .iter()
        .filter(|h| h.enabled && !h.key.trim().is_empty())
        .map(|h| (vars.apply(h.key.trim()), vars.apply(&h.value)))
        .collect()
}

/// The deadline: the request's timeout; otherwise 30 s, or none for streaming calls.
fn timeout_of(ms: Option<u64>, streaming: bool) -> Option<Duration> {
    match ms {
        Some(ms) if ms > 0 => Some(Duration::from_millis(ms.min(3_600_000))),
        _ if streaming => None,
        _ => Some(Duration::from_secs(30)),
    }
}

/// Everything a call needs, worked out on the UI thread.
struct CallPlan {
    url: String,
    proto: String,
    method: String,
    message: Value,
    metadata: Vec<(String, String)>,
    insecure: bool,
    timeout_ms: Option<u64>,
    service: Option<Arc<Service>>,
}

/// Invoke the chosen method with the message in the editor.
pub fn invoke(st: &mut State, key: u64) {
    if st.proto.status(key) != Status::Closed {
        return;
    }
    let Some(t) = st.tab(key) else { return };
    let vars = st.vars_for(t.item_id.as_deref());
    let d = &t.draft;
    if d.settings.grpc_method.trim().is_empty() {
        return st.error("Choose a method first.");
    }
    let text = vars.apply(super::message_text(d));
    let message: Value = if text.trim().is_empty() {
        Value::Object(Default::default())
    } else {
        match serde_json::from_str(&text) {
            Ok(v) => v,
            Err(e) => return st.error(format!("The message is not valid JSON: {e}")),
        }
    };
    let url = vars.apply(d.url.trim());
    let skey = service_key(&url, &d.settings.grpc_proto);
    let plan = CallPlan {
        url: url.clone(),
        proto: d.settings.grpc_proto.clone(),
        method: d.settings.grpc_method.trim().to_string(),
        message,
        metadata: metadata(&d.headers, &vars),
        insecure: super::insecure(st, d),
        timeout_ms: d.settings.timeout_ms,
        service: st.proto.services.get(&skey).cloned(),
    };
    let method = plan.method.clone();
    {
        let s = st.proto.entry(key);
        s.grpc.calling = true;
        s.grpc.done = None;
        s.grpc.started = Some(Instant::now());
        s.view.pane = 0;
        s.log.clear();
        s.info = super::Info::default();
        s.note(Dir::Info, format!("Calling {method} on {url}"));
    }
    super::spawn(st, key, url, |sink, rx| call(plan, rx, sink));
}

/// The call's task.
async fn call(plan: CallPlan, mut rx: UnboundedReceiver<Out>, sink: Sink) {
    let started = Instant::now();
    let work = async {
        let t = target(&plan.url)?;
        let service = match plan.service.clone() {
            Some(s) => s,
            None => Arc::new(
                read_service(
                    &plan.url,
                    &plan.proto,
                    plan.insecure,
                    &plan.metadata,
                    timeout_of(plan.timeout_ms, false),
                )
                .await?,
            ),
        };
        let m = service
            .methods
            .iter()
            .find(|m| m.name == plan.method)
            .ok_or_else(|| {
                format!(
                    "{} isn't in the service definition. Refresh the methods and pick it again.",
                    plan.method
                )
            })?
            .clone();
        let msgs: Vec<&Value> = match (&plan.message, m.client_streaming) {
            (Value::Array(a), true) => a.iter().collect(),
            (v, _) => vec![v],
        };
        let mut body = vec![];
        for (i, v) in msgs.iter().enumerate() {
            let enc = service
                .schema
                .encode(&m.input, v)
                .map_err(|e| if msgs.len() > 1 { format!("Message {}: {e}", i + 1) } else { e })?;
            body.extend(proto::frame(&enc));
            sink.emit(Ev::Msg(Msg::text(
                Dir::Sent,
                "",
                serde_json::to_string_pretty(v).unwrap_or_default(),
            )));
        }
        let path = format!("/{}", plan.method.trim_start_matches('/'));
        let deadline = timeout_of(plan.timeout_ms, m.server_streaming || m.client_streaming);
        let schema = &service.schema;
        let on_msg = |raw: &[u8]| {
            let shown = match schema.decode(&m.output, raw) {
                Ok(v) => serde_json::to_string_pretty(&v).unwrap_or_default(),
                Err(e) => format!("This answer could not be read: {e}"),
            };
            sink.msg("", Payload::Text(shown));
        };
        raw_call(&t, plan.insecure, &path, &plan.metadata, body, deadline, on_msg).await
    };
    let res = tokio::select! {
        r = work => r,
        _ = super::stop_asked(&mut rx) => return sink.emit(Ev::Closed("Call cancelled".into())),
    };
    let time_ms = started.elapsed().as_millis() as u64;
    match res {
        Ok(a) => {
            let done = Done {
                status: a.status,
                message: a.message,
                headers: a.headers,
                trailers: a.trailers,
                time_ms,
            };
            let note = format!(
                "Status {}{} in {time_ms} ms",
                done.status_text(),
                if done.message.is_empty() {
                    String::new()
                } else {
                    format!(": {}", done.message)
                }
            );
            sink.emit(Ev::Msg(Msg::text(if done.status == 0 { Dir::Info } else { Dir::Error }, "", note)));
            sink.emit(Ev::GrpcDone(done));
        }
        Err(e) => sink.emit(Ev::Error(e)),
    }
}

/// What came back, apart from the messages.
struct Answer {
    headers: Vec<(String, String)>,
    trailers: Vec<(String, String)>,
    status: i64,
    message: String,
}

fn pairs(h: &hyper::HeaderMap) -> Vec<(String, String)> {
    h.iter()
        .map(|(k, v)| (k.to_string(), String::from_utf8_lossy(v.as_bytes()).into_owned()))
        .collect()
}

/// `%20` and friends in grpc-message.
pub fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            if let Some(x) = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(x);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// One gRPC message off the front of `buf`: (payload, bytes used). Errors on compressed messages.
pub fn take_frame(buf: &[u8]) -> Result<Option<(Vec<u8>, usize)>, String> {
    if buf.len() < 5 {
        return Ok(None);
    }
    if buf[0] != 0 {
        return Err("The server sent a compressed message, which this app can't read yet".into());
    }
    let len = u32::from_be_bytes([buf[1], buf[2], buf[3], buf[4]]) as usize;
    Ok(buf.get(5..5 + len).map(|m| (m.to_vec(), 5 + len)))
}

async fn exchange<I>(
    io: I,
    t: &Target,
    path: &str,
    metadata: &[(String, String)],
    body: Vec<u8>,
    mut on_msg: impl FnMut(&[u8]),
) -> Result<Answer, String>
where
    I: hyper::rt::Read + hyper::rt::Write + Unpin + Send + 'static,
{
    let (mut tx, conn) = hyper::client::conn::http2::handshake(TokioExecutor::new(), io)
        .await
        .map_err(|e| format!("HTTP/2 set-up failed: {e}"))?;
    tokio::spawn(async move {
        let _ = conn.await;
    });
    let mut req = hyper::Request::post(format!("{}://{}:{}{path}", if t.tls { "https" } else { "http" }, t.host, t.port))
        .header("content-type", "application/grpc")
        .header("te", "trailers")
        .header("user-agent", concat!("apiferry/", env!("CARGO_PKG_VERSION")));
    for (k, v) in metadata {
        let k = k.trim().to_ascii_lowercase();
        if !k.is_empty() && !k.starts_with(':') {
            req = req.header(k, v.trim());
        }
    }
    let req = req
        .body(Full::new(Bytes::from(body)))
        .map_err(|e| format!("Metadata isn't valid: {e}"))?;
    let res = tx.send_request(req).await.map_err(|e| format!("The call failed: {e}"))?;
    let (parts, mut body) = res.into_parts();
    let mut buf: Vec<u8> = vec![];
    let mut trailers = hyper::HeaderMap::new();
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|e| format!("Reading the answer failed: {e}"))?;
        match frame.into_data() {
            Ok(d) => {
                buf.extend_from_slice(&d);
                while let Some((m, used)) = take_frame(&buf)? {
                    buf.drain(..used);
                    on_msg(&m);
                }
            }
            Err(f) => {
                if let Ok(t) = f.into_trailers() {
                    trailers = t;
                }
            }
        }
    }
    // trailers-only answers (errors) carry the status in the headers
    let pick = |k: &str| {
        trailers
            .get(k)
            .or_else(|| parts.headers.get(k))
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
    };
    let status = match pick("grpc-status") {
        Some(s) => s.parse().unwrap_or(2),
        None if parts.status.is_success() => 0,
        None => 2,
    };
    let mut message = pick("grpc-message").map(|m| pct_decode(&m)).unwrap_or_default();
    if status != 0 && message.is_empty() && !parts.status.is_success() {
        message = format!("HTTP {}", parts.status);
    }
    Ok(Answer {
        headers: pairs(&parts.headers),
        trailers: pairs(&trailers),
        status,
        message,
    })
}

async fn raw_call(
    t: &Target,
    insecure: bool,
    path: &str,
    metadata: &[(String, String)],
    body: Vec<u8>,
    deadline: Option<Duration>,
    on_msg: impl FnMut(&[u8]),
) -> Result<Answer, String> {
    let work = async {
        let tcp = tokio::net::TcpStream::connect((t.host.as_str(), t.port))
            .await
            .map_err(|e| format!("Can't connect to {}:{}: {e}", t.host, t.port))?;
        let _ = tcp.set_nodelay(true);
        if t.tls {
            let tls = super::tls::connect(&t.host, tcp, insecure, true).await?;
            exchange(TokioIo::new(tls), t, path, metadata, body, on_msg).await
        } else {
            exchange(TokioIo::new(tcp), t, path, metadata, body, on_msg).await
        }
    };
    match deadline {
        Some(d) => tokio::time::timeout(d, work)
            .await
            .map_err(|_| format!("No answer within {} s", d.as_secs()))?,
        None => work.await,
    }
}

const REFLECTION: [&str; 2] = [
    "/grpc.reflection.v1.ServerReflection/ServerReflectionInfo",
    "/grpc.reflection.v1alpha.ServerReflection/ServerReflectionInfo",
];

/// Read the service from `.proto` text, or by asking the server (reflection).
async fn read_service(
    url: &str,
    proto_text: &str,
    insecure: bool,
    metadata: &[(String, String)],
    timeout: Option<Duration>,
) -> Result<Service, String> {
    if !proto_text.trim().is_empty() {
        return Schema::parse(&[proto_text]).map(Service::new);
    }
    let t = target(url)?;
    let mut last = String::new();
    for path in REFLECTION {
        let mut frames = vec![];
        let a = raw_call(
            &t,
            insecure,
            path,
            metadata,
            proto::frame(&proto::reflection_request(None)),
            timeout,
            |m| frames.push(m.to_vec()),
        )
        .await?;
        if a.status != 0 {
            last = a.message;
            continue;
        }
        let mut services = vec![];
        for m in &frames {
            services.extend(proto::reflection_response(m)?.0);
        }
        services.retain(|s| !s.starts_with("grpc.reflection."));
        let body: Vec<u8> = services
            .iter()
            .flat_map(|s| proto::frame(&proto::reflection_request(Some(s))))
            .collect();
        let mut frames = vec![];
        let a = raw_call(&t, insecure, path, metadata, body, timeout, |m| frames.push(m.to_vec())).await?;
        if a.status != 0 {
            return Err(format!("Server reflection failed: {}", a.message));
        }
        let mut files: Vec<Vec<u8>> = vec![];
        for m in &frames {
            for f in proto::reflection_response(m)?.1 {
                if !files.contains(&f) {
                    files.push(f);
                }
            }
        }
        return Schema::from_descriptors(&files).map(Service::new);
    }
    Err(format!(
        "The server doesn't offer reflection ({last}). Add its .proto file under Service definition."
    ))
}

/// The name of a gRPC status code.
pub fn status_name(s: i64) -> &'static str {
    [
        "OK",
        "CANCELLED",
        "UNKNOWN",
        "INVALID_ARGUMENT",
        "DEADLINE_EXCEEDED",
        "NOT_FOUND",
        "ALREADY_EXISTS",
        "PERMISSION_DENIED",
        "RESOURCE_EXHAUSTED",
        "FAILED_PRECONDITION",
        "ABORTED",
        "OUT_OF_RANGE",
        "UNIMPLEMENTED",
        "INTERNAL",
        "UNAVAILABLE",
        "DATA_LOSS",
        "UNAUTHENTICATED",
    ]
    .get(s as usize)
    .copied()
    .unwrap_or("UNKNOWN")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_and_tls_switch() {
        let t = target("localhost:50051").unwrap();
        assert!(!t.tls && t.host == "localhost" && t.port == 50051);
        let t = target("grpcs://api.example.test").unwrap();
        assert!(t.tls && t.port == 443);
        let t = target("https://[::1]:8443/x").unwrap();
        assert!(t.tls && t.host == "::1" && t.port == 8443);
        assert!(target("").is_err());
        assert_eq!(with_tls("localhost:50051", true), "grpcs://localhost:50051");
        assert_eq!(with_tls("grpcs://h:1", false), "h:1");
        assert_eq!(with_tls("https://h", true), "grpcs://h");
    }

    #[test]
    fn frames_and_status() {
        let f = proto::frame(b"abc");
        assert_eq!(take_frame(&f[..4]), Ok(None));
        assert_eq!(take_frame(&f[..6]), Ok(None));
        assert_eq!(take_frame(&f), Ok(Some((b"abc".to_vec(), 8))));
        assert!(take_frame(&[1, 0, 0, 0, 0]).is_err());
        assert_eq!(pct_decode("no%20such%20thing"), "no such thing");
        assert_eq!(pct_decode("100%"), "100%");
        assert_eq!(status_name(5), "NOT_FOUND");
        assert_eq!(status_name(99), "UNKNOWN");
    }

    #[test]
    fn reads_methods_from_proto_text() {
        let text = r#"syntax = "proto3"; package demo;
            message Req { string name = 1; } message Rep { string text = 1; }
            service Greeter { rpc Hello (Req) returns (Rep); rpc Many (Req) returns (stream Rep); }"#;
        let s = Service::new(Schema::parse(&[text]).unwrap());
        assert_eq!(s.methods.len(), 2);
        assert_eq!(s.methods[0].name, "demo.Greeter/Hello");
        assert_eq!(s.methods[1].shape(), "server streaming");
        let ex = s.example("demo.Greeter/Hello").unwrap();
        assert!(ex.contains("\"name\""));
        assert!(timeout_of(None, true).is_none() && timeout_of(None, false).is_some());
    }
}
