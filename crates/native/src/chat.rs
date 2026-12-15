//! Team chat: what the Chat view keeps while it is open, its calls to the server and the live
//! `chat` events. Drawing is in `ui/chat.rs`.
//!
//! Light by design: until Chat is opened only the unread counts per workspace are kept (asked
//! once, then followed over the live connection). Opening it loads the channel list and one
//! channel's newest messages; at most [`KEEP`] messages are held. Nothing polls or ticks.
use crate::net::Method;
use crate::state::State;
use crate::team::Load;
use apiferry_core::{ChatCard, ChatChannel, ChatMessage, Event, Notice};
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// What to do with a chat call's reply.
type Done = Box<dyn FnOnce(&mut State, Result<serde_json::Value, crate::net::ApiErr>) + Send>;

/// Every chat call goes through here, so the network path is compiled once for all of them.
fn api(st: &State, method: Method, path: &str, body: Option<serde_json::Value>, done: Done) {
    st.net.call::<serde_json::Value>(method, path, body, move |st, res| done(st, res));
}

/// A reply as `T` (what is missing or unreadable is left at its default).
fn parse<T: serde::de::DeserializeOwned + Default>(v: serde_json::Value) -> T {
    apiferry_core::de::from_value(v).unwrap_or_default()
}

/// Messages kept for the open channel.
pub const KEEP: usize = 200;

#[derive(Default)]
pub struct Chat {
    /// The Chat view is showing (instead of the request tabs).
    pub open: bool,
    /// Unread messages and mentions per workspace.
    pub unread: HashMap<String, [i64; 2]>,
    unread_for: Option<String>,
    /// The open workspace's chat, once Chat was opened (dropped on workspace change).
    pub view: Option<Box<View>>,
}

#[derive(Default)]
pub struct View {
    pub ws: String,
    /// What's typed in the attach menu's search (shown when there is a lot to pick from).
    pub attach_q: String,
    /// The team server is older than chat search and pins (it doesn't know those calls): their
    /// buttons are hidden and nothing is asked again.
    pub no_extras: bool,
    pub channels: Load<Vec<ChatChannel>>,
    /// (id, name) of the workspace's people.
    pub people: Vec<(String, String)>,
    /// The channel list is being fetched again (a message came for a channel it lacks).
    pub(crate) refreshing: bool,
    /// Channels already refetched for (a channel the server never lists isn't fetched per message).
    pub(crate) refetched: std::collections::HashSet<String>,
    pub current: Option<String>,
    pub msgs: Vec<ChatMessage>,
    /// Older messages exist on the server.
    pub more: bool,
    /// Newer messages exist than the list holds (it was cut after loading older ones).
    pub newer: bool,
    pub loading: bool,
    pub draft: String,
    /// People picked with `@` for the draft.
    pub mentions: Vec<String>,
    pub card: Option<ChatCard>,
    pub editing: Option<(i64, String)>,
    /// The message whose Delete was clicked once (asks again).
    pub deleting: Option<i64>,
    /// A new channel's name being typed (or a new name for `rename`).
    pub new_channel: Option<String>,
    pub rename: Option<String>,
    /// Keep this message at the top after older ones were put above it.
    pub anchor: Option<i64>,
    /// Drawn heights of messages (id -> points) at `width`, for drawing only what is on screen.
    pub heights: HashMap<i64, f32>,
    pub width: f32,
    /// The `@` suggestion picked with the arrow keys.
    pub pick: usize,
    /// Scroll to the newest message on the next frame.
    pub to_bottom: bool,
    /// Scrolled up, away from the newest message (set by the drawing), and a message came meanwhile.
    pub away: bool,
    pub unseen: bool,
    pub focus: bool,
    /// "N unread messages" above the first one not read when the channel was opened: (read up
    /// to, how many).
    pub divider: Option<(i64, i64)>,
    /// The chat list's search box.
    pub search: String,
    /// A file is being uploaded.
    pub uploading: bool,
    /// The open channel's pinned messages (last pinned first).
    pub pins: Vec<Pin>,
    /// The "Pinned" list is showing.
    pub pins_open: bool,
    /// Message search in the open chat's header.
    pub find: Find,
    /// Scroll this message into view (id, frames left: its neighbours' heights settle meanwhile).
    pub goto: Option<(i64, u8)>,
    /// Highlight this message until two seconds after it was jumped to.
    pub flash: Option<(i64, Instant)>,
}

/// A pinned message and who pinned it.
#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub struct Pin {
    pub message: ChatMessage,
    pub by: String,
    pub at: i64,
}

#[derive(Default)]
pub struct Find {
    pub open: bool,
    pub text: String,
    /// Search every chat of the workspace (else the open one).
    pub all: bool,
    pub results: Vec<ChatMessage>,
    /// `results` answer a search (so "nothing found" may be said).
    pub searched: bool,
    pub busy: bool,
    /// When the text last changed (the search runs a moment after typing stops).
    pub changed: Option<Instant>,
    /// Counts searches: an older reply is dropped.
    pub gen: u64,
    /// What was last asked for (not asked twice).
    sent: Option<(String, Option<String>)>,
    pub focus: bool,
}

/// Wait this long after the last key before searching.
pub const SEARCH_WAIT: Duration = Duration::from_millis(300);
/// How long a jumped-to message stays highlighted.
pub const FLASH: Duration = Duration::from_secs(2);

#[derive(Deserialize, Default)]
#[serde(default)]
struct ListReply {
    channels: Vec<ChatChannel>,
    people: Vec<Person>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Person {
    id: String,
    name: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Page {
    more: bool,
    newer: bool,
    messages: Vec<ChatMessage>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct PinsReply {
    pins: Vec<Pin>,
}

/// Chat needs a team server and a team workspace.
pub fn available(st: &State) -> bool {
    !crate::team::is_local(st) && st.workspace().is_some_and(|w| !w.personal())
}

/// The Chat icon shows for anyone in a team on a team server, whichever workspace is open (in a
/// personal one it lists the team workspaces to chat in).
pub fn shown(st: &State) -> bool {
    !crate::team::is_local(st) && st.me.as_ref().is_some_and(|m| m.workspaces.iter().any(|w| !w.personal()))
}

/// Ask for the unread counts once per connection and account.
pub fn ensure_unread(st: &mut State) {
    let Some(me) = st.me.as_ref() else { return };
    if crate::team::is_local(st) {
        return;
    }
    let key = format!("{}|{}", st.conn.key(), me.user.id);
    if st.chat.unread_for.as_deref() == Some(key.as_str()) {
        return;
    }
    st.chat.unread_for = Some(key.clone());
    st.chat.unread.clear();
    api(
        st,
        Method::Get,
        "/chat/unread",
        None,
        Box::new(move |st, res| {
            let res = res.map(parse::<HashMap<String, [i64; 2]>>);
            {
                if st.chat.unread_for.as_deref() == Some(key.as_str()) {
                    st.chat.unread = res.unwrap_or_default();
                }
            }
        }),
    );
}

/// Unread messages and mentions in the open workspace.
pub fn unread_here(st: &State) -> [i64; 2] {
    st.workspace_id
        .as_ref()
        .and_then(|w| st.chat.unread.get(w))
        .copied()
        .unwrap_or_default()
}

/// Open or close the Chat view.
pub fn toggle(st: &mut State) {
    st.chat.open = !st.chat.open;
    if st.chat.open {
        st.team.left = None;
        st.settings.sidebar_hidden = false;
        sync(st);
    }
}

/// Make the view match the open workspace (load it the first time).
pub fn sync(st: &mut State) {
    let Some(ws) = st.workspace_id.clone() else { return };
    if !available(st) || st.chat.view.as_ref().is_some_and(|v| v.ws == ws) {
        return;
    }
    st.chat.view = Some(Box::new(View {
        ws: ws.clone(),
        ..Default::default()
    }));
    load_channels(st);
}

fn view_for<'a>(st: &'a mut State, ws: &str) -> Option<&'a mut View> {
    st.chat.view.as_deref_mut().filter(|v| v.ws == ws)
}

pub fn load_channels(st: &mut State) {
    let Some(ws) = st.chat.view.as_ref().map(|v| v.ws.clone()) else {
        return;
    };
    api(
        st,
        Method::Get,
        &format!("/workspaces/{ws}/chat"),
        None,
        Box::new(move |st, res| {
            let res = res.map(parse::<ListReply>);
            {
                let Some(v) = view_for(st, &ws) else { return };
                v.refreshing = false;
                match res {
                    Ok(r) => {
                        v.people = r.people.into_iter().map(|p| (p.id, p.name)).collect();
                        v.channels = Load::Ready(r.channels);
                        let first = v
                            .channels
                            .ready()
                            .and_then(|l| {
                                // where the unread messages are (mentions first), else #general: the
                                // badge must lead somewhere with something to read
                                l.iter()
                                    .filter(|c| !c.archived && c.unread > 0)
                                    .max_by_key(|c| (c.mentions, c.last_id))
                                    .or_else(|| l.iter().find(|c| c.name == "general"))
                                    .or(l.first())
                            })
                            .map(|c| c.id.clone());
                        recount(st, &ws);
                        if st.chat.view.as_ref().is_some_and(|v| v.current.is_none()) {
                            if let Some(id) = first {
                                select(st, &id);
                            }
                        }
                    }
                    Err(e) => v.channels = Load::Failed(e.msg),
                }
            }
        }),
    );
}

/// The workspace's unread total from its channels' counts.
fn recount(st: &mut State, ws: &str) {
    let Some(list) = st.chat.view.as_ref().filter(|v| v.ws == ws).and_then(|v| v.channels.ready()) else {
        return;
    };
    let mut n = [0, 0];
    for c in list.iter().filter(|c| !c.archived) {
        n[0] += c.unread;
        n[1] += c.mentions;
    }
    if n == [0, 0] {
        st.chat.unread.remove(ws);
    } else {
        st.chat.unread.insert(ws.to_string(), n);
    }
}

/// Show a channel: its newest messages.
pub fn select(st: &mut State, id: &str) {
    let Some(v) = st.chat.view.as_deref_mut() else { return };
    if v.current.as_deref() == Some(id) && !v.newer {
        return;
    }
    v.current = Some(id.to_string());
    v.divider = v
        .channels
        .ready()
        .and_then(|l| l.iter().find(|c| c.id == id))
        .filter(|c| c.unread > 0)
        .map(|c| (c.last_read, c.unread));
    v.msgs.clear();
    v.heights.clear();
    v.more = false;
    v.newer = false;
    v.editing = None;
    v.focus = true;
    v.pins.clear();
    v.pins_open = false;
    v.goto = None;
    v.flash = None;
    load_page(st, None);
    load_pins(st);
}

/// The open channel's pins (one call; the live `pinned` events refetch).
pub fn load_pins(st: &mut State) {
    let Some(ch) = st.chat.view.as_ref().and_then(|v| v.current.clone()) else {
        return;
    };
    api(
        st,
        Method::Get,
        &format!("/chat/{ch}/pins"),
        None,
        Box::new(move |st, res| {
            let res = res.map(parse::<PinsReply>);
            let Some(v) = st.chat.view.as_deref_mut().filter(|v| v.current.as_deref() == Some(ch.as_str())) else {
                return;
            };
            match res {
                Ok(r) => {
                    v.pins = r.pins;
                    v.no_extras = false;
                }
                // an older server: no pins there, and nothing to warn about
                Err(e) if e.status == 404 => v.no_extras = true,
                Err(e) => st.error(e.msg),
            }
        }),
    );
}

/// The server doesn't know chat search or pins yet: hide them and say why, once.
fn older_server(st: &mut State) {
    if let Some(v) = st.chat.view.as_deref_mut() {
        v.no_extras = true;
        v.find.open = false;
        v.pins_open = false;
    }
    st.error("Chat search and pins need the newer team server. Ask your admin to update it.");
}

/// Pin or unpin a message of the open channel.
pub fn pin(st: &mut State, id: i64, on: bool) {
    let method = if on { Method::Put } else { Method::Delete };
    api(
        st,
        method,
        &format!("/chat/messages/{id}/pin"),
        None,
        Box::new(move |st, res| match res {
            Ok(_) => {
                // the live event usually refetched already
                let stale = st.chat.view.as_ref().is_some_and(|v| !pins_reflect(v, if on { id } else { -id }));
                if stale {
                    load_pins(st);
                }
            }
            Err(e) if e.status == 404 => older_server(st),
            Err(e) => st.error(e.msg),
        }),
    );
}

/// The pins held already show this change (`pinned` is +id pinned, -id unpinned).
fn pins_reflect(v: &View, pinned: i64) -> bool {
    v.pins.iter().any(|p| p.message.id == pinned.abs()) == (pinned > 0)
}

/// Run the search for what is typed (needs 2 characters; the same question isn't asked twice).
pub fn search(st: &mut State) {
    let Some(v) = st.chat.view.as_deref_mut() else { return };
    v.find.changed = None;
    let q = v.find.text.trim().to_string();
    if q.chars().count() < 2 {
        v.find.gen += 1; // a reply still on its way is dropped
        v.find.results.clear();
        v.find.searched = false;
        v.find.busy = false;
        v.find.sent = None;
        return;
    }
    let only = if v.find.all { None } else { v.current.clone() };
    let key = (q.clone(), only.clone());
    if v.find.sent.as_ref() == Some(&key) {
        return;
    }
    v.find.sent = Some(key);
    v.find.gen += 1;
    v.find.busy = true;
    let (gen, ws) = (v.find.gen, v.ws.clone());
    let mut path = format!("/chat/search?wid={}&q={}", enc(&ws), enc(&q));
    if let Some(c) = only {
        path.push_str(&format!("&channel={}", enc(&c)));
    }
    api(
        st,
        Method::Get,
        &path,
        None,
        Box::new(move |st, res| {
            let res = res.map(parse::<Page>);
            let Some(v) = view_for(st, &ws).filter(|v| v.find.gen == gen) else {
                return;
            };
            v.find.busy = false;
            match res {
                Ok(p) => {
                    v.find.results = p.messages;
                    v.find.searched = true;
                }
                Err(e) if e.status == 404 => older_server(st),
                Err(e) => {
                    v.find.sent = None;
                    st.error(e.msg);
                }
            }
        }),
    );
}

/// Show message `mid` of channel `ch` (a search result or a pin): in the list when it is there,
/// else the window of messages around it. Nothing is marked read for an older window.
pub fn jump(st: &mut State, ch: &str, mid: i64) {
    let Some(v) = st.chat.view.as_deref_mut() else { return };
    v.find.open = false;
    v.pins_open = false;
    if v.current.as_deref() == Some(ch) && v.msgs.iter().any(|m| m.id == mid) {
        v.goto = Some((mid, 3));
        v.flash = Some((mid, Instant::now()));
        return;
    }
    let switched = v.current.as_deref() != Some(ch);
    v.current = Some(ch.to_string());
    v.divider = None;
    v.msgs.clear();
    v.heights.clear();
    v.more = false;
    v.newer = false;
    v.editing = None;
    v.loading = true;
    v.goto = None;
    v.flash = None;
    if switched {
        v.pins.clear();
    }
    let ch = ch.to_string();
    api(
        st,
        Method::Get,
        &format!("/chat/{ch}/messages?around={mid}"),
        None,
        Box::new(move |st, res| {
            let res = res.map(parse::<Page>);
            let Some(v) = st.chat.view.as_deref_mut().filter(|v| v.current.as_deref() == Some(ch.as_str())) else {
                return;
            };
            v.loading = false;
            match res {
                Ok(p) => {
                    v.more = p.more;
                    v.newer = p.newer;
                    v.msgs = p.messages;
                    v.goto = Some((mid, 3));
                    v.flash = Some((mid, Instant::now()));
                }
                Err(e) => st.error(e.msg),
            }
        }),
    );
    if switched {
        load_pins(st);
    }
}

/// `text` as one line around its first match of `q` (not more than `max` characters, with …
/// where it was cut), and the byte ranges of every match in that line. Matching ignores case.
pub fn excerpt(text: &str, q: &str, max: usize) -> (String, Vec<(usize, usize)>) {
    let low = |c: char| c.to_lowercase().next().unwrap_or(c);
    let chars: Vec<char> = text.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).collect();
    let lowered: Vec<char> = chars.iter().map(|c| low(*c)).collect();
    let ql: Vec<char> = q.trim().chars().map(low).collect();
    let n = ql.len();
    let hit = |i: usize| n > 0 && i + n <= lowered.len() && lowered[i..i + n] == ql[..];
    let first = (0..chars.len()).find(|i| hit(*i)).unwrap_or(0);
    let max = max.max(n).max(1);
    let mut start = first.saturating_sub(max / 4);
    let end = (start + max).min(chars.len());
    start = end.saturating_sub(max).min(start);
    let mut out = String::new();
    if start > 0 {
        out.push('…');
    }
    let mut at = vec![];
    for c in &chars[start..end] {
        at.push(out.len());
        out.push(*c);
    }
    at.push(out.len());
    let mut ranges = vec![];
    let mut i = start;
    while i < end {
        if hit(i) && i + n <= end {
            ranges.push((at[i - start], at[i + n - start]));
            i += n;
        } else {
            i += 1;
        }
    }
    if end < chars.len() {
        out.push('…');
    }
    (out, ranges)
}

/// Load the newest page, or the one before the first message held.
pub fn load_page(st: &mut State, before: Option<i64>) {
    let Some(v) = st.chat.view.as_deref_mut() else { return };
    let Some(ch) = v.current.clone() else { return };
    if v.loading {
        return;
    }
    v.loading = true;
    let q = before.map(|b| format!("?before={b}")).unwrap_or_default();
    api(
        st,
        Method::Get,
        &format!("/chat/{ch}/messages{q}"),
        None,
        Box::new(move |st, res| {
            let res = res.map(parse::<Page>);
            {
                let Some(v) = st.chat.view.as_deref_mut().filter(|v| v.current.as_deref() == Some(ch.as_str())) else {
                    return;
                };
                v.loading = false;
                match res {
                    Ok(p) => {
                        v.more = p.more;
                        if before.is_some() {
                            v.anchor = before;
                            let mut list = p.messages;
                            list.append(&mut v.msgs);
                            v.msgs = list;
                            if v.msgs.len() > KEEP {
                                v.msgs.truncate(KEEP);
                                v.newer = true;
                            }
                        } else {
                            v.msgs = p.messages;
                            v.to_bottom = true;
                            read_to_end(st);
                        }
                    }
                    Err(e) => st.error(e.msg),
                }
            }
        }),
    );
}

/// Mark the open channel read up to its newest message.
fn read_to_end(st: &mut State) {
    let Some(v) = st.chat.view.as_deref_mut() else { return };
    let (Some(ch), Some(last)) = (v.current.clone(), v.msgs.last().map(|m| m.id)) else {
        return;
    };
    let ws = v.ws.clone();
    let Some(c) = v.channels.ready_mut().and_then(|l| l.iter_mut().find(|c| c.id == ch)) else {
        return;
    };
    c.last_id = c.last_id.max(last);
    if c.last_read >= last && c.unread == 0 {
        return;
    }
    c.last_read = last;
    c.unread = 0;
    c.mentions = 0;
    recount(st, &ws);
    api(
        st,
        Method::Post,
        &format!("/chat/{ch}/read"),
        Some(json!({ "last_id": last })),
        Box::new(move |_, _| {}),
    );
}

/// The `@Name`s of `people` that are in `text`, as ids.
pub fn mentioned(text: &str, picked: &[String], people: &[(String, String)]) -> Vec<String> {
    picked
        .iter()
        .filter(|id| people.iter().any(|(p, n)| &p == id && text.contains(&format!("@{n}"))))
        .cloned()
        .collect()
}

/// Send the draft (and its card) to the open channel.
pub fn send(st: &mut State) {
    let Some(v) = st.chat.view.as_deref_mut() else { return };
    let Some(ch) = v.current.clone() else { return };
    let body = v.draft.trim().to_string();
    if body.is_empty() && v.card.is_none() {
        return;
    }
    let mentions = mentioned(&body, &v.mentions, &v.people);
    let card = v.card.take();
    v.draft.clear();
    v.mentions.clear();
    post_with(st, ch, body, card, mentions);
}

/// Post a message to a channel (a snippet, made in its own dialog, comes this way).
pub fn post(st: &mut State, ch: String, body: String, card: Option<ChatCard>) {
    let mentions = match st.chat.view.as_deref() {
        Some(v) => {
            let ids: Vec<String> = v.people.iter().map(|(id, _)| id.clone()).collect();
            mentioned(&body, &ids, &v.people)
        }
        None => vec![],
    };
    post_with(st, ch, body, card, mentions);
}

fn post_with(st: &mut State, ch: String, body: String, card: Option<ChatCard>, mentions: Vec<String>) {
    if let Some(v) = st.chat.view.as_deref_mut() {
        v.to_bottom = true;
    }
    let card = card.map(|c| json!({ "kind": c.kind, "id": c.id }));
    let b = json!({ "body": body, "card": card, "mentions": mentions });
    api(
        st,
        Method::Post,
        &format!("/chat/{ch}/messages"),
        Some(b),
        Box::new(move |st, res| {
            let res = res.map(parse::<ChatMessage>);
            match res {
                // the live event usually came first; this covers a slow connection
                Ok(m) => add(st, m),
                Err(e) => st.error(e.msg),
            }
        }),
    );
}

pub fn save_edit(st: &mut State) {
    let Some((id, body)) = st.chat.view.as_deref_mut().and_then(|v| v.editing.take()) else {
        return;
    };
    api(
        st,
        Method::Put,
        &format!("/chat/messages/{id}"),
        Some(json!({ "body": body })),
        Box::new(move |st, res| {
            let res = res.map(parse::<ChatMessage>);
            match res {
                Ok(m) => add(st, m),
                Err(e) => st.error(e.msg),
            }
        }),
    );
}

pub fn delete(st: &mut State, id: i64) {
    api(
        st,
        Method::Delete,
        &format!("/chat/messages/{id}"),
        None,
        Box::new(move |st, res| match res {
            Ok(_) => remove(st, id),
            Err(e) => st.error(e.msg),
        }),
    );
}

/// Make a channel, or open the direct message with someone.
pub fn create(st: &mut State, name: Option<String>, user: Option<String>) {
    let Some(ws) = st.chat.view.as_ref().map(|v| v.ws.clone()) else {
        return;
    };
    let b = json!({ "name": name.unwrap_or_default(), "user_id": user.unwrap_or_default() });
    api(
        st,
        Method::Post,
        &format!("/workspaces/{ws}/chat"),
        Some(b),
        Box::new(move |st, res| {
            let res = res.map(parse::<ChatChannel>);
            match res {
                Ok(c) => {
                    let id = c.id.clone();
                    upsert_channel(st, c);
                    select(st, &id);
                }
                Err(e) => st.error(e.msg),
            }
        }),
    );
}

/// Rename or archive a channel.
pub fn change(st: &mut State, id: &str, name: Option<String>, archived: Option<bool>) {
    let b = json!({ "name": name, "archived": archived });
    api(
        st,
        Method::Put,
        &format!("/chat/{id}"),
        Some(b),
        Box::new(move |st, res| {
            let res = res.map(parse::<ChatChannel>);
            match res {
                Ok(c) => upsert_channel(st, c),
                Err(e) => st.error(e.msg),
            }
        }),
    );
}

/// "Share in chat" from a request tab: open Chat with the request attached and a line ready.
pub fn share_item(st: &mut State, item: &str) {
    let Some(it) = st.item(item) else {
        return st.error("Save the request first, then share it.");
    };
    let method = match &it.data {
        apiferry_core::ItemData::Request(r) => r.method.clone(),
        _ => String::new(),
    };
    let card = ChatCard {
        kind: if method.is_empty() { "folder" } else { "request" }.into(),
        id: it.id.clone(),
        name: it.name.clone(),
        method,
        ..Default::default()
    };
    if !available(st) {
        return st.error("Chat works in a team workspace on a team server.");
    }
    if !st.chat.open {
        toggle(st);
    }
    sync(st);
    if let Some(v) = st.chat.view.as_deref_mut() {
        v.card = Some(card);
        if v.draft.trim().is_empty() {
            v.draft = "I changed this request.".into();
        }
        v.focus = true;
    }
}

fn upsert_channel(st: &mut State, c: ChatChannel) {
    let ws = c.workspace_id.clone();
    let Some(list) = view_for(st, &ws).and_then(|v| v.channels.ready_mut()) else {
        return;
    };
    match list.iter_mut().find(|x| x.id == c.id) {
        // keep this person's counts (the event carries the sender's)
        Some(x) => {
            x.name = c.name;
            x.archived = c.archived;
        }
        None => list.push(ChatChannel {
            unread: 0,
            mentions: 0,
            last_read: c.last_id,
            ..c
        }),
    }
    list.sort_by(|a, b| (!a.members.is_empty(), &a.name).cmp(&(!b.members.is_empty(), &b.name)));
}

/// Largest file to attach (the server says the same).
pub const MAX_FILE: u64 = 10 * 1024 * 1024;

/// "1.2 MB", "340 KB", "12 bytes".
pub fn size_label(n: i64) -> String {
    match n {
        n if n >= 1024 * 1024 => format!("{:.1} MB", n as f64 / 1_048_576.0),
        n if n >= 1024 => format!("{} KB", n / 1024),
        n => format!("{n} bytes"),
    }
}

/// A file's type from its name (the server stores it; it decides how teammates' systems open it).
fn mime_of(name: &str) -> &'static str {
    let ext = name.rsplit('.').next().unwrap_or("").to_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "pdf" => "application/pdf",
        "json" => "application/json",
        "txt" | "log" | "md" => "text/plain",
        "csv" => "text/csv",
        "xml" => "application/xml",
        "yaml" | "yml" => "application/yaml",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

/// Opened by the system after download: documents and pictures, never programs or scripts.
fn safe_to_open(name: &str) -> bool {
    let ext = name.rsplit('.').next().unwrap_or("").to_lowercase();
    matches!(
        ext.as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "pdf" | "txt" | "log" | "md" | "csv" | "json" | "xml" | "yaml" | "yml"
    )
}

/// `name=...` for a URL query.
fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Attach a file to the draft: upload it to the open channel (shown as "Uploading…"), then it
/// waits in the composer like a request card, to send with or without text.
pub fn attach_file(st: &mut State, path: std::path::PathBuf) {
    let Some(v) = st.chat.view.as_deref_mut() else { return };
    let Some(ch) = v.current.clone() else { return };
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    if size == 0 {
        return st.error("That file is empty or can't be read.");
    }
    if size > MAX_FILE {
        return st.error(format!(
            "{} is {}. Files can be up to 10 MB.",
            path.display(),
            size_label(size as i64)
        ));
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".into());
    v.uploading = true;
    st.net.exec(
        move |_| std::fs::read(&path),
        move |st, res| match res {
            Ok(bytes) => {
                let mime = mime_of(&name).to_string();
                let url = format!("/chat/{ch}/files?name={}", enc(&name));
                st.net.upload::<serde_json::Value>(&url, bytes, mime, move |st, res| {
                    let Some(v) = st.chat.view.as_deref_mut() else { return };
                    v.uploading = false;
                    match res {
                        Ok(f) if v.current.as_deref() == Some(ch.as_str()) => {
                            v.card = Some(ChatCard {
                                kind: "file".into(),
                                id: f["id"].as_str().unwrap_or_default().into(),
                                name: f["name"].as_str().unwrap_or(&name).into(),
                                size: f["size"].as_i64().unwrap_or(0),
                                mime: f["mime"].as_str().unwrap_or_default().into(),
                                ..Default::default()
                            });
                            v.focus = true;
                        }
                        Ok(_) => {}
                        Err(e) => st.error(e.msg),
                    }
                });
            }
            Err(e) => {
                if let Some(v) = st.chat.view.as_deref_mut() {
                    v.uploading = false;
                }
                st.error(format!("Can't read the file: {e}"));
            }
        },
    );
}

/// Where downloads go: the Downloads folder, else home.
fn downloads() -> std::path::PathBuf {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(std::path::PathBuf::from);
    match home {
        Some(h) if h.join("Downloads").is_dir() => h.join("Downloads"),
        Some(h) => h,
        None => crate::persist::data_dir(),
    }
}

/// Download a file someone sent into Downloads (never over another file), then open it when it's
/// a document or picture; anything else is only saved.
pub fn open_file(st: &mut State, c: ChatCard) {
    st.toast(format!("Downloading {}…", c.name));
    st.net.download(&format!("/chat/files/{}", c.id), move |st, res| {
        let bytes = match res {
            Ok(b) => b,
            Err(e) => return st.error(e.msg),
        };
        // the name as a plain file name: no folders, no hidden or empty name
        let clean: String = c
            .name
            .chars()
            .map(|ch| if "/\\:*?\"<>|".contains(ch) || ch.is_control() { '_' } else { ch })
            .collect();
        let clean = clean.trim_start_matches('.').trim().to_string();
        let clean = if clean.is_empty() { "file".to_string() } else { clean };
        let dir = downloads();
        let (stem, ext) = match clean.rsplit_once('.') {
            Some((a, b)) => (a.to_string(), format!(".{b}")),
            None => (clean.clone(), String::new()),
        };
        let mut path = dir.join(&clean);
        let mut n = 1;
        while path.exists() {
            path = dir.join(format!("{stem} ({n}){ext}"));
            n += 1;
        }
        if let Err(e) = std::fs::write(&path, &bytes) {
            return st.error(format!("Can't save {}: {e}", path.display()));
        }
        if safe_to_open(&clean) {
            let opener = if cfg!(windows) {
                "explorer"
            } else if cfg!(target_os = "macos") {
                "open"
            } else {
                "xdg-open"
            };
            let _ = std::process::Command::new(opener).arg(&path).spawn();
        }
        st.toast(format!("Saved to {}", path.display()));
    });
}

/// A message's line in the chat list: its text, or what is attached.
pub fn preview(m: &ChatMessage) -> String {
    let body = m.body.lines().next().unwrap_or("").trim();
    match (&m.card, body.is_empty()) {
        (Some(c), true) if c.kind == "file" => format!("📎 {}", c.name),
        (Some(c), true) if c.kind == "snippet" => format!("📝 {}", c.name),
        (Some(c), true) => c.name.clone(),
        _ => body.to_string(),
    }
}

/// A new or edited message for the open channel's list.
pub(crate) fn add(st: &mut State, m: ChatMessage) {
    let Some(v) = st
        .chat
        .view
        .as_deref_mut()
        .filter(|v| v.current.as_deref() == Some(m.channel_id.as_str()))
    else {
        return;
    };
    match v.msgs.iter().position(|x| x.id == m.id) {
        Some(i) => {
            v.heights.remove(&m.id);
            v.msgs[i] = m;
        }
        None if v.newer || v.msgs.last().is_some_and(|l| l.id > m.id) => {}
        None => {
            // at the bottom: follow the new message (drawn at once, so its real height is used);
            // scrolled up: stay, and offer "New messages"
            if v.away {
                v.unseen = true;
            } else {
                v.to_bottom = true;
            }
            v.msgs.push(m);
            if v.msgs.len() > KEEP {
                let cut = v.msgs.len() - KEEP;
                for x in v.msgs.drain(..cut) {
                    v.heights.remove(&x.id);
                }
                v.more = true;
            }
        }
    }
}

fn remove(st: &mut State, id: i64) {
    if let Some(v) = st.chat.view.as_deref_mut() {
        v.msgs.retain(|m| m.id != id);
        v.pins.retain(|p| p.message.id != id);
        v.heights.remove(&id);
    }
}

/// A live change from the server.
pub fn on_event(st: &mut State, ev: &Event) {
    let Event::Chat {
        workspace_id,
        team_id,
        to,
        channel_id,
        channel,
        message,
        deleted,
        read_by,
        read_to,
        pinned,
    } = ev
    else {
        return;
    };
    // a direct message, or a channel of the open workspace's team, belongs to the open workspace's
    // chat (the server says where it was started, which may be another workspace)
    let open = st.workspace_id.clone();
    let open_team = open.as_ref().and_then(|w| {
        st.me
            .as_ref()
            .and_then(|m| m.workspaces.iter().find(|x| &x.id == w))
            .and_then(|x| x.team_id.clone())
    });
    let ws = &match open {
        Some(w) if !to.is_empty() || (!team_id.is_empty() && open_team.as_deref() == Some(team_id.as_str())) => w,
        _ => workspace_id.clone(),
    };
    if let Some(c) = channel {
        upsert_channel(
            st,
            ChatChannel {
                workspace_id: ws.clone(),
                ..c.clone()
            },
        );
    }
    if *deleted > 0 {
        remove(st, *deleted);
    }
    if *pinned != 0 && view_for(st, ws).is_some_and(|v| v.current.as_deref() == Some(channel_id.as_str()) && !pins_reflect(v, *pinned)) {
        load_pins(st);
    }
    // seen ticks: the other person read the direct message this far
    if *read_to > 0 && read_by != &crate::team::my_id(st) {
        if let Some(c) = view_for(st, ws)
            .and_then(|v| v.channels.ready_mut())
            .and_then(|l| l.iter_mut().find(|c| &c.id == channel_id))
        {
            c.peer_read = c.peer_read.max(*read_to);
        }
    }
    let Some(m) = message else { return };
    // the chat list's preview line and order
    if m.edited_at == 0 {
        if let Some(c) = view_for(st, ws)
            .and_then(|v| v.channels.ready_mut())
            .and_then(|l| l.iter_mut().find(|c| &c.id == channel_id))
        {
            c.last_body = preview(m);
            c.last_user = m.user_name.clone();
            c.last_at = m.at;
            c.last_id = c.last_id.max(m.id);
        }
    }
    let me = crate::team::my_id(st);
    let viewing = st.chat.open
        && st
            .chat
            .view
            .as_ref()
            .is_some_and(|v| &v.ws == ws && v.current.as_deref() == Some(channel_id.as_str()));
    let fresh = m.edited_at == 0 && m.user_id != me;
    // a channel or direct message this list lacks (a new one, maybe from someone new to the team):
    // fetch the list once, which also brings the people
    let missing = view_for(st, ws)
        .filter(|v| !v.refreshing)
        .is_some_and(|v| v.channels.ready().is_some_and(|l| !l.iter().any(|c| &c.id == channel_id)));
    if missing {
        if let Some(v) = view_for(st, ws) {
            if v.refetched.len() < 64 && v.refetched.insert(channel_id.clone()) {
                v.refreshing = true;
                load_channels(st);
            }
        }
    }
    let mention = fresh && m.mentions.contains(&me);
    add(st, m.clone());
    if viewing {
        if fresh {
            read_to_end(st);
        }
        return;
    }
    if !fresh {
        return;
    }
    let listed = match view_for(st, ws)
        .and_then(|v| v.channels.ready_mut())
        .and_then(|l| l.iter_mut().find(|c| &c.id == channel_id))
    {
        Some(c) => {
            if m.id > c.last_read {
                c.last_id = c.last_id.max(m.id);
                c.unread += 1;
                c.mentions += i64::from(mention);
            }
            true
        }
        None => false,
    };
    if listed {
        recount(st, ws);
    } else {
        let e = st.chat.unread.entry(ws.clone()).or_default();
        e[0] += 1;
        e[1] += i64::from(mention);
    }
    // a mention shows in the banner under the bell, as team updates do
    if mention && st.workspace_id.as_deref() == Some(ws.as_str()) {
        let card = m.card.as_ref().filter(|c| c.kind == "request");
        st.notice = Some(Notice {
            id: -m.id,
            workspace_id: ws.clone(),
            user_id: m.user_id.clone(),
            user_name: m.user_name.clone(),
            body: format!("mentioned you in chat: {}", m.body),
            item_id: card.map(|c| c.id.clone()),
            item_label: card.map(|c| format!("{} {}", c.method, c.name)).unwrap_or_default(),
            at: m.at,
        });
    }
}

/// The open workspace changed: its chat loads again when shown.
pub fn workspace_changed(st: &mut State) {
    if st.chat.view.as_ref().is_some_and(|v| Some(&v.ws) != st.workspace_id.as_ref()) {
        st.chat.view = None;
        if st.chat.open {
            sync(st);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn msg(id: i64, ch: &str, who: &str, mentions: &[&str]) -> ChatMessage {
        ChatMessage {
            id,
            channel_id: ch.into(),
            user_id: who.into(),
            user_name: who.to_uppercase(),
            body: format!("m{id}"),
            mentions: mentions.iter().map(|s| s.to_string()).collect(),
            at: 1,
            ..Default::default()
        }
    }

    fn ev(m: ChatMessage) -> Event {
        Event::Chat {
            workspace_id: "w".into(),
            team_id: "t".into(),
            to: vec![],
            channel_id: m.channel_id.clone(),
            channel: None,
            message: Some(m),
            deleted: 0,
            read_by: String::new(),
            read_to: 0,
            pinned: 0,
        }
    }

    pub(crate) fn chat_state() -> State {
        let mut st = crate::ui::chat::tests::state();
        st.me = Some(apiferry_core::Me {
            user: apiferry_core::User {
                id: "me".into(),
                name: "Me Myself".into(),
                email: "me@x.test".into(),
                is_admin: false,
            },
            workspaces: vec![apiferry_core::WorkspaceInfo {
                id: "w".into(),
                name: "Team".into(),
                role: apiferry_core::Role::Editor,
                team_id: Some("t".into()),
                private: false,
            }],
            teams: vec![],
            notices: false,
            must_change: false,
            waiting_for_team: false,
        });
        let ch = |id: &str, name: &str| ChatChannel {
            id: id.into(),
            workspace_id: "w".into(),
            name: name.into(),
            ..Default::default()
        };
        st.chat.view = Some(Box::new(View {
            ws: "w".into(),
            channels: Load::Ready(vec![ch("g", "general"), ch("r", "release")]),
            people: vec![("me".into(), "Me Myself".into()), ("bo".into(), "Bo".into())],
            current: Some("g".into()),
            ..Default::default()
        }));
        st
    }

    #[test]
    fn live_messages_fill_the_open_channel_and_count_elsewhere() {
        let mut st = chat_state();
        st.chat.open = true;
        on_event(&mut st, &ev(msg(1, "g", "bo", &[])));
        on_event(&mut st, &ev(msg(2, "r", "bo", &["me"])));
        on_event(&mut st, &ev(msg(3, "r", "bo", &[])));
        on_event(&mut st, &ev(msg(4, "r", "me", &[]))); // my own: never unread
        let v = st.chat.view.as_ref().unwrap();
        assert_eq!(v.msgs.iter().map(|m| m.id).collect::<Vec<_>>(), vec![1]);
        let r = v.channels.ready().unwrap().iter().find(|c| c.id == "r").unwrap();
        assert_eq!((r.unread, r.mentions), (2, 1));
        assert_eq!(unread_here(&st), [2, 1]);
        assert!(st.notice.as_ref().is_some_and(|n| n.body.contains("mentioned you")));
        // edits replace, deletes remove, and a repeat (the reply after the event) is not doubled
        let mut e = msg(1, "g", "bo", &[]);
        e.body = "fixed".into();
        e.edited_at = 5;
        on_event(&mut st, &ev(e));
        add(&mut st, msg(1, "g", "bo", &[]));
        on_event(
            &mut st,
            &Event::Chat {
                workspace_id: "w".into(),
                team_id: "t".into(),
                to: vec![],
                channel_id: "g".into(),
                channel: None,
                message: None,
                deleted: 1,
                read_by: String::new(),
                read_to: 0,
                pinned: 0,
            },
        );
        assert!(st.chat.view.as_ref().unwrap().msgs.is_empty());
    }

    #[test]
    fn a_message_for_an_unlisted_channel_fetches_the_list_once() {
        let mut st = chat_state();
        st.chat.open = true;
        on_event(&mut st, &ev(msg(1, "new-dm", "zed", &[])));
        assert!(st.chat.view.as_ref().unwrap().refreshing);
        assert_eq!(unread_here(&st), [1, 0]); // the badge shows meanwhile
        st.chat.view.as_mut().unwrap().refreshing = false; // (the reply arrived)
        on_event(&mut st, &ev(msg(2, "g", "bo", &[])));
        assert!(!st.chat.view.as_ref().unwrap().refreshing); // listed: no fetch
    }

    #[test]
    fn the_open_channel_holds_at_most_keep_messages() {
        let mut st = chat_state();
        st.chat.open = true;
        for i in 1..=(KEEP as i64 + 30) {
            on_event(&mut st, &ev(msg(i, "g", "bo", &[])));
        }
        let v = st.chat.view.as_ref().unwrap();
        assert_eq!(v.msgs.len(), KEEP);
        assert_eq!(v.msgs[0].id, 31);
        assert!(v.more);
    }

    #[test]
    fn queries_are_percent_encoded() {
        assert_eq!(enc("a b&c=d/é"), "a%20b%26c%3Dd%2F%C3%A9");
        assert_eq!(enc("Az09-_.~"), "Az09-_.~");
    }

    #[test]
    fn excerpts_cut_on_characters_and_mark_every_match() {
        let (t, r) = excerpt("Hello World, hello", "hello", 40);
        assert_eq!(t, "Hello World, hello");
        assert_eq!(r, vec![(0, 5), (13, 18)]);
        // multi-byte text around the match never splits a character
        let body = "日本語のテキストがここにあります。refund はここ。日本語のテキストがここにあります。";
        let (t, r) = excerpt(body, "REFUND", 12);
        assert!(t.starts_with('…') && t.ends_with('…'));
        assert_eq!(r.len(), 1);
        assert_eq!(&t[r[0].0..r[0].1], "refund");
        assert!(t.chars().count() <= 14);
        // no match, or no query: the start, one line
        let (t, r) = excerpt("one\ntwo three", "zz", 6);
        assert_eq!((t.as_str(), r.len()), ("one tw…", 0));
        assert_eq!(excerpt("", "ab", 10), (String::new(), vec![]));
    }

    #[test]
    fn pins_follow_live_events_and_deletes() {
        let mut st = chat_state();
        st.chat.open = true;
        let v = st.chat.view.as_deref_mut().unwrap();
        v.pins = vec![Pin {
            message: msg(5, "g", "bo", &[]),
            ..Default::default()
        }];
        assert!(pins_reflect(v, 5) && pins_reflect(v, -6) && !pins_reflect(v, -5) && !pins_reflect(v, 6));
        remove(&mut st, 5);
        assert!(st.chat.view.as_ref().unwrap().pins.is_empty());
    }

    #[test]
    fn mentions_count_only_names_still_in_the_text() {
        let people = vec![("a".to_string(), "Ann Lee".to_string()), ("b".to_string(), "Bo".to_string())];
        let picked = vec!["a".to_string(), "b".to_string()];
        assert_eq!(mentioned("hi @Ann Lee, look", &picked, &people), vec!["a"]);
    }
}
