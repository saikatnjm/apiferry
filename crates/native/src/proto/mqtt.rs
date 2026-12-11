//! MQTT 3.1.1, spoken straight to the broker from this PC (no MQTT library: the few packets a
//! client needs are built and read here, as the server's relay does): connect, subscribe,
//! publish (QoS 0, 1 and 2, retain), unsubscribe, keep-alive pings and disconnect.
use super::{Ev, Out, Payload, Sink};
use std::collections::HashMap;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc::UnboundedReceiver;

/// Everything a connection needs, variables filled in.
#[derive(Debug, Clone)]
pub struct Plan {
    pub url: String,
    /// Empty: a random one.
    pub client_id: String,
    pub user: String,
    pub pass: String,
    /// Topics to subscribe to once connected.
    pub subs: Vec<String>,
    pub qos: u8,
    pub insecure: bool,
}

const KEEPALIVE: u16 = 60;

/// mqtt:// or mqtts://
pub fn is_mqtt(url: &str) -> bool {
    let u = url.trim().to_ascii_lowercase();
    u.starts_with("mqtt://") || u.starts_with("mqtts://")
}

/// (TLS, host, port) of a broker URL.
pub fn address(url: &str) -> Result<(bool, String, u16), String> {
    let u = url.trim();
    let tls = u.to_ascii_lowercase().starts_with("mqtts://");
    let rest = u.split_once("://").map(|(_, r)| r).unwrap_or(u);
    let hostport = rest.split('/').next().unwrap_or("");
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) if !p.contains(']') => (
            h.trim_matches(['[', ']']).to_string(),
            p.parse::<u16>().map_err(|_| format!("\"{p}\" is not a port number"))?,
        ),
        _ => (hostport.trim_matches(['[', ']']).to_string(), if tls { 8883 } else { 1883 }),
    };
    if host.is_empty() {
        return Err("Enter the broker address, e.g. mqtt://localhost:1883".into());
    }
    Ok((tls, host, port))
}

fn put_str(out: &mut Vec<u8>, s: &[u8]) {
    out.extend((s.len().min(u16::MAX as usize) as u16).to_be_bytes());
    out.extend_from_slice(&s[..s.len().min(u16::MAX as usize)]);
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

/// CONNECT (clean session).
pub fn connect_packet(client_id: &str, user: Option<&str>, pass: Option<&str>, keepalive: u16) -> Vec<u8> {
    let mut b = vec![];
    put_str(&mut b, b"MQTT");
    b.push(4);
    let mut flags = 0x02;
    if user.is_some() {
        flags |= 0x80;
        if pass.is_some() {
            flags |= 0x40;
        }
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

/// PUBLISH (`id` is used for QoS 1 and 2).
pub fn publish_packet(topic: &str, payload: &[u8], qos: u8, retain: bool, id: u16) -> Vec<u8> {
    let mut b = vec![];
    put_str(&mut b, topic.as_bytes());
    if qos > 0 {
        b.extend(id.to_be_bytes());
    }
    b.extend_from_slice(payload);
    packet(0x30 | (qos.min(2) << 1) | retain as u8, &b)
}

/// SUBSCRIBE to one topic.
pub fn subscribe_packet(topic: &str, qos: u8, id: u16) -> Vec<u8> {
    let mut b = id.to_be_bytes().to_vec();
    put_str(&mut b, topic.as_bytes());
    b.push(qos.min(2));
    packet(0x82, &b)
}

/// UNSUBSCRIBE from one topic.
pub fn unsubscribe_packet(topic: &str, id: u16) -> Vec<u8> {
    let mut b = id.to_be_bytes().to_vec();
    put_str(&mut b, topic.as_bytes());
    packet(0xa2, &b)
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

/// A received PUBLISH.
#[derive(Debug, PartialEq)]
pub struct Publish {
    pub topic: String,
    pub qos: u8,
    /// Packet id (QoS 1 and 2).
    pub pid: Option<[u8; 2]>,
    pub payload: Vec<u8>,
}

/// Read a PUBLISH packet's body.
pub fn read_publish(head: u8, body: &[u8]) -> Option<Publish> {
    let qos = (head >> 1) & 3;
    let tl = u16::from_be_bytes([*body.first()?, *body.get(1)?]) as usize;
    let topic = String::from_utf8_lossy(body.get(2..2 + tl)?).into_owned();
    let mut at = 2 + tl;
    let pid = if qos > 0 {
        let p = [*body.get(at)?, *body.get(at + 1)?];
        at += 2;
        Some(p)
    } else {
        None
    };
    Some(Publish {
        topic,
        qos,
        pid,
        payload: body.get(at..).unwrap_or_default().to_vec(),
    })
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

trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

async fn open(url: &str, insecure: bool) -> Result<Box<dyn Io>, String> {
    let (tls, host, port) = address(url)?;
    let tcp = tokio::net::TcpStream::connect((host.as_str(), port))
        .await
        .map_err(|e| format!("Could not connect to {host}:{port}: {e}"))?;
    let _ = tcp.set_nodelay(true);
    if !tls {
        return Ok(Box::new(tcp));
    }
    Ok(Box::new(super::tls::connect(&host, tcp, insecure, false).await?))
}

fn random_id() -> String {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() ^ (d.as_secs() as u32))
        .unwrap_or(0);
    format!("apiferry-{n:08x}")
}

/// Read until one whole packet is in `buf`.
async fn read_packet(io: &mut Box<dyn Io>, buf: &mut Vec<u8>) -> Option<(u8, Vec<u8>)> {
    let mut chunk = [0u8; 4096];
    loop {
        if let Some((p, n)) = take_packet(buf) {
            buf.drain(..n);
            return Some(p);
        }
        match io.read(&mut chunk).await {
            Ok(n) if n > 0 => buf.extend_from_slice(&chunk[..n]),
            _ => return None,
        }
    }
}

/// The connection's task.
pub async fn run(plan: Plan, mut rx: UnboundedReceiver<Out>, sink: Sink) {
    let mut io = match tokio::time::timeout(Duration::from_secs(20), open(&plan.url, plan.insecure)).await {
        Ok(Ok(io)) => io,
        Ok(Err(e)) => return sink.emit(Ev::Error(e)),
        Err(_) => return sink.emit(Ev::Error("Could not connect: no answer within 20 s".into())),
    };
    let client_id = if plan.client_id.is_empty() {
        random_id()
    } else {
        plan.client_id.clone()
    };
    let user = Some(plan.user.as_str()).filter(|u| !u.is_empty());
    let pass = Some(plan.pass.as_str()).filter(|p| !p.is_empty());
    let lost = || Ev::Error("The broker didn't answer the MQTT connect (is it an MQTT port?)".into());
    if io.write_all(&connect_packet(&client_id, user, pass, KEEPALIVE)).await.is_err() {
        return sink.emit(lost());
    }
    let mut buf = vec![];
    let ack = match tokio::time::timeout(Duration::from_secs(20), read_packet(&mut io, &mut buf)).await {
        Ok(Some(a)) if a.0 >> 4 == 2 && a.1.len() >= 2 => a,
        _ => return sink.emit(lost()),
    };
    if ack.1[1] != 0 {
        return sink.emit(Ev::Error(format!(
            "The broker refused the connection: {}",
            connack_reason(ack.1[1])
        )));
    }
    sink.emit(Ev::Opened {
        status: 0,
        headers: vec![("Client ID".into(), client_id)],
        note: format!("Connected to {}", plan.url),
    });
    let mut next: u16 = 0;
    let mut id = || {
        next = next.wrapping_add(1).max(1);
        next
    };
    let mut pending: HashMap<u16, String> = HashMap::new();
    for t in &plan.subs {
        let i = id();
        pending.insert(i, t.clone());
        if io.write_all(&subscribe_packet(t, plan.qos, i)).await.is_err() {
            return sink.emit(Ev::Closed("Connection lost".into()));
        }
    }
    let mut ping = tokio::time::interval(Duration::from_secs(KEEPALIVE as u64 * 3 / 4));
    ping.tick().await;
    let mut chunk = vec![0u8; 16 * 1024];
    loop {
        tokio::select! {
            out = rx.recv() => {
                let bytes = match out {
                    Some(Out::Publish { topic, payload, qos, retain }) => publish_packet(&topic, &payload, qos, retain, id()),
                    Some(Out::Subscribe { topic, qos }) => {
                        let i = id();
                        pending.insert(i, topic.clone());
                        subscribe_packet(&topic, qos, i)
                    }
                    Some(Out::Unsubscribe(topic)) => {
                        sink.emit(Ev::Info(format!("Unsubscribed from {topic}")));
                        unsubscribe_packet(&topic, id())
                    }
                    Some(Out::Close) | None => {
                        let _ = io.write_all(&[0xe0, 0]).await;
                        return sink.emit(Ev::Closed("Disconnected".into()));
                    }
                    Some(_) => continue,
                };
                if io.write_all(&bytes).await.is_err() {
                    return sink.emit(Ev::Closed("Connection lost".into()));
                }
            }
            r = io.read(&mut chunk) => {
                let n = match r {
                    Ok(n) if n > 0 => n,
                    _ => return sink.emit(Ev::Closed("The broker closed the connection".into())),
                };
                buf.extend_from_slice(&chunk[..n]);
                while let Some(((head, body), used)) = take_packet(&buf) {
                    buf.drain(..used);
                    let reply = on_packet(head, &body, &mut pending, &sink);
                    if let Some(r) = reply {
                        if io.write_all(&r).await.is_err() {
                            return sink.emit(Ev::Closed("Connection lost".into()));
                        }
                    }
                }
            }
            _ = ping.tick() => {
                if io.write_all(&[0xc0, 0]).await.is_err() {
                    return sink.emit(Ev::Closed("Connection lost".into()));
                }
            }
        }
    }
}

/// Handle one packet from the broker; what to answer, if anything.
fn on_packet(head: u8, body: &[u8], pending: &mut HashMap<u16, String>, sink: &Sink) -> Option<Vec<u8>> {
    match head >> 4 {
        3 => {
            let Publish { topic, qos, pid, payload } = read_publish(head, body)?;
            let shown = match String::from_utf8(payload) {
                Ok(t) => Payload::Text(t),
                Err(e) => Payload::Binary(e.into_bytes()),
            };
            sink.msg(topic, shown);
            pid.map(|p| vec![if qos == 1 { 0x40 } else { 0x50 }, 2, p[0], p[1]])
            // PUBACK / PUBREC
        }
        5 if body.len() >= 2 => Some(vec![0x62, 2, body[0], body[1]]), // PUBREC → PUBREL
        6 if body.len() >= 2 => Some(vec![0x70, 2, body[0], body[1]]), // PUBREL → PUBCOMP
        9 if body.len() >= 3 => {
            let pid = u16::from_be_bytes([body[0], body[1]]);
            let topic = pending.remove(&pid).unwrap_or_default();
            sink.emit(Ev::Info(if body[2] == 0x80 {
                format!("The broker refused the subscription to {topic}")
            } else {
                format!("Subscribed to {topic} (QoS {})", body[2])
            }));
            None
        }
        _ => None, // PUBACK, PUBCOMP, UNSUBACK, PINGRESP
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets() {
        let c = connect_packet("id", Some("u"), Some("p"), 60);
        assert_eq!(
            c,
            [0x10, 20, 0, 4, b'M', b'Q', b'T', b'T', 4, 0xc2, 0, 60, 0, 2, b'i', b'd', 0, 1, b'u', 0, 1, b'p']
        );
        let p = publish_packet("a/b", b"hi", 1, true, 7);
        assert_eq!(p, [0x33, 9, 0, 3, b'a', b'/', b'b', 0, 7, b'h', b'i']);
        assert_eq!(subscribe_packet("t", 1, 2), [0x82, 6, 0, 2, 0, 1, b't', 1]);
        let big = packet(0x30, &[0u8; 200]);
        assert_eq!(&big[..3], &[0x30, 0xc8, 0x01]);
        let ((h, body), used) = take_packet(&big).unwrap();
        assert_eq!((h, body.len(), used), (0x30, 200, 203));
        assert!(take_packet(&big[..100]).is_none());
        let ((h, body), _) = take_packet(&p).unwrap();
        let p = read_publish(h, &body).unwrap();
        assert_eq!(
            (p.topic.as_str(), p.qos, p.pid, p.payload.as_slice()),
            ("a/b", 1, Some([0, 7]), &b"hi"[..])
        );
    }

    #[test]
    fn addresses() {
        assert_eq!(address("mqtt://broker.local"), Ok((false, "broker.local".into(), 1883)));
        assert_eq!(address("MQTTS://b:9999/x"), Ok((true, "b".into(), 9999)));
        assert_eq!(address("mqtts://[::1]"), Ok((true, "::1".into(), 8883)));
        assert!(address("mqtt://").is_err() && address("mqtt://h:no").is_err());
        assert!(is_mqtt(" mqtt://x") && !is_mqtt("ws://x"));
    }

    #[test]
    fn answers_the_broker() {
        let sink = Sink::new(None, 1, 1);
        let mut pending = HashMap::from([(3u16, "a/#".to_string())]);
        assert_eq!(on_packet(0x90, &[0, 3, 1], &mut pending, &sink), None);
        let pubq1 = publish_packet("a/b", b"x", 1, false, 9);
        let ((h, body), _) = take_packet(&pubq1).unwrap();
        assert_eq!(on_packet(h, &body, &mut pending, &sink), Some(vec![0x40, 2, 0, 9]));
        let (evs, _) = sink.take();
        assert!(matches!(&evs[0], super::super::Ev::Info(t) if t.contains("a/#")));
        assert!(matches!(&evs[1], super::super::Ev::Msg(m) if m.label == "a/b"));
    }
}
