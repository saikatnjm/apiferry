//! Server-Sent Events: a GET that stays open, read piece by piece as the server writes (reqwest,
//! already in the build), and split into events by the small parser below (the `text/event-stream`
//! format: `event:`, `data:`, `id:` and `retry:` lines, a blank line ending each event).
use super::{Ev, Out, Payload, Sink};
use std::sync::OnceLock;
use std::time::Duration;
use tokio::sync::mpsc::UnboundedReceiver;

/// Everything a stream needs, worked out on the UI thread.
#[derive(Debug, Clone)]
pub struct Plan {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub insecure: bool,
}

/// One event from the stream.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    /// The `event:` type ("message" when the server gives none).
    pub event: String,
    pub data: String,
    /// The last `id:` seen.
    pub id: String,
}

/// Reads the event stream as it arrives, in pieces of any size.
#[derive(Debug, Default)]
pub struct Parser {
    buf: Vec<u8>,
    event: String,
    data: String,
    has_data: bool,
    started: bool,
    /// The last event id.
    pub last_id: String,
    /// The reconnection time the server asked for (ms).
    pub retry: Option<u64>,
}

impl Parser {
    /// Feed a piece of the stream; returns the events it completed.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<Event> {
        self.buf.extend_from_slice(bytes);
        if !self.started && self.buf.len() >= 3 {
            self.started = true;
            if self.buf.starts_with(&[0xef, 0xbb, 0xbf]) {
                self.buf.drain(..3);
            }
        }
        let mut out = vec![];
        let mut at = 0;
        while let Some(rel) = self.buf[at..].iter().position(|&b| b == b'\n' || b == b'\r') {
            let end = at + rel;
            let next = match self.buf[end] {
                b'\r' => match self.buf.get(end + 1) {
                    Some(b'\n') => end + 2,
                    Some(_) => end + 1,
                    None => break, // a "\r" at the very end: wait to see if "\n" follows
                },
                _ => end + 1,
            };
            let line = String::from_utf8_lossy(&self.buf[at..end]).into_owned();
            at = next;
            if let Some(ev) = self.line(&line) {
                out.push(ev);
            }
        }
        self.buf.drain(..at);
        out
    }

    fn line(&mut self, line: &str) -> Option<Event> {
        if line.is_empty() {
            return self.dispatch();
        }
        if line.starts_with(':') {
            return None; // a comment (servers send these to keep the connection open)
        }
        let (field, value) = match line.split_once(':') {
            Some((f, v)) => (f, v.strip_prefix(' ').unwrap_or(v)),
            None => (line, ""),
        };
        match field {
            "event" => self.event = value.to_string(),
            "data" => {
                if self.has_data {
                    self.data.push('\n');
                }
                self.data.push_str(value);
                self.has_data = true;
            }
            "id" if !value.contains('\0') => self.last_id = value.to_string(),
            "retry" => {
                if let Ok(ms) = value.parse() {
                    self.retry = Some(ms);
                }
            }
            _ => {}
        }
        None
    }

    fn dispatch(&mut self) -> Option<Event> {
        let event = std::mem::take(&mut self.event);
        if !self.has_data {
            return None;
        }
        self.has_data = false;
        Some(Event {
            event: if event.is_empty() { "message".into() } else { event },
            data: std::mem::take(&mut self.data),
            id: self.last_id.clone(),
        })
    }
}

fn client(insecure: bool) -> Result<reqwest::Client, String> {
    static CLIENTS: [OnceLock<reqwest::Client>; 2] = [OnceLock::new(), OnceLock::new()];
    if let Some(c) = CLIENTS[insecure as usize].get() {
        return Ok(c.clone());
    }
    let c = reqwest::Client::builder()
        .danger_accept_invalid_certs(insecure)
        .connect_timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())?;
    Ok(CLIENTS[insecure as usize].get_or_init(|| c).clone())
}

/// The stream's task: connect, then report each event until either side stops.
pub async fn run(plan: Plan, mut rx: UnboundedReceiver<Out>, sink: Sink) {
    let c = match client(plan.insecure) {
        Ok(c) => c,
        Err(e) => return sink.emit(Ev::Error(format!("Could not connect: {e}"))),
    };
    let mut b = c.get(&plan.url);
    let has = |n: &str| plan.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case(n));
    if !has("accept") {
        b = b.header("Accept", "text/event-stream");
    }
    if !has("cache-control") {
        b = b.header("Cache-Control", "no-cache");
    }
    for (k, v) in &plan.headers {
        b = b.header(k.as_str(), v.as_str());
    }
    let mut resp = tokio::select! {
        r = b.send() => match r {
            Ok(r) => r,
            Err(e) => return sink.emit(Ev::Error(format!("Could not connect: {}", short(&e)))),
        },
        _ = super::stop_asked(&mut rx) => return sink.emit(Ev::Closed("Stopped connecting".into())),
    };
    let status = resp.status();
    let headers: Vec<(String, String)> = resp
        .headers()
        .iter()
        .map(|(k, v)| (k.to_string(), String::from_utf8_lossy(v.as_bytes()).into_owned()))
        .collect();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        let body: String = body.chars().take(300).collect();
        return sink.emit(Ev::Error(format!(
            "The server answered {status}{}",
            if body.trim().is_empty() {
                String::new()
            } else {
                format!(": {}", body.trim())
            }
        )));
    }
    let kind = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    sink.emit(Ev::Opened {
        status: status.as_u16(),
        headers,
        note: format!("Connected to {}", plan.url),
    });
    if !kind.starts_with("text/event-stream") {
        sink.emit(Ev::Info(format!(
            "The server sent \"{}\", not an event stream: events may not show",
            if kind.is_empty() { "no content type" } else { &kind }
        )));
    }
    let mut parser = Parser::default();
    loop {
        tokio::select! {
            _ = super::stop_asked(&mut rx) => return sink.emit(Ev::Closed("Disconnected".into())),
            c = resp.chunk() => match c {
                Ok(Some(bytes)) => {
                    for ev in parser.feed(&bytes) {
                        sink.msg(ev.event, Payload::Text(ev.data));
                    }
                }
                Ok(None) => return sink.emit(Ev::Closed("The server ended the stream".into())),
                Err(e) => return sink.emit(Ev::Error(format!("Connection lost: {}", short(&e)))),
            }
        }
    }
}

fn short(e: &reqwest::Error) -> String {
    if e.is_connect() {
        "connection refused or no route".into()
    } else if e.is_timeout() {
        "timed out".into()
    } else {
        let s = e.to_string();
        s.split(": ").last().unwrap_or(&s).to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(p: &mut Parser, s: &str) -> Vec<(String, String)> {
        p.feed(s.as_bytes()).into_iter().map(|e| (e.event, e.data)).collect()
    }

    #[test]
    fn parses_events_and_fields() {
        let mut p = Parser::default();
        let evs = all(
            &mut p,
            ": hello\n\ndata: one\n\nevent: tick\nid: 7\ndata: a\ndata:b\n\nretry: 3000\n\n",
        );
        assert_eq!(evs, [("message".into(), "one".into()), ("tick".into(), "a\nb".into())]);
        assert_eq!(p.last_id, "7");
        assert_eq!(p.retry, Some(3000));
    }

    #[test]
    fn events_split_across_pieces_and_line_endings() {
        let mut p = Parser::default();
        assert!(all(&mut p, "\u{feff}da").is_empty());
        assert!(all(&mut p, "ta: hel").is_empty());
        assert!(all(&mut p, "lo\r").is_empty());
        assert_eq!(all(&mut p, "\n\r\n"), [("message".into(), "hello".into())]);
        assert_eq!(
            all(&mut p, "data: x\r\rdata: y\n\n"),
            [("message".into(), "x".into()), ("message".into(), "y".into())]
        );
        // a multi-byte character cut in two
        let bytes = "data: Grüße\n\n".as_bytes();
        let (a, b) = bytes.split_at(9);
        assert!(p.feed(a).is_empty());
        assert_eq!(p.feed(b)[0].data, "Grüße");
    }

    #[test]
    fn an_event_with_no_data_is_not_sent() {
        let mut p = Parser::default();
        assert!(all(&mut p, "event: ping\n\n").is_empty());
        assert_eq!(all(&mut p, "data\n\n"), [("message".into(), "".into())]);
    }
}
