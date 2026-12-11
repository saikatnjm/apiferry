//! The message log of a connection: what was sent and received, with its time and size. The log
//! is capped ([`MAX_MESSAGES`]) so a busy stream can't use up memory: the oldest messages go first.
//! Searching it is cached by the caller through [`Log::version`].
use std::collections::VecDeque;

/// How many messages a log keeps.
pub const MAX_MESSAGES: usize = 2000;

/// Which way a message went (or a note from the app).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    /// Sent by this app.
    Sent,
    /// Received from the server.
    Received,
    /// A note: connected, subscribed, disconnected...
    Info,
    /// Something went wrong.
    Error,
}

/// Which messages the log shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DirFilter {
    /// Everything.
    #[default]
    All,
    /// Only what was sent.
    Sent,
    /// Only what was received.
    Received,
}

impl DirFilter {
    /// Whether a message going this way is shown.
    pub fn keeps(self, d: Dir) -> bool {
        match self {
            DirFilter::All => true,
            DirFilter::Sent => d == Dir::Sent,
            DirFilter::Received => d == Dir::Received,
        }
    }
}

/// A message's content.
#[derive(Clone, Debug, PartialEq)]
pub enum Payload {
    /// Text (or JSON).
    Text(String),
    /// Bytes, shown as hex.
    Binary(Vec<u8>),
}

impl Payload {
    /// Size in bytes.
    pub fn len(&self) -> usize {
        match self {
            Payload::Text(t) => t.len(),
            Payload::Binary(b) => b.len(),
        }
    }

    /// True when there is no content.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// One line for the list: the first line of text (at most `max` characters), or a note for bytes.
    pub fn preview(&self, max: usize) -> String {
        match self {
            Payload::Text(t) => {
                let line = t.lines().next().unwrap_or("");
                let mut s: String = line.chars().take(max).collect();
                if s.len() < line.len() || t.contains('\n') {
                    s.push_str(" …");
                }
                s
            }
            Payload::Binary(b) => {
                let head: Vec<u8> = b.iter().take(16).copied().collect();
                format!("Binary ({} bytes): {}", b.len(), super::hex::encode(&head))
            }
        }
    }

    /// The whole message for the detail view: JSON tidied, bytes as a hex dump.
    pub fn full(&self) -> String {
        match self {
            Payload::Text(t) => pretty(t).unwrap_or_else(|| t.clone()),
            Payload::Binary(b) => super::hex::dump(b),
        }
    }

    /// The text as it is (bytes as hex), for copying.
    pub fn raw(&self) -> String {
        match self {
            Payload::Text(t) => t.clone(),
            Payload::Binary(b) => super::hex::encode(b),
        }
    }

    /// Case-insensitive search; `needle` must already be lowercase.
    fn contains(&self, needle: &str) -> bool {
        match self {
            Payload::Text(t) => contains_lower(t, needle),
            Payload::Binary(b) => super::hex::encode(b).contains(needle),
        }
    }
}

/// `haystack` contains `needle` (lowercase), ignoring case, without copying short ASCII texts.
fn contains_lower(haystack: &str, needle: &str) -> bool {
    if haystack.is_ascii() && needle.is_ascii() {
        let (h, n) = (haystack.as_bytes(), needle.as_bytes());
        return n.is_empty() || h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n));
    }
    haystack.to_lowercase().contains(needle)
}

/// JSON objects and arrays, tidied; None for anything else.
pub fn pretty(text: &str) -> Option<String> {
    let t = text.trim_start();
    if !(t.starts_with('{') || t.starts_with('[')) {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    serde_json::to_string_pretty(&v).ok()
}

/// One entry of the log.
#[derive(Clone, Debug, PartialEq)]
pub struct Msg {
    /// Set by the log: grows by one per message, never reused.
    pub id: u64,
    pub dir: Dir,
    /// Unix ms.
    pub at_ms: u64,
    /// Socket.IO event, MQTT topic, Server-Sent Event type or gRPC note (may be empty).
    pub label: String,
    pub body: Payload,
}

impl Msg {
    /// A message stamped with the current time.
    pub fn new(dir: Dir, label: impl Into<String>, body: Payload) -> Msg {
        Msg {
            id: 0,
            dir,
            at_ms: crate::state::now_ms(),
            label: label.into(),
            body,
        }
    }

    /// A text message.
    pub fn text(dir: Dir, label: impl Into<String>, text: impl Into<String>) -> Msg {
        Msg::new(dir, label, Payload::Text(text.into()))
    }

    /// Whether the message matches a search (lowercase) and a direction filter.
    pub fn matches(&self, needle: &str, dirs: DirFilter) -> bool {
        dirs.keeps(self.dir) && (needle.is_empty() || contains_lower(&self.label, needle) || self.body.contains(needle))
    }
}

/// The capped list of messages.
#[derive(Debug, Default)]
pub struct Log {
    items: VecDeque<Msg>,
    next: u64,
    /// How many old messages were let go to stay under the cap.
    pub dropped: u64,
    version: u64,
}

impl Log {
    /// Add a message (it gets its id here). Drops the oldest one past [`MAX_MESSAGES`].
    pub fn push(&mut self, mut m: Msg) {
        self.next += 1;
        m.id = self.next;
        self.items.push_back(m);
        while self.items.len() > MAX_MESSAGES {
            self.items.pop_front();
            self.dropped += 1;
        }
        self.version += 1;
    }

    /// Number of messages kept.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// True when the log is empty.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Forget every message.
    pub fn clear(&mut self) {
        self.items.clear();
        self.dropped = 0;
        self.version += 1;
    }

    /// Changes whenever the log does (for caching search results).
    pub fn version(&self) -> u64 {
        self.version
    }

    /// The message with this id, if still kept.
    pub fn get(&self, id: u64) -> Option<&Msg> {
        let first = self.items.front()?.id;
        let i = id.checked_sub(first)? as usize;
        self.items.get(i).filter(|m| m.id == id)
    }

    /// Every message, oldest first.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &Msg> {
        self.items.iter()
    }

    /// Ids of the messages that match, newest first. `query` is any case.
    pub fn matching(&self, query: &str, dirs: DirFilter) -> Vec<u64> {
        let needle = query.trim().to_lowercase();
        self.items.iter().rev().filter(|m| m.matches(&needle, dirs)).map(|m| m.id).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(dir: Dir, t: &str) -> Msg {
        Msg::text(dir, "", t)
    }

    #[test]
    fn log_is_capped_and_keeps_the_newest() {
        let mut log = Log::default();
        for i in 0..MAX_MESSAGES + 25 {
            log.push(msg(Dir::Received, &format!("m{i}")));
        }
        assert_eq!(log.len(), MAX_MESSAGES);
        assert_eq!(log.dropped, 25);
        let first = log.iter().next().map(|m| m.body.raw());
        assert_eq!(first.as_deref(), Some("m25"));
        // ids keep growing and still find their message
        let last = log.iter().last().map(|m| m.id).unwrap_or_default();
        assert_eq!(log.get(last).map(|m| m.body.raw()), Some(format!("m{}", MAX_MESSAGES + 24)));
        assert!(log.get(1).is_none(), "dropped messages are gone");
        let v = log.version();
        log.clear();
        assert!(log.is_empty() && log.version() > v && log.dropped == 0);
    }

    #[test]
    fn search_and_direction_filter() {
        let mut log = Log::default();
        log.push(msg(Dir::Sent, "Hello World"));
        log.push(msg(Dir::Received, "{\"user\":\"Ada\"}"));
        log.push(Msg::text(Dir::Received, "news", "x"));
        log.push(Msg::new(Dir::Received, "", Payload::Binary(vec![0xde, 0xad])));
        assert_eq!(log.matching("", DirFilter::All), vec![4, 3, 2, 1]);
        assert_eq!(log.matching("WORLD", DirFilter::All), vec![1]);
        assert_eq!(log.matching("world", DirFilter::Received), Vec::<u64>::new());
        assert_eq!(log.matching("ada", DirFilter::Received), vec![2]);
        assert_eq!(log.matching("NEWS", DirFilter::All), vec![3], "labels are searched too");
        assert_eq!(log.matching("de ad", DirFilter::All), vec![4], "bytes are searched as hex");
        assert_eq!(log.matching("", DirFilter::Sent), vec![1]);
    }

    #[test]
    fn previews_and_pretty_json() {
        assert_eq!(Payload::Text("one\ntwo".into()).preview(80), "one …");
        assert_eq!(Payload::Text("abcdef".into()).preview(3), "abc …");
        assert_eq!(Payload::Binary(vec![1, 2]).preview(80), "Binary (2 bytes): 01 02");
        assert_eq!(pretty("{\"a\":1}").as_deref(), Some("{\n  \"a\": 1\n}"));
        assert!(pretty("plain").is_none() && pretty("{broken").is_none());
        assert_eq!(Payload::Text("[1]".into()).full(), "[\n  1\n]");
        assert!(contains_lower("Grüße aus Köln", "köln"));
    }
}
