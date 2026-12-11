//! Socket.IO requests (Socket.IO v3/v4 servers: Engine.IO protocol 4) over a plain WebSocket.
//! Only the text protocol: the handshake URL, and encoding / decoding packets. The app's WebSocket
//! relay carries the frames, so no Socket.IO library is needed.
use serde_json::Value;

/// One incoming Engine.IO / Socket.IO packet.
#[derive(Debug, PartialEq)]
pub enum Packet {
    /// Engine.IO "open" (handshake data): answer with a namespace connect.
    Open,
    /// Engine.IO ping: answer with a pong.
    Ping,
    /// Engine.IO close.
    Close,
    /// Connected to a namespace.
    Connect { ns: String, sid: String },
    /// The server ended the namespace connection.
    Disconnect { ns: String },
    Event { ns: String, id: Option<u64>, name: String, args: Vec<Value> },
    Ack { ns: String, id: u64, args: Vec<Value> },
    ConnectError { ns: String, message: String },
    /// Binary events (attachments) are not supported.
    Binary,
    /// Anything else (pongs, upgrades, noop): ignored.
    Other,
}

/// `http://host:3000/admin?x=1` → (`ws://host:3000/socket.io/?EIO=4&transport=websocket&x=1`, `/admin`).
/// The URL's path is the namespace, as in Postman; `path` is the server's handshake path.
pub fn handshake_url(url: &str, path: &str) -> Result<(String, String), String> {
    let (scheme, rest) = url.split_once("://").ok_or("A Socket.IO URL starts with http://, https://, ws:// or wss://")?;
    let scheme = match scheme.to_ascii_lowercase().as_str() {
        "http" | "ws" => "ws",
        "https" | "wss" => "wss",
        _ => return Err("A Socket.IO URL starts with http://, https://, ws:// or wss://".into()),
    };
    let (before_query, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (host, ns) = match before_query.find('/') {
        Some(i) => (&before_query[..i], &before_query[i..]),
        None => (before_query, "/"),
    };
    if host.is_empty() {
        return Err("Enter a host, e.g. http://localhost:3000".into());
    }
    let ns = match ns.trim_end_matches('/') {
        "" => "/".to_string(),
        n => n.to_string(),
    };
    let path = format!("/{}/", path.trim().trim_matches('/'));
    let path = if path == "//" { "/socket.io/".to_string() } else { path };
    let extra = if query.is_empty() { String::new() } else { format!("&{query}") };
    Ok((format!("{scheme}://{host}{path}?EIO=4&transport=websocket{extra}"), ns))
}

fn ns_prefix(ns: &str) -> String {
    if ns == "/" { String::new() } else { format!("{ns},") }
}

/// Join a namespace (sent after the Engine.IO open packet).
pub fn connect(ns: &str) -> String {
    format!("40{}", ns_prefix(ns))
}

/// An event: `42/ns,7["name",arg...]` (with an ack id when an acknowledgement is wanted).
pub fn event(ns: &str, id: Option<u64>, name: &str, args: &[Value]) -> String {
    let mut list = vec![Value::String(name.to_string())];
    list.extend(args.iter().cloned());
    format!("42{}{}{}", ns_prefix(ns), id.map(|i| i.to_string()).unwrap_or_default(), Value::Array(list))
}

/// Split `/ns,rest` into (`/ns`, `rest`); no namespace means "/".
fn split_ns(s: &str) -> (String, &str) {
    if s.starts_with('/') {
        match s.find(',') {
            Some(i) => (s[..i].to_string(), &s[i + 1..]),
            None => (s.to_string(), ""),
        }
    } else {
        ("/".to_string(), s)
    }
}

/// Split a leading ack id off `12[...]`.
fn split_id(s: &str) -> (Option<u64>, &str) {
    let n = s.bytes().take_while(|b| b.is_ascii_digit()).count();
    (s[..n].parse().ok(), &s[n..])
}

pub fn parse(text: &str) -> Packet {
    let mut chars = text.chars();
    match chars.next() {
        Some('0') => Packet::Open,
        Some('1') => Packet::Close,
        Some('2') => Packet::Ping,
        Some('4') => {
            let body = chars.as_str();
            let Some(kind) = body.chars().next() else { return Packet::Other };
            let (ns, rest) = split_ns(&body[1..]);
            match kind {
                '0' => {
                    let v: Value = serde_json::from_str(rest).unwrap_or(Value::Null);
                    Packet::Connect { ns, sid: v["sid"].as_str().unwrap_or("").to_string() }
                }
                '1' => Packet::Disconnect { ns },
                '2' => {
                    let (id, json) = split_id(rest);
                    let mut list = match serde_json::from_str(json) {
                        Ok(Value::Array(a)) => a,
                        _ => return Packet::Other,
                    };
                    if list.is_empty() {
                        return Packet::Other;
                    }
                    let name = match list.remove(0) {
                        Value::String(s) => s,
                        v => v.to_string(),
                    };
                    Packet::Event { ns, id, name, args: list }
                }
                '3' => {
                    let (id, json) = split_id(rest);
                    let args = match serde_json::from_str(json) {
                        Ok(Value::Array(a)) => a,
                        _ => vec![],
                    };
                    Packet::Ack { ns, id: id.unwrap_or(0), args }
                }
                '4' => {
                    let v: Value = serde_json::from_str(rest).unwrap_or(Value::Null);
                    let message = v["message"].as_str().map(str::to_string).unwrap_or_else(|| if v.is_null() { rest.to_string() } else { v.to_string() });
                    Packet::ConnectError { ns, message }
                }
                '5' | '6' => Packet::Binary,
                _ => Packet::Other,
            }
        }
        _ => Packet::Other,
    }
}

/// Arguments as shown in the message log: one value as itself, several as a JSON array.
pub fn show_args(args: &[Value]) -> String {
    match args {
        [] => String::new(),
        [Value::String(s)] => s.clone(),
        [v] => v.to_string(),
        many => Value::Array(many.to_vec()).to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn urls() {
        assert_eq!(handshake_url("http://localhost:3000", "/socket.io").unwrap(), ("ws://localhost:3000/socket.io/?EIO=4&transport=websocket".into(), "/".into()));
        assert_eq!(handshake_url("https://api.example.com/admin/?token=1", "").unwrap(), ("wss://api.example.com/socket.io/?EIO=4&transport=websocket&token=1".into(), "/admin".into()));
        assert_eq!(handshake_url("ws://h:1/", "/custom/path/").unwrap().0, "ws://h:1/custom/path/?EIO=4&transport=websocket");
        assert!(handshake_url("localhost:3000", "").is_err());
        assert!(handshake_url("ftp://x", "").is_err());
    }

    #[test]
    fn packets() {
        assert_eq!(parse(r#"0{"sid":"a","pingInterval":25000}"#), Packet::Open);
        assert_eq!(parse("2"), Packet::Ping);
        assert_eq!(parse(r#"40{"sid":"xyz"}"#), Packet::Connect { ns: "/".into(), sid: "xyz".into() });
        assert_eq!(parse(r#"40/admin,{"sid":"q"}"#), Packet::Connect { ns: "/admin".into(), sid: "q".into() });
        assert_eq!(parse(r#"42["chat",{"a":1},"x"]"#), Packet::Event { ns: "/".into(), id: None, name: "chat".into(), args: vec![json!({"a":1}), json!("x")] });
        assert_eq!(parse(r#"42/admin,5["hi"]"#), Packet::Event { ns: "/admin".into(), id: Some(5), name: "hi".into(), args: vec![] });
        assert_eq!(parse(r#"4312["ok"]"#), Packet::Ack { ns: "/".into(), id: 12, args: vec![json!("ok")] });
        assert_eq!(parse(r#"44{"message":"Not authorized"}"#), Packet::ConnectError { ns: "/".into(), message: "Not authorized".into() });
        assert_eq!(parse("41"), Packet::Disconnect { ns: "/".into() });
        assert_eq!(parse(r#"451-["up",{"_placeholder":true,"num":0}]"#), Packet::Binary);
        assert_eq!(parse("3"), Packet::Other);
    }

    #[test]
    fn encoding() {
        assert_eq!(connect("/"), "40");
        assert_eq!(connect("/admin"), "40/admin,");
        assert_eq!(event("/", None, "chat", &[json!("hi")]), r#"42["chat","hi"]"#);
        assert_eq!(event("/admin", Some(3), "x", &[]), r#"42/admin,3["x"]"#);
        assert_eq!(show_args(&[json!("a")]), "a");
        assert_eq!(show_args(&[json!(1), json!(2)]), "[1,2]");
    }
}
