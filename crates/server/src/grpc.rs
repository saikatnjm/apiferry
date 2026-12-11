//! gRPC requests. Browsers can't speak gRPC (HTTP/2 trailers), so the server makes the call:
//! the app sends JSON and the .proto text (or asks the service through server reflection),
//! the server encodes protobuf, calls over HTTP/2 and answers with JSON.
use crate::api::AuthUser;
use apiferry_core::proto::{self, Schema};
use axum::{response::IntoResponse, response::Response, Json};
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::client::conn::http2;
use hyper_util::rt::{TokioExecutor, TokioIo};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Deserialize)]
pub struct Call {
    url: String,
    /// "package.Service/Method"
    #[serde(default)]
    method: String,
    /// .proto files; empty: ask the server (reflection)
    #[serde(default)]
    protos: Vec<String>,
    #[serde(default)]
    metadata: Vec<(String, String)>,
    #[serde(default)]
    message: Value,
    #[serde(default)]
    insecure: bool,
    #[serde(default)]
    timeout_ms: u64,
}

struct Target {
    tls: bool,
    host: String,
    port: u16,
}

/// grpc://host:port, grpcs://, http(s):// or plain host:port (plaintext, like most local services).
fn target(url: &str) -> Result<Target, String> {
    let u = url.trim();
    let (tls, rest) = if let Some(r) = u.strip_prefix("grpcs://").or_else(|| u.strip_prefix("https://")) {
        (true, r)
    } else {
        (false, u.strip_prefix("grpc://").or_else(|| u.strip_prefix("http://")).unwrap_or(u))
    };
    let hostport = rest.split('/').next().unwrap_or("");
    if hostport.is_empty() {
        return Err("Enter the server address, e.g. localhost:50051".into());
    }
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) if !h.ends_with(']') || hostport.starts_with('[') => (h.trim_matches(['[', ']']).to_string(), p.parse().map_err(|_| format!("bad port in {hostport}"))?),
        _ => (hostport.trim_matches(['[', ']']).to_string(), if tls { 443 } else { 80 }),
    };
    Ok(Target { tls, host, port })
}

struct Answer {
    headers: Vec<(String, String)>,
    trailers: Vec<(String, String)>,
    body: Vec<u8>,
    status: i64,
    message: String,
}

fn pairs(h: &hyper::HeaderMap) -> Vec<(String, String)> {
    h.iter().map(|(k, v)| (k.to_string(), String::from_utf8_lossy(v.as_bytes()).to_string())).collect()
}

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(x) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(x);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

async fn exchange<I>(io: I, t: &Target, path: &str, metadata: &[(String, String)], body: Vec<u8>) -> Result<Answer, String>
where
    I: hyper::rt::Read + hyper::rt::Write + Unpin + Send + 'static,
{
    let (mut tx, conn) = http2::handshake(TokioExecutor::new(), io).await.map_err(|e| format!("HTTP/2: {e}"))?;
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
    let req = req.body(Full::new(Bytes::from(body))).map_err(|e| format!("metadata: {e}"))?;
    let res = tx.send_request(req).await.map_err(|e| format!("call failed: {e}"))?;
    let (parts, body) = res.into_parts();
    let got = body.collect().await.map_err(|e| format!("reading the answer: {e}"))?;
    let trailers = got.trailers().cloned().unwrap_or_default();
    let body = got.to_bytes().to_vec();
    // trailers-only answers (errors) carry the status in the headers
    let pick = |k: &str| trailers.get(k).or_else(|| parts.headers.get(k)).and_then(|v| v.to_str().ok()).map(str::to_string);
    let status = match pick("grpc-status") {
        Some(s) => s.parse().unwrap_or(2),
        None if parts.status.is_success() => 0,
        None => 2,
    };
    let mut message = pick("grpc-message").map(|m| pct_decode(&m)).unwrap_or_default();
    if status != 0 && message.is_empty() && !parts.status.is_success() {
        message = format!("HTTP {}", parts.status);
    }
    Ok(Answer { headers: pairs(&parts.headers), trailers: pairs(&trailers), body, status, message })
}

async fn raw_call(t: &Target, insecure: bool, path: &str, metadata: &[(String, String)], body: Vec<u8>, timeout: Duration) -> Result<Answer, String> {
    let work = async {
        let tcp = tokio::net::TcpStream::connect((t.host.as_str(), t.port)).await.map_err(|e| format!("can't connect to {}:{}: {e}", t.host, t.port))?;
        let _ = tcp.set_nodelay(true);
        if t.tls {
            let mut cfg = (*crate::wsrelay::tls(insecure)).clone();
            cfg.alpn_protocols = vec![b"h2".to_vec()];
            let name = rustls::pki_types::ServerName::try_from(t.host.clone()).map_err(|e| format!("{e}"))?;
            let tls = tokio_rustls::TlsConnector::from(Arc::new(cfg)).connect(name, tcp).await.map_err(|e| format!("TLS: {e}"))?;
            exchange(TokioIo::new(tls), t, path, metadata, body).await
        } else {
            exchange(TokioIo::new(tcp), t, path, metadata, body).await
        }
    };
    tokio::time::timeout(timeout, work).await.map_err(|_| format!("no answer within {} s", timeout.as_secs()))?
}

const REFLECTION: [&str; 2] = ["/grpc.reflection.v1.ServerReflection/ServerReflectionInfo", "/grpc.reflection.v1alpha.ServerReflection/ServerReflectionInfo"];

/// Ask the service for its .proto descriptors (server reflection).
async fn reflect(t: &Target, c: &Call, timeout: Duration) -> Result<Schema, String> {
    let mut last = String::new();
    for path in REFLECTION {
        let a = raw_call(t, c.insecure, path, &c.metadata, proto::frame(&proto::reflection_request(None)), timeout).await?;
        if a.status != 0 {
            last = a.message;
            continue;
        }
        let mut services = vec![];
        for m in proto::unframe(&a.body)? {
            services.extend(proto::reflection_response(&m)?.0);
        }
        services.retain(|s| !s.starts_with("grpc.reflection."));
        let body: Vec<u8> = services.iter().flat_map(|s| proto::frame(&proto::reflection_request(Some(s)))).collect();
        let a = raw_call(t, c.insecure, path, &c.metadata, body, timeout).await?;
        if a.status != 0 {
            return Err(format!("reflection: {}", a.message));
        }
        let mut files: Vec<Vec<u8>> = vec![];
        for m in proto::unframe(&a.body)? {
            for f in proto::reflection_response(&m)?.1 {
                if !files.contains(&f) {
                    files.push(f);
                }
            }
        }
        return Schema::from_descriptors(&files);
    }
    Err(format!("The server doesn't offer reflection ({last}). Add its .proto file in the Service definition tab."))
}

async fn schema(t: &Target, c: &Call, timeout: Duration) -> Result<Schema, String> {
    if c.protos.iter().any(|p| !p.trim().is_empty()) {
        let files: Vec<&str> = c.protos.iter().map(String::as_str).collect();
        Schema::parse(&files)
    } else {
        reflect(t, c, timeout).await
    }
}

fn timeout_of(c: &Call) -> Duration {
    Duration::from_millis(if c.timeout_ms == 0 { 30_000 } else { c.timeout_ms.min(600_000) })
}

/// POST /api/grpc/methods: the methods, with an example message for each.
pub async fn methods(AuthUser(_u): AuthUser, Json(c): Json<Call>) -> Response {
    let run = async {
        let t = target(&c.url)?;
        let s = schema(&t, &c, timeout_of(&c)).await?;
        let list: Vec<Value> = s
            .services
            .iter()
            .flat_map(|svc| svc.methods.iter().map(move |m| (svc, m)))
            .map(|(svc, m)| {
                json!({ "name": format!("{}/{}", svc.name, m.name), "client_streaming": m.client_streaming, "server_streaming": m.server_streaming,
                        "input": m.input, "output": m.output, "example": s.example(&m.input) })
            })
            .collect();
        Ok::<_, String>(json!({ "methods": list }))
    };
    match run.await {
        Ok(v) => Json(v).into_response(),
        Err(e) => Json(json!({ "error": e })).into_response(),
    }
}

/// POST /api/grpc/call: one call. Client streaming takes a JSON array of messages; every
/// message the server streams back is listed.
pub async fn call(AuthUser(_u): AuthUser, Json(c): Json<Call>) -> Response {
    let started = Instant::now();
    let run = async {
        let t = target(&c.url)?;
        let timeout = timeout_of(&c);
        let s = schema(&t, &c, timeout).await?;
        let m = s.method(&c.method).ok_or_else(|| format!("{} isn't in the service definition", if c.method.is_empty() { "No method chosen: it" } else { &c.method }))?.clone();
        let msgs: Vec<&Value> = match (&c.message, m.client_streaming) {
            (Value::Array(a), true) => a.iter().collect(),
            (v, _) => vec![v],
        };
        let mut body = vec![];
        for (i, v) in msgs.iter().enumerate() {
            let enc = s.encode(&m.input, v).map_err(|e| if msgs.len() > 1 { format!("message {}: {e}", i + 1) } else { e })?;
            body.extend(proto::frame(&enc));
        }
        let name = c.method.trim().trim_start_matches('/');
        let path = if name.contains('/') { format!("/{name}") } else { name.rsplit_once('.').map(|(a, b)| format!("/{a}/{b}")).unwrap_or_default() };
        let a = raw_call(&t, c.insecure, &path, &c.metadata, body, timeout).await?;
        let mut out = vec![];
        for raw in proto::unframe(&a.body)? {
            out.push(s.decode(&m.output, &raw).unwrap_or_else(|e| json!({ "undecodable": e })));
        }
        Ok::<_, String>(json!({
            "status": a.status, "status_name": status_name(a.status), "message": a.message,
            "headers": a.headers, "trailers": a.trailers, "messages": out,
            "streaming": m.server_streaming || m.client_streaming, "time": started.elapsed().as_millis() as u64,
        }))
    };
    match run.await {
        Ok(v) => Json(v).into_response(),
        Err(e) => Json(json!({ "error": e, "time": started.elapsed().as_millis() as u64 })).into_response(),
    }
}

fn status_name(s: i64) -> &'static str {
    [
        "OK", "CANCELLED", "UNKNOWN", "INVALID_ARGUMENT", "DEADLINE_EXCEEDED", "NOT_FOUND", "ALREADY_EXISTS", "PERMISSION_DENIED", "RESOURCE_EXHAUSTED",
        "FAILED_PRECONDITION", "ABORTED", "OUT_OF_RANGE", "UNIMPLEMENTED", "INTERNAL", "UNAVAILABLE", "DATA_LOSS", "UNAUTHENTICATED",
    ]
    .get(s as usize)
    .copied()
    .unwrap_or("UNKNOWN")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets() {
        let t = target("localhost:50051").unwrap();
        assert!(!t.tls && t.host == "localhost" && t.port == 50051);
        let t = target("grpcs://api.example.com").unwrap();
        assert!(t.tls && t.port == 443);
        let t = target("https://[::1]:8443/x").unwrap();
        assert!(t.tls && t.host == "::1" && t.port == 8443);
        assert_eq!(pct_decode("no%20such%20thing"), "no such thing");
        assert_eq!(status_name(5), "NOT_FOUND");
    }
}
