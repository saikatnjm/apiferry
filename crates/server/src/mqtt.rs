//! MQTT requests, through the same relay socket as WebSocket requests: when the hello's URL is
//! mqtt:// or mqtts://, the server speaks MQTT 3.1.1 to the broker.
//!
//! App → server (after the hello, which may carry `username`, `password`, `client_id`,
//! `keepalive`, `clean`): `{"t":"sub","topic","qos"}`, `{"t":"unsub","topic"}`,
//! `{"t":"msg","topic","text","qos","retain"}`, `{"t":"close"}`.
//! Server → app: `{"t":"open"}`, `{"t":"msg","topic","text","qos","retain"}`,
//! `{"t":"info","msg"}`, `{"t":"close","code","reason"}`, `{"t":"error","msg"}`.
use axum::extract::ws::{Message as AMsg, WebSocket};
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

type Tx = SplitSink<WebSocket, AMsg>;

async fn say(tx: &mut Tx, v: Value) -> bool {
    tx.send(AMsg::Text(v.to_string().into())).await.is_ok()
}

pub fn is_mqtt(url: &str) -> bool {
    let u = url.trim().to_ascii_lowercase();
    u.starts_with("mqtt://") || u.starts_with("mqtts://")
}

fn put_str(out: &mut Vec<u8>, s: &[u8]) {
    out.extend((s.len() as u16).to_be_bytes());
    out.extend_from_slice(s);
}

/// Fixed header + remaining length + body.
pub fn packet(kind: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![kind];
    let mut n = body.len();
    loop {
        let mut b = (n % 128) as u8;
        n /= 128;
        if n > 0 {
            b |= 0x80;
        }
        out.push(b);
        if n == 0 {
            break;
        }
    }
    out.extend_from_slice(body);
    out
}

pub fn connect_packet(client_id: &str, user: Option<&str>, pass: Option<&str>, keepalive: u16, clean: bool) -> Vec<u8> {
    let mut b = vec![];
    put_str(&mut b, b"MQTT");
    b.push(4);
    let mut flags = if clean { 0x02 } else { 0 };
    if user.is_some() {
        flags |= 0x80;
    }
    if user.is_some() && pass.is_some() {
        flags |= 0x40;
    }
    b.push(flags);
    b.extend(keepalive.to_be_bytes());
    put_str(&mut b, client_id.as_bytes());
    if let Some(u) = user {
        put_str(&mut b, u.as_bytes());
        if let Some(p) = pass {
            put_str(&mut b, p.as_bytes());
        }
    }
    packet(0x10, &b)
}

pub fn publish_packet(topic: &str, payload: &[u8], qos: u8, retain: bool, id: u16) -> Vec<u8> {
    let mut b = vec![];
    put_str(&mut b, topic.as_bytes());
    if qos > 0 {
        b.extend(id.to_be_bytes());
    }
    b.extend_from_slice(payload);
    packet(0x30 | (qos.min(2) << 1) | retain as u8, &b)
}

/// One whole packet off the front of `buf`: (first byte, body), and how many bytes it took.
pub fn take_packet(buf: &[u8]) -> Option<((u8, Vec<u8>), usize)> {
    let first = *buf.first()?;
    let (mut len, mut mul, mut i) = (0usize, 1usize, 1usize);
    loop {
        let b = *buf.get(i)?;
        len += (b & 0x7f) as usize * mul;
        mul *= 128;
        i += 1;
        if b & 0x80 == 0 {
            break;
        }
        if i > 4 {
            return None;
        }
    }
    let body = buf.get(i..i + len)?;
    Some(((first, body.to_vec()), i + len))
}

fn connack_reason(rc: u8) -> &'static str {
    match rc {
        1 => "the broker doesn't accept MQTT 3.1.1",
        2 => "client ID refused",
        3 => "the broker is unavailable",
        4 => "wrong username or password",
        5 => "not authorized",
        _ => "refused",
    }
}

async fn open(url: &str, insecure: bool) -> Result<Box<dyn Io>, String> {
    let u = url.trim();
    let tls = u.to_ascii_lowercase().starts_with("mqtts://");
    let rest = &u[if tls { 8 } else { 7 }..];
    let hostport = rest.split('/').next().unwrap_or("");
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) => (h.trim_matches(['[', ']']).to_string(), p.parse::<u16>().map_err(|_| format!("bad port in {hostport}"))?),
        None => (hostport.to_string(), if tls { 8883 } else { 1883 }),
    };
    if host.is_empty() {
        return Err("Enter the broker address, e.g. mqtt://localhost:1883".into());
    }
    let tcp = tokio::net::TcpStream::connect((host.as_str(), port)).await.map_err(|e| format!("Could not connect to {host}:{port}: {e}"))?;
    let _ = tcp.set_nodelay(true);
    if !tls {
        return Ok(Box::new(tcp));
    }
    let name = rustls::pki_types::ServerName::try_from(host.clone()).map_err(|e| e.to_string())?;
    let s = tokio_rustls::TlsConnector::from(Arc::new((*crate::wsrelay::tls(insecure)).clone())).connect(name, tcp).await.map_err(|e| format!("TLS: {e}"))?;
    Ok(Box::new(s))
}

pub async fn run(tx: &mut Tx, rx: &mut SplitStream<WebSocket>, first: &Value) {
    let url = first["url"].as_str().unwrap_or("");
    let keepalive = first["keepalive"].as_u64().filter(|k| *k > 0).unwrap_or(60).min(65535) as u16;
    let mut io = match tokio::time::timeout(Duration::from_secs(20), open(url, first["insecure"].as_bool().unwrap_or(false))).await {
        Ok(Ok(io)) => io,
        Ok(Err(e)) => return void(say(tx, json!({ "t": "error", "msg": e })).await),
        Err(_) => return void(say(tx, json!({ "t": "error", "msg": "Could not connect: timed out after 20 s" })).await),
    };
    let client_id = first["client_id"].as_str().filter(|c| !c.trim().is_empty()).map(str::to_string).unwrap_or_else(|| format!("apiferry-{}", crate::api::random_hex(4).unwrap_or_default()));
    let user = first["username"].as_str().filter(|u| !u.is_empty());
    let pass = first["password"].as_str().filter(|p| !p.is_empty());
    if io.write_all(&connect_packet(&client_id, user, pass, keepalive, first["clean"].as_bool().unwrap_or(true))).await.is_err() {
        return void(say(tx, json!({ "t": "error", "msg": "The broker closed the connection" })).await);
    }
    let mut buf = vec![];
    let mut chunk = vec![0u8; 16 * 1024];
    // CONNACK
    let ack = loop {
        if let Some((p, n)) = take_packet(&buf) {
            buf.drain(..n);
            break p;
        }
        match tokio::time::timeout(Duration::from_secs(20), io.read(&mut chunk)).await {
            Ok(Ok(n)) if n > 0 => buf.extend_from_slice(&chunk[..n]),
            _ => return void(say(tx, json!({ "t": "error", "msg": "The broker didn't answer the MQTT connect (is it an MQTT port?)" })).await),
        }
    };
    if ack.0 >> 4 != 2 || ack.1.len() < 2 {
        return void(say(tx, json!({ "t": "error", "msg": "The broker didn't answer the MQTT connect (is it an MQTT port?)" })).await);
    }
    if ack.1[1] != 0 {
        return void(say(tx, json!({ "t": "error", "msg": format!("The broker refused the connection: {}", connack_reason(ack.1[1])) })).await);
    }
    if !say(tx, json!({ "t": "open", "status": 0, "headers": [["client id", client_id]] })).await {
        return;
    }
    let mut next_id: u16 = 0;
    let mut id = || {
        next_id = next_id.wrapping_add(1).max(1);
        next_id
    };
    let mut pending: HashMap<u16, String> = HashMap::new();
    let mut ping = tokio::time::interval(Duration::from_secs((keepalive as u64 * 3 / 4).max(5)));
    ping.tick().await;
    loop {
        tokio::select! {
            m = rx.next() => {
                let Some(Ok(AMsg::Text(t))) = m else { let _ = io.write_all(&[0xe0, 0]).await; break };
                let v: Value = serde_json::from_str(&t).unwrap_or(Value::Null);
                let qos = v["qos"].as_u64().unwrap_or(0).min(2) as u8;
                let topic = v["topic"].as_str().unwrap_or("").trim().to_string();
                let out = match v["t"].as_str() {
                    Some("msg") => {
                        if topic.is_empty() || topic.contains(['+', '#']) {
                            say(tx, json!({ "t": "info", "msg": "Publishing needs a topic without wildcards (+ or #)" })).await;
                            continue;
                        }
                        publish_packet(&topic, v["text"].as_str().unwrap_or("").as_bytes(), qos, v["retain"].as_bool().unwrap_or(false), id())
                    }
                    Some("sub") if !topic.is_empty() => {
                        let i = id();
                        pending.insert(i, topic.clone());
                        let mut b = i.to_be_bytes().to_vec();
                        put_str(&mut b, topic.as_bytes());
                        b.push(qos);
                        packet(0x82, &b)
                    }
                    Some("unsub") if !topic.is_empty() => {
                        let mut b = id().to_be_bytes().to_vec();
                        put_str(&mut b, topic.as_bytes());
                        say(tx, json!({ "t": "info", "msg": format!("Unsubscribed from {topic}") })).await;
                        packet(0xa2, &b)
                    }
                    Some("close") => { let _ = io.write_all(&[0xe0, 0]).await; say(tx, json!({ "t": "close", "code": 1000, "reason": "" })).await; break }
                    _ => continue,
                };
                if io.write_all(&out).await.is_err() {
                    say(tx, json!({ "t": "error", "msg": "Connection lost" })).await;
                    break;
                }
            }
            r = io.read(&mut chunk) => {
                let n = match r { Ok(n) if n > 0 => n, _ => { say(tx, json!({ "t": "close", "code": 1006, "reason": "the broker closed the connection" })).await; break } };
                buf.extend_from_slice(&chunk[..n]);
                let mut alive = true;
                while let Some(((head, body), used)) = take_packet(&buf) {
                    buf.drain(..used);
                    match head >> 4 {
                        3 => {
                            let qos = (head >> 1) & 3;
                            if body.len() < 2 { continue }
                            let tl = u16::from_be_bytes([body[0], body[1]]) as usize;
                            let topic = String::from_utf8_lossy(body.get(2..2 + tl).unwrap_or_default()).to_string();
                            let mut at = 2 + tl;
                            if qos > 0 && body.len() >= at + 2 {
                                let pid = [body[at], body[at + 1]];
                                at += 2;
                                let reply = if qos == 1 { [0x40, 2, pid[0], pid[1]] } else { [0x50, 2, pid[0], pid[1]] };
                                let _ = io.write_all(&reply).await;
                            }
                            let payload = body.get(at..).unwrap_or_default();
                            alive = say(tx, json!({ "t": "msg", "topic": topic, "text": String::from_utf8_lossy(payload), "qos": qos, "retain": head & 1 == 1 })).await;
                        }
                        5 if body.len() >= 2 => { let _ = io.write_all(&[0x62, 2, body[0], body[1]]).await; } // PUBREC → PUBREL
                        6 if body.len() >= 2 => { let _ = io.write_all(&[0x70, 2, body[0], body[1]]).await; } // PUBREL → PUBCOMP
                        9 if body.len() >= 3 => {
                            let pid = u16::from_be_bytes([body[0], body[1]]);
                            let topic = pending.remove(&pid).unwrap_or_default();
                            let msg = if body[2] == 0x80 { format!("The broker refused the subscription to {topic}") } else { format!("Subscribed to {topic} (QoS {})", body[2]) };
                            alive = say(tx, json!({ "t": "info", "msg": msg })).await;
                        }
                        _ => {} // PUBACK, PUBCOMP, UNSUBACK, PINGRESP
                    }
                    if !alive { break }
                }
                if !alive { let _ = io.write_all(&[0xe0, 0]).await; break }
            }
            _ = ping.tick() => {
                if io.write_all(&[0xc0, 0]).await.is_err() {
                    say(tx, json!({ "t": "close", "code": 1006, "reason": "connection lost" })).await;
                    break;
                }
            }
        }
    }
}

fn void(_: bool) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets() {
        let c = connect_packet("id", Some("u"), Some("p"), 60, true);
        assert_eq!(c, [0x10, 20, 0, 4, b'M', b'Q', b'T', b'T', 4, 0xc2, 0, 60, 0, 2, b'i', b'd', 0, 1, b'u', 0, 1, b'p']);
        let p = publish_packet("a/b", b"hi", 1, true, 7);
        assert_eq!(p, [0x33, 9, 0, 3, b'a', b'/', b'b', 0, 7, b'h', b'i']);
        let big = packet(0x30, &[0u8; 200]);
        assert_eq!(&big[..3], &[0x30, 0xc8, 0x01]);
        let ((h, body), used) = take_packet(&big).unwrap();
        assert_eq!((h, body.len(), used), (0x30, 200, 203));
        assert!(take_packet(&big[..100]).is_none());
        assert!(is_mqtt("MQTTS://x") && !is_mqtt("ws://x"));
    }
}
