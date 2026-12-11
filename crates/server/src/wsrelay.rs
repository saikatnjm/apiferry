//! WebSocket requests: the app opens a socket to this server, which connects to the target and
//! passes frames both ways, so internal hosts work as they do for HTTP requests.
//!
//! App → server: first `{"token", "url", "headers": [[k, v]], "protocols": [..], "insecure"}`,
//! then `{"t":"msg","text"}` / `{"t":"bin","b64"}` / `{"t":"close"}`.
//! Server → app: `{"t":"open","status","headers"}`, `{"t":"msg","text"}`, `{"t":"bin","b64"}`,
//! `{"t":"close","code","reason"}`, `{"t":"error","msg"}`.
use crate::{api, AppState};
use axum::extract::ws::{Message as AMsg, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::response::Response;
use base64::Engine;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;
use tokio_tungstenite::tungstenite::{client::IntoClientRequest, protocol::WebSocketConfig, Message as TMsg};

const MAX_MSG: usize = 16 * 1024 * 1024;

pub async fn handler(ws: WebSocketUpgrade, State(st): State<Arc<AppState>>) -> Response {
    ws.max_message_size(MAX_MSG).on_upgrade(move |socket| run(socket, st))
}

fn b64() -> base64::engine::GeneralPurpose {
    base64::engine::general_purpose::STANDARD
}

async fn say(tx: &mut futures_util::stream::SplitSink<WebSocket, AMsg>, v: Value) -> bool {
    tx.send(AMsg::Text(v.to_string().into())).await.is_ok()
}

/// TLS for wss://: the usual roots, or no check at all when SSL verification is off.
#[allow(deprecated)] // the ring provider, as reqwest uses: no post-quantum key exchange yet
pub(crate) fn tls(insecure: bool) -> Arc<rustls::ClientConfig> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let b = rustls::ClientConfig::builder_with_provider(provider.clone()).with_safe_default_protocol_versions().expect("TLS versions");
    let cfg = if insecure {
        b.dangerous().with_custom_certificate_verifier(Arc::new(NoCheck(provider))).with_no_client_auth()
    } else {
        b.with_root_certificates(rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() }).with_no_client_auth()
    };
    Arc::new(cfg)
}

#[derive(Debug)]
struct NoCheck(Arc<rustls::crypto::CryptoProvider>);

impl rustls::client::danger::ServerCertVerifier for NoCheck {
    fn verify_server_cert(&self, _: &rustls::pki_types::CertificateDer<'_>, _: &[rustls::pki_types::CertificateDer<'_>], _: &rustls::pki_types::ServerName<'_>, _: &[u8], _: rustls::pki_types::UnixTime) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(&self, m: &[u8], c: &rustls::pki_types::CertificateDer<'_>, d: &rustls::DigitallySignedStruct) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn verify_tls13_signature(&self, m: &[u8], c: &rustls::pki_types::CertificateDer<'_>, d: &rustls::DigitallySignedStruct) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

async fn run(socket: WebSocket, st: Arc<AppState>) {
    let (mut tx, mut rx) = socket.split();
    let first: Value = match tokio::time::timeout(Duration::from_secs(10), rx.next()).await {
        Ok(Some(Ok(AMsg::Text(t)))) => serde_json::from_str(&t).unwrap_or(Value::Null),
        _ => return,
    };
    if api::user_for_token(&st, first["token"].as_str().unwrap_or("")).is_none() {
        say(&mut tx, json!({ "t": "error", "msg": "Sign in again" })).await;
        return;
    }
    let url = first["url"].as_str().unwrap_or("").trim().to_string();
    if crate::mqtt::is_mqtt(&url) {
        return crate::mqtt::run(&mut tx, &mut rx, &first).await;
    }
    let mut req = match url.as_str().into_client_request() {
        Ok(r) => r,
        Err(e) => {
            say(&mut tx, json!({ "t": "error", "msg": format!("Invalid WebSocket URL \"{url}\": {e}. It starts with ws:// or wss://") })).await;
            return;
        }
    };
    for h in first["headers"].as_array().into_iter().flatten() {
        let (Some(k), Some(v)) = (h[0].as_str(), h[1].as_str()) else { continue };
        if let (Ok(k), Ok(v)) = (axum::http::HeaderName::from_bytes(k.trim().as_bytes()), axum::http::HeaderValue::from_str(v)) {
            req.headers_mut().insert(k, v);
        }
    }
    let protocols: Vec<&str> = first["protocols"].as_array().into_iter().flatten().filter_map(|p| p.as_str()).filter(|p| !p.trim().is_empty()).collect();
    if !protocols.is_empty() {
        if let Ok(v) = axum::http::HeaderValue::from_str(&protocols.join(", ")) {
            req.headers_mut().insert("sec-websocket-protocol", v);
        }
    }
    let connector = tokio_tungstenite::Connector::Rustls(tls(first["insecure"].as_bool().unwrap_or(false)));
    let cfg = WebSocketConfig::default().max_message_size(Some(MAX_MSG)).max_frame_size(Some(MAX_MSG));
    let connect = tokio_tungstenite::connect_async_tls_with_config(req, Some(cfg), true, Some(connector));
    let (target, resp) = match tokio::time::timeout(Duration::from_secs(20), connect).await {
        Ok(Ok(x)) => x,
        Ok(Err(e)) => {
            say(&mut tx, json!({ "t": "error", "msg": format!("Could not connect: {e}") })).await;
            return;
        }
        Err(_) => {
            say(&mut tx, json!({ "t": "error", "msg": "Could not connect: timed out after 20 s" })).await;
            return;
        }
    };
    let headers: Vec<(String, String)> = resp.headers().iter().map(|(k, v)| (k.to_string(), String::from_utf8_lossy(v.as_bytes()).into_owned())).collect();
    if !say(&mut tx, json!({ "t": "open", "status": resp.status().as_u16(), "headers": headers })).await {
        return;
    }
    let (mut ttx, mut trx) = target.split();
    loop {
        tokio::select! {
            m = rx.next() => {
                let Some(Ok(AMsg::Text(t))) = m else { let _ = ttx.send(TMsg::Close(None)).await; break };
                let v: Value = serde_json::from_str(&t).unwrap_or(Value::Null);
                let out = match v["t"].as_str() {
                    Some("msg") => TMsg::Text(v["text"].as_str().unwrap_or("").into()),
                    Some("bin") => match b64().decode(v["b64"].as_str().unwrap_or("")) { Ok(b) => TMsg::Binary(b.into()), Err(_) => continue },
                    Some("close") => { let _ = ttx.send(TMsg::Close(None)).await; continue }
                    _ => continue,
                };
                if let Err(e) = ttx.send(out).await {
                    say(&mut tx, json!({ "t": "error", "msg": format!("Send failed: {e}") })).await;
                    break;
                }
            }
            m = trx.next() => {
                let ok = match m {
                    Some(Ok(TMsg::Text(t))) => say(&mut tx, json!({ "t": "msg", "text": t.as_str() })).await,
                    Some(Ok(TMsg::Binary(b))) => say(&mut tx, json!({ "t": "bin", "b64": b64().encode(&b) })).await,
                    Some(Ok(TMsg::Close(f))) => {
                        let (code, reason) = f.map(|f| (u16::from(f.code), f.reason.to_string())).unwrap_or((1005, String::new()));
                        say(&mut tx, json!({ "t": "close", "code": code, "reason": reason })).await;
                        break;
                    }
                    Some(Ok(_)) => true, // ping / pong: tungstenite answers pings itself
                    // the server hung up without a close frame: a disconnect (1006), not an error
                    Some(Err(tokio_tungstenite::tungstenite::Error::Protocol(tokio_tungstenite::tungstenite::error::ProtocolError::ResetWithoutClosingHandshake))) => {
                        say(&mut tx, json!({ "t": "close", "code": 1006, "reason": "closed without a close frame" })).await;
                        break;
                    }
                    Some(Err(e)) => { say(&mut tx, json!({ "t": "error", "msg": format!("Connection lost: {e}") })).await; break }
                    None => { say(&mut tx, json!({ "t": "close", "code": 1006, "reason": "" })).await; break }
                };
                if !ok { let _ = ttx.send(TMsg::Close(None)).await; break }
            }
        }
    }
}
