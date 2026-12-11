//! Team chat: channels per workspace (a `#general` made when someone first opens chat), direct
//! messages between two people of the workspace, messages with `@mentions` and a request,
//! collection or environment attached as a card, and a read marker per person and channel.
//!
//! Everyone who can open the workspace can chat (viewers too). Changes go out as one
//! `chat` event over the existing live connection; a direct message's only to its two people.
//! Nothing runs while nobody chats: the tables are only read when the app asks.
use crate::api::{role, ApiError, ApiResult, AuthUser, S};
use crate::db::{self, new_id, now};
use crate::AppState;
use apiferry_core::*;
use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::{Method, StatusCode};
use axum::Json;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::HashMap;

// Two handlers serve every chat address (each axum handler costs binary size, and chat is an
// extra that must stay light):
//   GET/POST  /api/workspaces/{wid}/chat        channels + people / new channel or direct message
//   GET       /api/chat/unread                   {workspace: [unread, mentions]}
//   GET/POST  /api/chat/{id}/messages[?before=]  history page / new message
//   PUT       /api/chat/{id}                     {name?, archived?}
//   POST      /api/chat/{id}/read                {last_id}
//   PUT/DEL   /api/chat/messages/{id}            edit / delete a message

/// The request body as JSON (empty: null).
fn body(b: &Bytes) -> Result<Value, ApiError> {
    if b.is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_slice(b).map_err(|_| ApiError::bad("The request body isn't valid JSON."))
}

fn text(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

/// `/api/workspaces/{wid}/chat`
pub async fn workspace(State(st): S, AuthUser(u): AuthUser, m: Method, Path(wid): Path<String>, b: Bytes) -> ApiResult<Value> {
    let v = match m {
        Method::GET => list(&st, &u, &wid)?,
        Method::POST => json!(create(&st, &u, &wid, &body(&b)?)?),
        _ => return Err(ApiError::new(StatusCode::METHOD_NOT_ALLOWED, "Not allowed")),
    };
    Ok(Json(v))
}

/// `/api/chat/...`
pub async fn chat(State(st): S, AuthUser(u): AuthUser, m: Method, Path(path): Path<String>, RawQuery(q): RawQuery, b: Bytes) -> ApiResult<Value> {
    let parts: Vec<&str> = path.split('/').collect();
    let num = |s: &str| s.parse::<i64>().map_err(|_| ApiError::not_found());
    let v = match (&m, parts.as_slice()) {
        (&Method::GET, ["unread"]) => json!(unread(&st, &u)?),
        (&Method::PUT, ["messages", id]) => json!(edit(&st, &u, num(id)?, &body(&b)?)?),
        (&Method::DELETE, ["messages", id]) => delete(&st, &u, num(id)?)?,
        (&Method::PUT, [id]) => json!(update(&st, &u, id, &body(&b)?)?),
        (&Method::GET, [id, "messages"]) => {
            let before = q.as_deref().and_then(|q| q.strip_prefix("before=")).and_then(|n| n.parse().ok());
            messages(&st, &u, id, before)?
        }
        (&Method::POST, [id, "messages"]) => json!(post(&st, &u, id, &body(&b)?)?),
        (&Method::POST, [id, "read"]) => read(&st, &u, id, body(&b)?.get("last_id").and_then(Value::as_i64).unwrap_or(0))?,
        _ => return Err(ApiError::not_found()),
    };
    Ok(Json(v))
}

pub const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS chat_channels(
       id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
       name TEXT NOT NULL, dm TEXT NOT NULL DEFAULT '', archived INTEGER NOT NULL DEFAULT 0,
       created_by TEXT NOT NULL, created_at INTEGER NOT NULL);
    CREATE INDEX IF NOT EXISTS chat_channels_by_ws ON chat_channels(workspace_id);
    CREATE TABLE IF NOT EXISTS chat_messages(
       id INTEGER PRIMARY KEY AUTOINCREMENT,
       channel_id TEXT NOT NULL REFERENCES chat_channels(id) ON DELETE CASCADE,
       user_id TEXT NOT NULL, user_name TEXT NOT NULL, body TEXT NOT NULL,
       card TEXT NOT NULL DEFAULT '', mentions TEXT NOT NULL DEFAULT '',
       at INTEGER NOT NULL, edited_at INTEGER NOT NULL DEFAULT 0);
    CREATE INDEX IF NOT EXISTS chat_messages_by_channel ON chat_messages(channel_id, id);
    CREATE TABLE IF NOT EXISTS chat_reads(
       channel_id TEXT NOT NULL REFERENCES chat_channels(id) ON DELETE CASCADE,
       user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
       last_read INTEGER NOT NULL, PRIMARY KEY(channel_id, user_id));";

const MAX_BODY: usize = 4000;
const PAGE: i64 = 50;
/// Messages per person per minute.
const RATE: u32 = 60;

/// The two people of a direct message, as stored: ",a,b," (sorted).
fn dm_key(a: &str, b: &str) -> String {
    let (x, y) = if a <= b { (a, b) } else { (b, a) };
    format!(",{x},{y},")
}

fn dm_members(dm: &str) -> Vec<String> {
    dm.split(',').filter(|s| !s.is_empty()).map(String::from).collect()
}

/// A channel the user may see: (workspace, direct message people). "Not found" otherwise.
fn channel_for(st: &AppState, id: &str, u: &User) -> Result<(String, Vec<String>, bool), ApiError> {
    let row: Option<(String, String, bool)> =
        st.conn().query_row("SELECT workspace_id,dm,archived FROM chat_channels WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?;
    let (wid, dm, archived) = row.ok_or_else(ApiError::not_found)?;
    role(st, &wid, u)?;
    let to = dm_members(&dm);
    if !to.is_empty() && !to.contains(&u.id) {
        return Err(ApiError::not_found());
    }
    Ok((wid, to, archived))
}

fn emit(st: &AppState, wid: &str, to: Vec<String>, channel_id: &str, channel: Option<ChatChannel>, message: Option<ChatMessage>, deleted: i64) {
    st.emit(Event::Chat { workspace_id: wid.into(), to, channel_id: channel_id.into(), channel, message, deleted });
}

const CHANNEL_COLS: &str = "ch.id,ch.workspace_id,ch.name,ch.dm,ch.archived,
    COALESCE((SELECT MAX(id) FROM chat_messages WHERE channel_id=ch.id),0),
    COALESCE((SELECT last_read FROM chat_reads WHERE channel_id=ch.id AND user_id=?1),0)";

fn channel_row(r: &rusqlite::Row) -> rusqlite::Result<ChatChannel> {
    Ok(ChatChannel {
        id: r.get(0)?,
        workspace_id: r.get(1)?,
        name: r.get(2)?,
        members: dm_members(&r.get::<_, String>(3)?),
        archived: r.get(4)?,
        last_id: r.get(5)?,
        last_read: r.get(6)?,
        unread: 0,
        mentions: 0,
    })
}

/// Unread messages (from others) and those mentioning `me`, after `last_read`.
fn counts(c: &Connection, ch: &mut ChatChannel, me: &str) -> rusqlite::Result<()> {
    if ch.last_id > ch.last_read {
        (ch.unread, ch.mentions) = c.query_row(
            "SELECT COUNT(*), COALESCE(SUM(instr(mentions, ?3) > 0),0) FROM chat_messages WHERE channel_id=?1 AND id>?2 AND user_id<>?4",
            params![ch.id, ch.last_read, format!(",{me},"), me],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
    }
    Ok(())
}

fn channel(c: &Connection, id: &str, me: &str) -> rusqlite::Result<ChatChannel> {
    c.query_row(&format!("SELECT {CHANNEL_COLS} FROM chat_channels ch WHERE ch.id=?2"), params![me, id], channel_row)
}

/// The workspace's channels and the user's direct messages, with unread counts; the people
/// to talk to. Makes `#general` the first time.
fn list(st: &AppState, u: &User, wid: &str) -> Result<Value, ApiError> {
    role(st, wid, u)?;
    let c = st.conn();
    let any: i64 = c.query_row("SELECT COUNT(*) FROM chat_channels WHERE workspace_id=?1 AND dm=''", [wid], |r| r.get(0))?;
    if any == 0 {
        c.execute("INSERT INTO chat_channels(id,workspace_id,name,created_by,created_at) VALUES(?1,?2,'general',?3,?4)", params![new_id(), wid, u.id, now()])?;
    }
    let mut q = c.prepare(&format!(
        "SELECT {CHANNEL_COLS} FROM chat_channels ch WHERE ch.workspace_id=?2 AND (ch.dm='' OR instr(ch.dm, ?3) > 0) ORDER BY ch.dm<>'', ch.name"
    ))?;
    let mut list = q.query_map(params![u.id, wid, format!(",{},", u.id)], channel_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    for ch in list.iter_mut() {
        counts(&c, ch, &u.id)?;
    }
    let people: Vec<Value> = db::workspace_members(&c, wid)?.into_iter().map(|m| json!({ "id": m.user_id, "name": m.name })).collect();
    Ok(json!({ "channels": list, "people": people }))
}

/// Unread messages per workspace: `{ "<workspace id>": [unread, mentions] }`.
fn unread(st: &AppState, u: &User) -> Result<HashMap<String, [i64; 2]>, ApiError> {
    let c = st.conn();
    let mut out: HashMap<String, [i64; 2]> = HashMap::new();
    // cheap when nobody chats: no channels, no rows
    let mut q = c.prepare(&format!(
        "SELECT {CHANNEL_COLS} FROM chat_channels ch WHERE ch.archived=0 AND (ch.dm='' OR instr(ch.dm, ?2) > 0)"
    ))?;
    let all = q.query_map(params![u.id, format!(",{},", u.id)], channel_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    if all.is_empty() {
        return Ok(out);
    }
    let mine: std::collections::HashSet<String> = db::workspaces_of(&c, &u.id)?.into_iter().map(|w| w.id).collect();
    for mut ch in all.into_iter().filter(|ch| mine.contains(&ch.workspace_id)) {
        counts(&c, &mut ch, &u.id)?;
        if ch.unread > 0 {
            let e = out.entry(ch.workspace_id).or_default();
            e[0] += ch.unread;
            e[1] += ch.mentions;
        }
    }
    Ok(out)
}

fn clean_name(name: &str) -> Result<String, ApiError> {
    let n: String = name.trim().trim_start_matches('#').trim().to_lowercase().split_whitespace().collect::<Vec<_>>().join("-");
    if n.is_empty() || n.chars().count() > 40 {
        return Err(ApiError::bad("A channel name is 1 to 40 characters."));
    }
    Ok(n)
}

/// Make a channel `{name}` (editors and up), or open the direct message `{user_id}` with a
/// teammate (anyone).
fn create(st: &AppState, u: &User, wid: &str, b: &Value) -> Result<ChatChannel, ApiError> {
    let my = role(st, wid, u)?;
    let c = st.conn();
    let other = text(b, "user_id");
    if !other.is_empty() {
        if other == u.id || db::role_in(&c, wid, &other)?.is_none() {
            return Err(ApiError::bad("That person isn't in this workspace."));
        }
        let key = dm_key(&u.id, &other);
        let found: Option<String> = c.query_row("SELECT id FROM chat_channels WHERE workspace_id=?1 AND dm=?2", params![wid, key], |r| r.get(0)).optional()?;
        let id = match found {
            Some(id) => id,
            None => {
                let id = new_id();
                c.execute("INSERT INTO chat_channels(id,workspace_id,name,dm,created_by,created_at) VALUES(?1,?2,'',?3,?4,?5)", params![id, wid, key, u.id, now()])?;
                id
            }
        };
        return Ok(channel(&c, &id, &u.id)?);
    }
    if !my.can_edit() {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "Viewers can chat, but only editors can make channels."));
    }
    let name = clean_name(&text(b, "name"))?;
    let taken: i64 = c.query_row("SELECT COUNT(*) FROM chat_channels WHERE workspace_id=?1 AND dm='' AND name=?2", params![wid, name], |r| r.get(0))?;
    if taken > 0 {
        return Err(ApiError::new(StatusCode::CONFLICT, format!("There is already a #{name}.")));
    }
    let id = new_id();
    c.execute("INSERT INTO chat_channels(id,workspace_id,name,created_by,created_at) VALUES(?1,?2,?3,?4,?5)", params![id, wid, name, u.id, now()])?;
    let ch = channel(&c, &id, &u.id)?;
    drop(c);
    emit(st, wid, vec![], &id, Some(ch.clone()), None, 0);
    Ok(ch)
}

/// Rename `{name}` or archive `{archived}` a channel: whoever made it, or the workspace's
/// admins. `#general` stays.
fn update(st: &AppState, u: &User, id: &str, b: &Value) -> Result<ChatChannel, ApiError> {
    let (wid, to, _) = channel_for(st, id, u)?;
    let my = role(st, &wid, u)?;
    let c = st.conn();
    let (name, by): (String, String) = c.query_row("SELECT name,created_by FROM chat_channels WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    if !to.is_empty() || name == "general" || (by != u.id && !my.can_manage()) {
        return Err(ApiError::forbidden());
    }
    if let Some(n) = b.get("name").and_then(Value::as_str) {
        let n = clean_name(n)?;
        let taken: i64 = c.query_row("SELECT COUNT(*) FROM chat_channels WHERE workspace_id=?1 AND dm='' AND name=?2 AND id<>?3", params![wid, n, id], |r| r.get(0))?;
        if taken > 0 {
            return Err(ApiError::new(StatusCode::CONFLICT, format!("There is already a #{n}.")));
        }
        c.execute("UPDATE chat_channels SET name=?2 WHERE id=?1", params![id, n])?;
    }
    if let Some(a) = b.get("archived").and_then(Value::as_bool) {
        c.execute("UPDATE chat_channels SET archived=?2 WHERE id=?1", params![id, a])?;
    }
    let ch = channel(&c, id, &u.id)?;
    drop(c);
    emit(st, &wid, vec![], id, Some(ch.clone()), None, 0);
    Ok(ch)
}

const MSG_COLS: &str = "id,channel_id,user_id,user_name,body,card,mentions,at,edited_at";

fn msg_row(r: &rusqlite::Row) -> rusqlite::Result<ChatMessage> {
    let card: String = r.get(5)?;
    Ok(ChatMessage {
        id: r.get(0)?,
        channel_id: r.get(1)?,
        user_id: r.get(2)?,
        user_name: r.get(3)?,
        body: r.get(4)?,
        card: serde_json::from_str(&card).ok(),
        mentions: dm_members(&r.get::<_, String>(6)?),
        at: r.get(7)?,
        edited_at: r.get(8)?,
    })
}

/// A page of messages, oldest first: the newest ones, or those before an id ("load older").
fn messages(st: &AppState, u: &User, id: &str, before: Option<i64>) -> Result<Value, ApiError> {
    channel_for(st, id, u)?;
    let c = st.conn();
    let mut s = c.prepare(&format!("SELECT {MSG_COLS} FROM chat_messages WHERE channel_id=?1 AND id<?2 ORDER BY id DESC LIMIT ?3"))?;
    let mut list = s.query_map(params![id, before.unwrap_or(i64::MAX), PAGE], msg_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    list.reverse();
    Ok(json!({ "more": list.len() as i64 == PAGE, "messages": list }))
}

fn clean_body(b: &str, card: bool) -> Result<String, ApiError> {
    let b = b.trim();
    if b.is_empty() && !card {
        return Err(ApiError::bad("Write a message first."));
    }
    if b.chars().count() > MAX_BODY {
        return Err(ApiError::bad("That message is too long (4,000 characters at most)."));
    }
    Ok(b.to_string())
}

/// What a card shows, read from the workspace (so it can't point elsewhere).
fn card(c: &Connection, wid: &str, r: &Value) -> Result<ChatCard, ApiError> {
    let gone = || ApiError::bad("That is no longer in this workspace.");
    let rid = text(r, "id");
    let (kind, name, method) = match text(r, "kind").as_str() {
        "collection" => {
            let col = db::get_collection(c, &rid)?.filter(|x| x.workspace_id == wid).ok_or_else(gone)?;
            ("collection", col.name, String::new())
        }
        "environment" => {
            let e = db::get_env(c, &rid)?.filter(|x| x.workspace_id == wid).ok_or_else(gone)?;
            ("environment", e.name, String::new())
        }
        _ => {
            let it = db::get_item(c, &rid)?.ok_or_else(gone)?;
            if db::get_collection(c, &it.collection_id)?.is_none_or(|col| col.workspace_id != wid) {
                return Err(gone());
            }
            match it.data {
                ItemData::Request(q) => ("request", it.name, q.method),
                ItemData::Folder(_) => ("folder", it.name, String::new()),
            }
        }
    };
    Ok(ChatCard { kind: kind.into(), id: rid, name: name.chars().take(200).collect(), method })
}

fn too_fast(st: &AppState, user_id: &str) -> bool {
    let mut m = st.notice_posts.lock().unwrap_or_else(|e| e.into_inner());
    let t = now();
    let e = m.entry(format!("chat:{user_id}")).or_insert((0, t));
    if t - e.1 >= 60 {
        *e = (0, t);
    }
    e.0 += 1;
    e.0 > RATE
}

/// A new message `{body, card?: {kind, id}, mentions?: [user ids]}` (only people in the
/// workspace count as mentioned).
fn post(st: &AppState, u: &User, id: &str, b: &Value) -> Result<ChatMessage, ApiError> {
    let (wid, to, archived) = channel_for(st, id, u)?;
    if archived {
        return Err(ApiError::bad("This channel is archived."));
    }
    let card_ref = b.get("card").filter(|c| c.is_object());
    let body = clean_body(&text(b, "body"), card_ref.is_some())?;
    if too_fast(st, &u.id) {
        return Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, "You're sending very fast. Wait a minute and try again."));
    }
    let msg = {
        let c = st.conn();
        let card = card_ref.map(|r| card(&c, &wid, r)).transpose()?;
        let mut mentions: Vec<String> = vec![];
        let picked = b.get("mentions").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        for m in picked.iter().filter_map(Value::as_str).take(20) {
            if m != u.id && !mentions.iter().any(|x| x == m) && db::role_in(&c, &wid, m)?.is_some() {
                mentions.push(m.to_string());
            }
        }
        let stored = if mentions.is_empty() { String::new() } else { format!(",{},", mentions.join(",")) };
        let card_json = card.as_ref().map(|x| serde_json::to_string(x).unwrap_or_default()).unwrap_or_default();
        let t = now();
        c.execute(
            "INSERT INTO chat_messages(channel_id,user_id,user_name,body,card,mentions,at) VALUES(?1,?2,?3,?4,?5,?6,?7)",
            params![id, u.id, u.name, body, card_json, stored, t],
        )?;
        let m = ChatMessage { id: c.last_insert_rowid(), channel_id: id.to_string(), user_id: u.id.clone(), user_name: u.name.clone(), body, card, mentions, at: t, edited_at: 0 };
        // your own message marks the channel read for you
        mark(&c, id, &u.id, m.id)?;
        m
    };
    emit(st, &wid, to, id, None, Some(msg.clone()), 0);
    Ok(msg)
}

fn owner(st: &AppState, id: i64, u: &User) -> Result<(ChatMessage, String, Vec<String>, Role), ApiError> {
    let m = st.conn().query_row(&format!("SELECT {MSG_COLS} FROM chat_messages WHERE id=?1"), [id], msg_row).optional()?.ok_or_else(ApiError::not_found)?;
    let (wid, to, _) = channel_for(st, &m.channel_id, u)?;
    let r = role(st, &wid, u)?;
    Ok((m, wid, to, r))
}

/// Change your own message `{body}`.
fn edit(st: &AppState, u: &User, id: i64, b: &Value) -> Result<ChatMessage, ApiError> {
    let (mut m, wid, to, _) = owner(st, id, u)?;
    if m.user_id != u.id {
        return Err(ApiError::forbidden());
    }
    m.body = clean_body(&text(b, "body"), m.card.is_some())?;
    m.edited_at = now();
    st.conn().execute("UPDATE chat_messages SET body=?2, edited_at=?3 WHERE id=?1", params![id, m.body, m.edited_at])?;
    let cid = m.channel_id.clone();
    emit(st, &wid, to, &cid, None, Some(m.clone()), 0);
    Ok(m)
}

/// Delete your own message, or anyone's in a channel if you manage the workspace.
fn delete(st: &AppState, u: &User, id: i64) -> Result<Value, ApiError> {
    let (m, wid, to, r) = owner(st, id, u)?;
    if m.user_id != u.id && !(r.can_manage() && to.is_empty()) {
        return Err(ApiError::forbidden());
    }
    st.conn().execute("DELETE FROM chat_messages WHERE id=?1", [id])?;
    emit(st, &wid, to, &m.channel_id, None, None, id);
    Ok(json!({ "ok": true }))
}

fn mark(c: &Connection, channel: &str, user: &str, last: i64) -> rusqlite::Result<()> {
    c.execute(
        "INSERT INTO chat_reads(channel_id,user_id,last_read) VALUES(?1,?2,?3)
         ON CONFLICT(channel_id,user_id) DO UPDATE SET last_read=MAX(last_read, excluded.last_read)",
        params![channel, user, last],
    )?;
    Ok(())
}

/// "I have read up to here" (only ever moves forward).
fn read(st: &AppState, u: &User, id: &str, last_id: i64) -> Result<Value, ApiError> {
    channel_for(st, id, u)?;
    mark(&st.conn(), id, &u.id, last_id)?;
    Ok(json!({ "ok": true }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let c = db::open(":memory:").unwrap();
        c.execute_batch(
            "INSERT INTO users(id,name,email,pw_hash,created_at) VALUES('a','Ann','a@x.test','!',1),('b','Bo','b@x.test','!',1);
             INSERT INTO workspaces(id,name,created_at) VALUES('w','W',1);
             INSERT INTO chat_channels(id,workspace_id,name,created_by,created_at) VALUES('g','w','general','a',1);",
        )
        .unwrap();
        c
    }

    fn say(c: &Connection, who: &str, mentions: &str) -> i64 {
        c.execute("INSERT INTO chat_messages(channel_id,user_id,user_name,body,mentions,at) VALUES('g',?1,'x','hi',?2,1)", params![who, mentions]).unwrap();
        c.last_insert_rowid()
    }

    #[test]
    fn unread_counts_follow_the_read_marker_and_skip_your_own() {
        let c = db();
        say(&c, "a", "");
        let m2 = say(&c, "b", ",a,");
        let m3 = say(&c, "b", "");
        let mut ch = channel(&c, "g", "a").unwrap();
        counts(&c, &mut ch, "a").unwrap();
        assert_eq!((ch.last_id, ch.unread, ch.mentions), (m3, 2, 1));
        mark(&c, "g", "a", m2).unwrap();
        mark(&c, "g", "a", 1).unwrap(); // never moves back
        let mut ch = channel(&c, "g", "a").unwrap();
        counts(&c, &mut ch, "a").unwrap();
        assert_eq!((ch.last_read, ch.unread, ch.mentions), (m2, 1, 0));
    }

    #[test]
    fn names_and_direct_messages() {
        assert_eq!(clean_name(" #Release Notes ").ok().as_deref(), Some("release-notes"));
        assert!(clean_name("  ").is_err());
        assert_eq!(dm_key("b", "a"), dm_key("a", "b"));
        assert_eq!(dm_members(&dm_key("b", "a")), vec!["a", "b"]);
        assert!(clean_body("  ", false).is_err() && clean_body("", true).is_ok());
    }
}
