//! WebSocket and Socket.IO connections, made straight from this PC (tokio-tungstenite, already
//! used for live sync). Socket.IO (v3/v4 servers) is spoken over the same socket with
//! `apiferry_core::socketio`: the handshake URL, joining the namespace, answering pings and
//! acknowledgement requests.
use super::{Ev, Out, Payload, Sink};
use apiferry_core::socketio::{self, Packet};
use futures_util::{SinkExt, StreamExt};
use std::time::Duration;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio_tungstenite::tungstenite::{self, client::IntoClientRequest, protocol::WebSocketConfig, Message};

/// The biggest message accepted (as the server's relay).
const MAX_MSG: usize = 16 * 1024 * 1024;

/// Everything a connection needs, worked out on the UI thread.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// The ws:// or wss:// address actually dialled.
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub insecure: bool,
    /// Socket.IO: the namespace to join.
    pub sio_ns: Option<String>,
}

/// Work out the address. `url` has variables filled in; `sio_path` is Some for Socket.IO (the
/// server's handshake path, empty for the default).
pub fn plan(url: &str, headers: Vec<(String, String)>, insecure: bool, sio_path: Option<&str>) -> Result<Plan, String> {
    let (url, sio_ns) = match sio_path {
        Some(path) => {
            let (u, ns) = socketio::handshake_url(url, path)?;
            (u, Some(ns))
        }
        None => (url.replacen("http://", "ws://", 1).replacen("https://", "wss://", 1), None),
    };
    if !(url.starts_with("ws://") || url.starts_with("wss://")) {
        return Err("A WebSocket URL starts with ws:// or wss://".into());
    }
    Ok(Plan {
        url,
        headers,
        insecure,
        sio_ns,
    })
}

/// The connection's task: connect, then pass messages both ways until either side closes.
pub async fn run(plan: Plan, mut rx: UnboundedReceiver<Out>, sink: Sink) {
    let mut req = match plan.url.as_str().into_client_request() {
        Ok(r) => r,
        Err(e) => return sink.emit(Ev::Error(format!("This WebSocket address doesn't work: {e}"))),
    };
    for (k, v) in &plan.headers {
        match (
            tungstenite::http::HeaderName::from_bytes(k.trim().as_bytes()),
            tungstenite::http::HeaderValue::from_str(v),
        ) {
            (Ok(k), Ok(v)) => {
                req.headers_mut().append(k, v);
            }
            _ => sink.emit(Ev::Info(format!("Header \"{k}\" was left out: it isn't a valid header"))),
        }
    }
    let tls = match super::tls::config(plan.insecure, false) {
        Ok(c) => c,
        Err(e) => return sink.emit(Ev::Error(e)),
    };
    let cfg = WebSocketConfig::default()
        .max_message_size(Some(MAX_MSG))
        .max_frame_size(Some(MAX_MSG));
    let connect = tokio_tungstenite::connect_async_tls_with_config(req, Some(cfg), true, Some(tokio_tungstenite::Connector::Rustls(tls)));
    let (socket, resp) = match tokio::time::timeout(Duration::from_secs(20), connect).await {
        Ok(Ok(x)) => x,
        Ok(Err(e)) => return sink.emit(Ev::Error(format!("Could not connect: {}", plain_error(&e)))),
        Err(_) => return sink.emit(Ev::Error("Could not connect: no answer within 20 s".into())),
    };
    let status = resp.status().as_u16();
    let headers: Vec<(String, String)> = resp
        .headers()
        .iter()
        .map(|(k, v)| (k.to_string(), String::from_utf8_lossy(v.as_bytes()).into_owned()))
        .collect();
    let (mut tx, mut trx) = socket.split();
    let mut sio = plan.sio_ns.map(|ns| SioConn {
        ns,
        headers: headers.clone(),
    });
    if sio.is_none() {
        sink.emit(Ev::Opened {
            status,
            headers,
            note: format!("Connected to {}", plan.url),
        });
    }
    loop {
        tokio::select! {
            out = rx.recv() => {
                let msg = match out {
                    Some(Out::Text(t)) => Message::Text(t.into()),
                    Some(Out::Binary(b)) => Message::Binary(b.into()),
                    Some(Out::Close) | None => {
                        if let Some(s) = &sio {
                            let _ = tx.send(Message::Text(format!("41{}", ns_prefix(&s.ns)).into())).await;
                        }
                        let _ = tx.send(Message::Close(None)).await;
                        let reply = tokio::time::timeout(Duration::from_secs(3), wait_close(&mut trx)).await.ok().flatten();
                        return sink.emit(Ev::Closed(match reply {
                            Some(code) => format!("Disconnected ({code})"),
                            None => "Disconnected".into(),
                        }));
                    }
                    Some(_) => continue,
                };
                if let Err(e) = tx.send(msg).await {
                    return sink.emit(Ev::Error(format!("Send failed: {}", plain_error(&e))));
                }
            }
            m = trx.next() => {
                match m {
                    Some(Ok(Message::Text(t))) => match &mut sio {
                        Some(s) => match s.on_frame(t.as_str(), &sink) {
                            SioStep::Reply(r) => {
                                if tx.send(Message::Text(r.into())).await.is_err() {
                                    return sink.emit(Ev::Closed("Connection lost".into()));
                                }
                            }
                            SioStep::Stop => return,
                            SioStep::Go => {}
                        },
                        None => sink.msg("", Payload::Text(t.as_str().to_string())),
                    },
                    Some(Ok(Message::Binary(b))) => sink.msg("", Payload::Binary(b.to_vec())),
                    Some(Ok(Message::Close(f))) => {
                        let why = match f {
                            Some(f) if !f.reason.is_empty() => format!("{}: {}", u16::from(f.code), f.reason),
                            Some(f) => u16::from(f.code).to_string(),
                            None => "1005".into(),
                        };
                        return sink.emit(Ev::Closed(format!("The server closed the connection ({why})")));
                    }
                    Some(Ok(_)) => {} // pings and pongs: tungstenite answers pings itself
                    Some(Err(tungstenite::Error::Protocol(tungstenite::error::ProtocolError::ResetWithoutClosingHandshake))) | None => {
                        return sink.emit(Ev::Closed("The server closed the connection (1006)".into()));
                    }
                    Some(Err(e)) => return sink.emit(Ev::Error(format!("Connection lost: {}", plain_error(&e)))),
                }
            }
        }
    }
}

/// Wait for the server's close frame; its code.
async fn wait_close<S>(rx: &mut S) -> Option<u16>
where
    S: futures_util::Stream<Item = Result<Message, tungstenite::Error>> + Unpin,
{
    while let Some(Ok(m)) = rx.next().await {
        if let Message::Close(f) = m {
            return Some(f.map(|f| u16::from(f.code)).unwrap_or(1005));
        }
    }
    None
}

fn plain_error(e: &tungstenite::Error) -> String {
    match e {
        tungstenite::Error::Http(r) => format!("the server answered {} instead of switching to WebSocket", r.status()),
        tungstenite::Error::Io(e) => e.to_string(),
        other => other.to_string(),
    }
}

fn ns_prefix(ns: &str) -> String {
    if ns == "/" {
        String::new()
    } else {
        format!("{ns},")
    }
}

/// The Socket.IO side of a connection.
struct SioConn {
    ns: String,
    /// The WebSocket handshake's headers, reported once the namespace is joined.
    headers: Vec<(String, String)>,
}

/// What to do after a Socket.IO frame.
#[derive(Debug, PartialEq)]
enum SioStep {
    Go,
    Reply(String),
    Stop,
}

impl SioConn {
    fn on_frame(&mut self, text: &str, sink: &Sink) -> SioStep {
        match socketio::parse(text) {
            Packet::Open => SioStep::Reply(socketio::connect(&self.ns)),
            Packet::Ping => SioStep::Reply("3".into()),
            Packet::Connect { ns, sid } => {
                sink.emit(Ev::Opened {
                    status: 101,
                    headers: std::mem::take(&mut self.headers),
                    note: format!("Connected to namespace {ns} (id {sid})"),
                });
                SioStep::Go
            }
            Packet::Event { name, args, id, .. } => {
                sink.msg(name, Payload::Text(socketio::show_args(&args)));
                match id {
                    // the server asked for an acknowledgement: send an empty one
                    Some(id) => SioStep::Reply(format!("43{}{id}[]", ns_prefix(&self.ns))),
                    None => SioStep::Go,
                }
            }
            Packet::Ack { id, args, .. } => {
                sink.msg(format!("ack {id}"), Payload::Text(socketio::show_args(&args)));
                SioStep::Go
            }
            Packet::ConnectError { message, .. } => {
                sink.emit(Ev::Error(format!("The server refused the connection: {message}")));
                SioStep::Stop
            }
            Packet::Disconnect { ns } => {
                sink.emit(Ev::Closed(format!("The server closed namespace {ns}")));
                SioStep::Stop
            }
            Packet::Close => {
                sink.emit(Ev::Closed("The server closed the connection".into()));
                SioStep::Stop
            }
            Packet::Binary => {
                sink.emit(Ev::Info("A binary event arrived (binary events are not shown)".into()));
                SioStep::Go
            }
            Packet::Other => SioStep::Go,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plans_addresses() {
        let p = plan("https://echo.test/socket", vec![], false, None).unwrap();
        assert_eq!(p.url, "wss://echo.test/socket");
        assert!(plan("ftp://x", vec![], false, None).is_err());
        let p = plan("http://localhost:3000/admin", vec![], false, Some("")).unwrap();
        assert_eq!(p.url, "ws://localhost:3000/socket.io/?EIO=4&transport=websocket");
        assert_eq!(p.sio_ns.as_deref(), Some("/admin"));
    }

    #[test]
    fn socketio_handshake_and_events() {
        let sink = Sink::new(None, 1, 1);
        let mut s = SioConn {
            ns: "/admin".into(),
            headers: vec![],
        };
        assert_eq!(s.on_frame("0{\"sid\":\"x\"}", &sink), SioStep::Reply("40/admin,".into()));
        assert_eq!(s.on_frame("2", &sink), SioStep::Reply("3".into()));
        assert_eq!(s.on_frame("40/admin,{\"sid\":\"abc\"}", &sink), SioStep::Go);
        assert_eq!(s.on_frame("42/admin,5[\"hi\",1]", &sink), SioStep::Reply("43/admin,5[]".into()));
        assert_eq!(s.on_frame("41/admin,", &sink), SioStep::Stop);
        let (evs, _) = sink.take();
        assert!(matches!(&evs[0], Ev::Opened { note, .. } if note.contains("abc")));
        assert!(matches!(&evs[1], Ev::Msg(m) if m.label == "hi" && m.body == Payload::Text("1".into())));
        assert!(matches!(&evs[2], Ev::Closed(_)));
    }
}
