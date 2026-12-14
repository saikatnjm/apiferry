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
use axum::http::{header, HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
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
//   POST      /api/chat/{id}/files?name=         raw file body (10 MB at most) -> {id,name,size,mime}
//   GET       /api/chat/files/{id}               the file, as a download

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
pub async fn chat(State(st): S, AuthUser(u): AuthUser, m: Method, hd: HeaderMap, Path(path): Path<String>, RawQuery(q): RawQuery, b: Bytes) -> Result<Response, ApiError> {
    let parts: Vec<&str> = path.split('/').collect();
    let num = |s: &str| s.parse::<i64>().map_err(|_| ApiError::not_found());
    let v = match (&m, parts.as_slice()) {
        (&Method::GET, ["unread"]) => json!(unread(&st, &u)?),
        (&Method::GET, ["files", id]) => return download(&st, &u, id),
        (&Method::POST, [id, "files"]) => {
            let name = q.as_deref().unwrap_or("").split('&').find_map(|p| p.strip_prefix("name=")).map(unescape).unwrap_or_default();
            let mime = hd.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("");
            upload(&st, &u, id, &name, mime, &b)?
        }
        (&Method::PUT, ["messages", id]) => json!(edit(&st, &u, num(id)?, &body(&b)?)?),
        (&Method::DELETE, ["messages", id]) => delete(&st, &u, num(id)?)?,
        (&Method::PUT, [id]) => json!(update(&st, &u, id, &body(&b)?)?),
        (&Method::GET, ["search"]) => search(&st, &u, &param(&q, "wid"), &param(&q, "q"), &param(&q, "channel"))?,
        (&Method::GET, [id, "pins"]) => pins(&st, &u, id)?,
        (&Method::PUT, ["messages", id, "pin"]) => pin(&st, &u, num(id)?, true)?,
        (&Method::DELETE, ["messages", id, "pin"]) => pin(&st, &u, num(id)?, false)?,
        (&Method::GET, [id, "messages"]) => match param(&q, "around").parse::<i64>() {
            Ok(mid) => around(&st, &u, id, mid)?,
            Err(_) => messages(&st, &u, id, param(&q, "before").parse().ok())?,
        },
        (&Method::POST, [id, "messages"]) => json!(post(&st, &u, id, &body(&b)?)?),
        (&Method::POST, [id, "read"]) => read(&st, &u, id, body(&b)?.get("last_id").and_then(Value::as_i64).unwrap_or(0))?,
        _ => return Err(ApiError::not_found()),
    };
    Ok(Json(v).into_response())
}

pub const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS chat_channels(
       id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL DEFAULT '', team_id TEXT NOT NULL DEFAULT '',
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
       last_read INTEGER NOT NULL, PRIMARY KEY(channel_id, user_id));
    CREATE TABLE IF NOT EXISTS chat_files(
       id TEXT PRIMARY KEY, channel_id TEXT NOT NULL REFERENCES chat_channels(id) ON DELETE CASCADE,
       user_id TEXT NOT NULL, name TEXT NOT NULL, mime TEXT NOT NULL, size INTEGER NOT NULL,
       data BLOB NOT NULL, at INTEGER NOT NULL);
    CREATE INDEX IF NOT EXISTS chat_files_by_channel ON chat_files(channel_id);
    CREATE TABLE IF NOT EXISTS chat_pins(
       channel_id TEXT NOT NULL REFERENCES chat_channels(id) ON DELETE CASCADE,
       message_id INTEGER NOT NULL REFERENCES chat_messages(id) ON DELETE CASCADE,
       pinned_by TEXT NOT NULL, by_name TEXT NOT NULL, at INTEGER NOT NULL,
       PRIMARY KEY(channel_id, message_id));";

/// Chat used to live in each workspace (and went with it). Now a team's channels are shared by all
/// its workspaces and a direct message is one per pair of people. Rebuilds the table once, without
/// the workspace cascade; every message is kept (`db::open` saves a copy of the database first).
pub fn to_team_chat(c: &Connection) -> rusqlite::Result<()> {
    let before: i64 = c.query_row("SELECT COUNT(*) FROM chat_messages", [], |r| r.get(0))?;
    // the old table is dropped: its messages must not go with it
    c.execute_batch("PRAGMA foreign_keys=OFF;")?;
    let done = c.execute_batch(
        "BEGIN;
         CREATE TABLE chat_channels_new(
            id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL DEFAULT '', team_id TEXT NOT NULL DEFAULT '',
            name TEXT NOT NULL, dm TEXT NOT NULL DEFAULT '', archived INTEGER NOT NULL DEFAULT 0,
            created_by TEXT NOT NULL, created_at INTEGER NOT NULL);
         INSERT INTO chat_channels_new(id,workspace_id,team_id,name,dm,archived,created_by,created_at)
           SELECT ch.id, ch.workspace_id,
                  CASE WHEN ch.dm='' THEN COALESCE((SELECT w.team_id FROM workspaces w WHERE w.id=ch.workspace_id),'') ELSE '' END,
                  ch.name, ch.dm, ch.archived, ch.created_by, ch.created_at
           FROM chat_channels ch;
         DROP TABLE chat_channels;
         ALTER TABLE chat_channels_new RENAME TO chat_channels;
         CREATE INDEX IF NOT EXISTS chat_channels_by_ws ON chat_channels(workspace_id);
         COMMIT;",
    );
    if done.is_err() {
        let _ = c.execute_batch("ROLLBACK;");
    }
    c.execute_batch("PRAGMA foreign_keys=ON;")?;
    done?;
    let after: i64 = c.query_row("SELECT COUNT(*) FROM chat_messages", [], |r| r.get(0))?;
    let orphans: i64 = c.query_row("SELECT COUNT(*) FROM chat_messages WHERE channel_id NOT IN (SELECT id FROM chat_channels)", [], |r| r.get(0))?;
    if after != before || orphans > 0 {
        return Err(rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CORRUPT),
            Some(format!("chat change check failed ({before} messages before, {after} after, {orphans} without a channel)")),
        ));
    }
    Ok(())
}

/// One channel per name in a team, one direct message per pair: fold duplicates (left by
/// per-workspace chat) into the oldest, moving their messages and read markers. Cheap when there
/// is nothing to fold (runs at start-up).
pub fn merge(c: &Connection) -> rusqlite::Result<()> {
    let groups: Vec<Vec<String>> = {
        let mut q = c.prepare(
            "SELECT group_concat(id, ' ') FROM (SELECT id, dm, team_id, name FROM chat_channels ORDER BY created_at, id)
             WHERE dm<>'' OR team_id<>'' GROUP BY CASE WHEN dm<>'' THEN 'dm' || dm ELSE 'team' || team_id || '#' || name END HAVING COUNT(*) > 1",
        )?;
        let rows = q.query_map([], |r| r.get::<_, String>(0))?;
        rows.map(|r| r.map(|s| s.split(' ').map(String::from).collect())).collect::<rusqlite::Result<_>>()?
    };
    for ids in groups {
        let keep = &ids[0];
        for gone in &ids[1..] {
            c.execute("UPDATE chat_messages SET channel_id=?1 WHERE channel_id=?2", params![keep, gone])?;
            c.execute("UPDATE chat_files SET channel_id=?1 WHERE channel_id=?2", params![keep, gone])?;
            c.execute("UPDATE snippets SET channel_id=?1 WHERE channel_id=?2", params![keep, gone])?;
            c.execute(
                "INSERT INTO chat_reads(channel_id,user_id,last_read) SELECT ?1,user_id,last_read FROM chat_reads WHERE channel_id=?2 AND true
                 ON CONFLICT(channel_id,user_id) DO UPDATE SET last_read=MAX(last_read, excluded.last_read)",
                params![keep, gone],
            )?;
            // still in use anywhere: stays open
            c.execute("UPDATE chat_channels SET archived=MIN(archived,(SELECT archived FROM chat_channels WHERE id=?2)) WHERE id=?1", params![keep, gone])?;
            c.execute("DELETE FROM chat_channels WHERE id=?1", [gone])?;
        }
    }
    forget_gone(c)
}

/// A team or personal workspace was deleted: its channels (and their messages) go too. Direct
/// messages stay with their people.
pub fn forget_gone(c: &Connection) -> rusqlite::Result<()> {
    c.execute(
        "DELETE FROM chat_channels WHERE dm='' AND (
            (team_id<>'' AND team_id NOT IN (SELECT id FROM teams)) OR
            (team_id='' AND workspace_id NOT IN (SELECT id FROM workspaces)))",
        [],
    )?;
    Ok(())
}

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
/// Where a channel belongs. A team's channels are the same in all its workspaces; a direct message
/// is its two people's, wherever they are; a personal workspace (no team) has its own channels.
pub(crate) struct Scope {
    /// The workspace it was started in (only meaningful for a personal workspace's channel).
    pub(crate) wid: String,
    team: String,
    /// A direct message's two people.
    to: Vec<String>,
    pub(crate) archived: bool,
}

/// A channel the user may see. "Not found" otherwise.
pub(crate) fn channel_for(st: &AppState, id: &str, u: &User) -> Result<Scope, ApiError> {
    let row: Option<(String, String, String, bool)> = st
        .conn()
        .query_row("SELECT workspace_id,team_id,dm,archived FROM chat_channels WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .optional()?;
    let (wid, team, dm, archived) = row.ok_or_else(ApiError::not_found)?;
    let to = dm_members(&dm);
    if !to.is_empty() {
        if !to.contains(&u.id) {
            return Err(ApiError::not_found());
        }
    } else if !team.is_empty() {
        if db::team_role(&st.conn(), &team, &u.id)?.is_none() {
            return Err(ApiError::not_found());
        }
    } else {
        role(st, &wid, u)?;
    }
    Ok(Scope { wid, team, to, archived })
}

/// May `u` rename, archive, or delete others' messages in this channel? (Team owners and admins
/// for a team's channels; the workspace's managers for a personal workspace's; nobody in a DM.)
fn manages(st: &AppState, s: &Scope, u: &User) -> Result<bool, ApiError> {
    Ok(if !s.to.is_empty() {
        false
    } else if !s.team.is_empty() {
        db::team_role(&st.conn(), &s.team, &u.id)?.is_some_and(|r| r.can_manage())
    } else {
        role(st, &s.wid, u)?.can_manage()
    })
}

/// Everyone who shares a team with `me` (me included), by name: who I can message directly.
fn teammates(c: &Connection, me: &str) -> rusqlite::Result<Vec<(String, String)>> {
    let mut q = c.prepare(
        "SELECT DISTINCT u.id, u.name FROM team_members a JOIN team_members b ON b.team_id=a.team_id
         JOIN users u ON u.id=b.user_id WHERE a.user_id=?1 ORDER BY u.name COLLATE NOCASE",
    )?;
    let rows = q.query_map([me], |r| Ok((r.get(0)?, r.get(1)?)))?;
    rows.collect()
}

/// The team a workspace belongs to ("" for a personal one).
fn team_of(c: &Connection, wid: &str) -> rusqlite::Result<String> {
    Ok(db::workspace_place(c, wid)?.and_then(|p| p.0).unwrap_or_default())
}

/// Is the name taken by another channel in the same place?
fn taken(c: &Connection, team: &str, wid: &str, name: &str, except: &str) -> rusqlite::Result<bool> {
    let n: i64 = c.query_row(
        "SELECT COUNT(*) FROM chat_channels WHERE dm='' AND name=?3 AND id<>?4 AND (CASE WHEN ?1<>'' THEN team_id=?1 ELSE team_id='' AND workspace_id=?2 END)",
        params![team, wid, name, except],
        |r| r.get(0),
    )?;
    Ok(n > 0)
}

fn emit(st: &AppState, s: &Scope, channel_id: &str, channel: Option<ChatChannel>, message: Option<ChatMessage>, deleted: i64) {
    emit_read(st, s, channel_id, channel, message, deleted, "", 0);
}

#[allow(clippy::too_many_arguments)]
fn emit_read(st: &AppState, s: &Scope, channel_id: &str, channel: Option<ChatChannel>, message: Option<ChatMessage>, deleted: i64, read_by: &str, read_to: i64) {
    st.emit(Event::Chat {
        workspace_id: s.wid.clone(),
        team_id: s.team.clone(),
        to: s.to.clone(),
        channel_id: channel_id.into(),
        channel,
        message,
        deleted,
        read_by: read_by.into(),
        read_to,
        pinned: 0,
    });
}

const CHANNEL_COLS: &str = "ch.id,ch.workspace_id,ch.name,ch.dm,ch.archived,
    COALESCE((SELECT MAX(id) FROM chat_messages WHERE channel_id=ch.id),0),
    COALESCE((SELECT last_read FROM chat_reads WHERE channel_id=ch.id AND user_id=?1),0), ch.team_id,
    COALESCE((SELECT last_read FROM chat_reads WHERE channel_id=ch.id AND user_id<>?1 AND instr(ch.dm, ',' || user_id || ',') > 0),0),
    COALESCE((SELECT COALESCE(NULLIF(body,''), json_extract(card,'$.name'), '') FROM chat_messages WHERE channel_id=ch.id ORDER BY id DESC LIMIT 1),''),
    COALESCE((SELECT user_name FROM chat_messages WHERE channel_id=ch.id ORDER BY id DESC LIMIT 1),''),
    COALESCE((SELECT at FROM chat_messages WHERE channel_id=ch.id ORDER BY id DESC LIMIT 1),0)";

fn channel_row(r: &rusqlite::Row) -> rusqlite::Result<ChatChannel> {
    Ok(ChatChannel {
        id: r.get(0)?,
        workspace_id: r.get(1)?,
        name: r.get(2)?,
        members: dm_members(&r.get::<_, String>(3)?),
        archived: r.get(4)?,
        last_id: r.get(5)?,
        last_read: r.get(6)?,
        team_id: r.get(7)?,
        peer_read: r.get(8)?,
        last_body: r.get(9)?,
        last_user: r.get(10)?,
        last_at: r.get(11)?,
        unread: 0,
        mentions: 0,
        ..Default::default()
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

/// The team's channels (the same in all its workspaces) and all the user's direct messages (one per
/// pair of people), with unread counts; the people to talk to. Makes `#general` the first time.
fn list(st: &AppState, u: &User, wid: &str) -> Result<Value, ApiError> {
    role(st, wid, u)?;
    let c = st.conn();
    let team = team_of(&c, wid)?;
    let any: i64 = c.query_row(
        "SELECT COUNT(*) FROM chat_channels WHERE dm='' AND (CASE WHEN ?1<>'' THEN team_id=?1 ELSE team_id='' AND workspace_id=?2 END)",
        params![team, wid],
        |r| r.get(0),
    )?;
    if any == 0 {
        c.execute(
            "INSERT INTO chat_channels(id,workspace_id,team_id,name,created_by,created_at) VALUES(?1,?2,?3,'general',?4,?5)",
            params![new_id(), wid, team, u.id, now()],
        )?;
    }
    let mut q = c.prepare(&format!(
        "SELECT {CHANNEL_COLS} FROM chat_channels ch
         WHERE (ch.dm='' AND (CASE WHEN ?4<>'' THEN ch.team_id=?4 ELSE ch.team_id='' AND ch.workspace_id=?2 END))
            OR instr(ch.dm, ?3) > 0
         ORDER BY ch.dm<>'', ch.name"
    ))?;
    let mut list = q.query_map(params![u.id, wid, format!(",{},", u.id), team], channel_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    for ch in list.iter_mut() {
        counts(&c, ch, &u.id)?;
        // shown in this workspace's chat, whichever workspace it was started in
        ch.workspace_id = wid.to_string();
    }
    // people to message: everyone who shares a team with me, from any workspace
    let people: Vec<Value> = teammates(&c, &u.id)?.into_iter().map(|(id, name)| json!({ "id": id, "name": name })).collect();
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
    let mine = db::workspaces_of(&c, &u.id)?;
    for mut ch in all {
        // the workspaces it shows in: all of mine for a direct message, the team's for its channels
        let places: Vec<&str> = if !ch.members.is_empty() {
            mine.iter().map(|w| w.id.as_str()).collect()
        } else if !ch.team_id.is_empty() {
            mine.iter().filter(|w| w.team_id.as_deref() == Some(ch.team_id.as_str())).map(|w| w.id.as_str()).collect()
        } else {
            mine.iter().filter(|w| w.id == ch.workspace_id).map(|w| w.id.as_str()).collect()
        };
        if places.is_empty() {
            continue;
        }
        counts(&c, &mut ch, &u.id)?;
        if ch.unread == 0 {
            continue;
        }
        for w in places {
            let e = out.entry(w.to_string()).or_default();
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

/// Make a channel `{name}` for the team (editors and up), or open the direct message `{user_id}`
/// with a teammate (anyone).
fn create(st: &AppState, u: &User, wid: &str, b: &Value) -> Result<ChatChannel, ApiError> {
    let my = role(st, wid, u)?;
    let c = st.conn();
    let team = team_of(&c, wid)?;
    let other = text(b, "user_id");
    if !other.is_empty() {
        if other == u.id || !teammates(&c, &u.id)?.iter().any(|(id, _)| *id == other) {
            return Err(ApiError::bad("You can message people who share a team with you."));
        }
        let key = dm_key(&u.id, &other);
        // one direct message per pair, wherever it was started
        let found: Option<String> = c.query_row("SELECT id FROM chat_channels WHERE dm=?1 ORDER BY created_at LIMIT 1", [&key], |r| r.get(0)).optional()?;
        let id = match found {
            Some(id) => id,
            None => {
                let id = new_id();
                c.execute("INSERT INTO chat_channels(id,workspace_id,name,dm,created_by,created_at) VALUES(?1,?2,'',?3,?4,?5)", params![id, wid, key, u.id, now()])?;
                id
            }
        };
        let mut ch = channel(&c, &id, &u.id)?;
        counts(&c, &mut ch, &u.id)?;
        ch.workspace_id = wid.to_string();
        return Ok(ch);
    }
    if !my.can_edit() {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "Viewers can chat, but only editors can make channels."));
    }
    let name = clean_name(&text(b, "name"))?;
    if taken(&c, &team, wid, &name, "")? {
        return Err(ApiError::new(StatusCode::CONFLICT, format!("There is already a #{name}.")));
    }
    let id = new_id();
    c.execute(
        "INSERT INTO chat_channels(id,workspace_id,team_id,name,created_by,created_at) VALUES(?1,?2,?3,?4,?5,?6)",
        params![id, wid, team, name, u.id, now()],
    )?;
    let ch = channel(&c, &id, &u.id)?;
    drop(c);
    emit(st, &Scope { wid: wid.to_string(), team, to: vec![], archived: false }, &id, Some(ch.clone()), None, 0);
    Ok(ch)
}

/// Rename `{name}` or archive `{archived}` a channel: whoever made it, or the workspace's
/// admins. `#general` stays.
fn update(st: &AppState, u: &User, id: &str, b: &Value) -> Result<ChatChannel, ApiError> {
    let s = channel_for(st, id, u)?;
    let manage = manages(st, &s, u)?;
    let c = st.conn();
    let (name, by): (String, String) = c.query_row("SELECT name,created_by FROM chat_channels WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    if !s.to.is_empty() || name == "general" || (by != u.id && !manage) {
        return Err(ApiError::forbidden());
    }
    if let Some(n) = b.get("name").and_then(Value::as_str) {
        let n = clean_name(n)?;
        if taken(&c, &s.team, &s.wid, &n, id)? {
            return Err(ApiError::new(StatusCode::CONFLICT, format!("There is already a #{n}.")));
        }
        c.execute("UPDATE chat_channels SET name=?2 WHERE id=?1", params![id, n])?;
    }
    if let Some(a) = b.get("archived").and_then(Value::as_bool) {
        c.execute("UPDATE chat_channels SET archived=?2 WHERE id=?1", params![id, a])?;
    }
    let ch = channel(&c, id, &u.id)?;
    drop(c);
    emit(st, &s, id, Some(ch.clone()), None, 0);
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

/// A query value by name ("" when missing).
fn param(q: &Option<String>, name: &str) -> String {
    q.as_deref()
        .unwrap_or("")
        .split('&')
        .find_map(|p| p.strip_prefix(name).and_then(|r| r.strip_prefix('=')))
        .map(unescape)
        .unwrap_or_default()
}

/// The messages around one (a search result or a pin opened): up to a page before and after it.
fn around(st: &AppState, u: &User, id: &str, mid: i64) -> Result<Value, ApiError> {
    channel_for(st, id, u)?;
    let c = st.conn();
    let half = PAGE / 2;
    let mut older = c
        .prepare(&format!("SELECT {MSG_COLS} FROM chat_messages WHERE channel_id=?1 AND id<=?2 ORDER BY id DESC LIMIT ?3"))?
        .query_map(params![id, mid, half + 1], msg_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let more = older.len() as i64 > half;
    older.truncate(half as usize);
    older.reverse();
    let newer = c
        .prepare(&format!("SELECT {MSG_COLS} FROM chat_messages WHERE channel_id=?1 AND id>?2 ORDER BY id LIMIT ?3"))?
        .query_map(params![id, mid, half + 1], msg_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let later = newer.len() as i64 > half;
    older.extend(newer.into_iter().take(half as usize));
    Ok(json!({ "more": more, "newer": later, "messages": older }))
}

/// Find messages (text or file name) in the chats `u` sees from workspace `wid`, or in one of
/// them: the newest 50 matches.
fn search(st: &AppState, u: &User, wid: &str, q: &str, only: &str) -> Result<Value, ApiError> {
    let q = q.trim();
    if q.chars().count() < 2 || q.len() > 200 {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Type at least 2 characters to search."));
    }
    let visible = list(st, u, wid)?;
    let ids: Vec<&str> = visible["channels"]
        .as_array()
        .map(|l| l.iter().filter_map(|c| c["id"].as_str()).filter(|c| only.is_empty() || *c == only).collect())
        .unwrap_or_default();
    let like = format!("%{}%", q.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
    let c = st.conn();
    let mut s = c.prepare(&format!(
        "SELECT {MSG_COLS} FROM chat_messages WHERE channel_id IN (SELECT value FROM json_each(?1))
           AND (body LIKE ?2 ESCAPE '\\' OR (CASE WHEN card='' THEN 0 ELSE json_extract(card,'$.name') LIKE ?2 ESCAPE '\\' END))
         ORDER BY id DESC LIMIT 50"
    ))?;
    let found = s.query_map(params![json!(ids).to_string(), like], msg_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(json!({ "messages": found }))
}

/// Most pins a chat keeps.
const MAX_PINS: i64 = 50;

/// A chat's pinned messages, last pinned first, with who pinned them.
fn pins(st: &AppState, u: &User, id: &str) -> Result<Value, ApiError> {
    channel_for(st, id, u)?;
    let c = st.conn();
    let cols: Vec<String> = MSG_COLS.split(',').map(|x| format!("m.{x}")).collect();
    let mut s = c.prepare(&format!(
        "SELECT {}, p.by_name, p.at FROM chat_pins p JOIN chat_messages m ON m.id=p.message_id
         WHERE p.channel_id=?1 ORDER BY p.at DESC, p.message_id DESC LIMIT ?2",
        cols.join(",")
    ))?;
    let list = s
        .query_map(params![id, MAX_PINS], |r| Ok(json!({ "message": msg_row(r)?, "by": r.get::<_, String>(9)?, "at": r.get::<_, i64>(10)? })))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(json!({ "pins": list }))
}

/// Pin or unpin a message (anyone in the chat may), and tell everyone in it.
fn pin(st: &AppState, u: &User, mid: i64, on: bool) -> Result<Value, ApiError> {
    let (m, s, _) = owner(st, mid, u)?;
    {
        let c = st.conn();
        if on {
            let n: i64 = c.query_row("SELECT COUNT(*) FROM chat_pins WHERE channel_id=?1", [&m.channel_id], |r| r.get(0))?;
            if n >= MAX_PINS {
                return Err(ApiError::new(StatusCode::CONFLICT, "A chat keeps 50 pins at most. Unpin one first."));
            }
            c.execute(
                "INSERT OR IGNORE INTO chat_pins(channel_id,message_id,pinned_by,by_name,at) VALUES(?1,?2,?3,?4,?5)",
                params![m.channel_id, mid, u.id, u.name, now()],
            )?;
        } else {
            c.execute("DELETE FROM chat_pins WHERE channel_id=?1 AND message_id=?2", params![m.channel_id, mid])?;
        }
    }
    st.emit(Event::Chat {
        workspace_id: s.wid.clone(),
        team_id: s.team.clone(),
        to: s.to.clone(),
        channel_id: m.channel_id.clone(),
        channel: None,
        message: None,
        deleted: 0,
        read_by: String::new(),
        read_to: 0,
        pinned: if on { mid } else { -mid },
    });
    Ok(json!({ "ok": true }))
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

/// What a card shows, read from the database (so it can't point anywhere the readers can't go): in a
/// team channel, a workspace of that team; in a direct message, one both people can open; in a
/// personal workspace's channel, that workspace. The sender must be able to open it too.
fn card(c: &Connection, s: &Scope, cid: &str, me: &str, r: &Value) -> Result<ChatCard, ApiError> {
    let gone = || ApiError::bad("That is no longer in this workspace.");
    let ok = |w: &str| -> Result<bool, ApiError> {
        if db::role_in(c, w, me)?.is_none() {
            return Ok(false);
        }
        if !s.to.is_empty() {
            for p in &s.to {
                if db::role_in(c, w, p)?.is_none() {
                    return Ok(false);
                }
            }
            return Ok(true);
        }
        if !s.team.is_empty() {
            return Ok(team_of(c, w)? == s.team);
        }
        Ok(w == s.wid)
    };
    let rid = text(r, "id");
    let (kind, name, method) = match text(r, "kind").as_str() {
        "collection" => {
            let col = db::get_collection(c, &rid)?.ok_or_else(gone)?;
            if !ok(&col.workspace_id)? {
                return Err(gone());
            }
            ("collection", col.name, String::new())
        }
        "file" => {
            let (name, size, mime): (String, i64, String) = c
                .query_row("SELECT name,size,mime FROM chat_files WHERE id=?1 AND channel_id=?2 AND user_id=?3", params![rid, cid, me], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .optional()?
                .ok_or_else(|| ApiError::bad("Upload the file again."))?;
            return Ok(ChatCard { kind: "file".into(), id: rid, name, size, mime, method: String::new() });
        }
        "snippet" => return crate::snippets::card(c, cid, me, rid),
        "environment" => {
            let e = db::get_env(c, &rid)?.ok_or_else(gone)?;
            if !ok(&e.workspace_id)? {
                return Err(gone());
            }
            ("environment", e.name, String::new())
        }
        _ => {
            let it = db::get_item(c, &rid)?.ok_or_else(gone)?;
            let col = db::get_collection(c, &it.collection_id)?.ok_or_else(gone)?;
            if !ok(&col.workspace_id)? {
                return Err(gone());
            }
            match it.data {
                ItemData::Request(q) => ("request", it.name, q.method),
                ItemData::Folder(_) => ("folder", it.name, String::new()),
            }
        }
    };
    Ok(ChatCard { kind: kind.into(), id: rid, name: name.chars().take(200).collect(), method, ..Default::default() })
}

pub(crate) fn too_fast(st: &AppState, user_id: &str) -> bool {
    let mut m = st.notice_posts.lock().unwrap_or_else(|e| e.into_inner());
    let t = now();
    let e = m.entry(format!("chat:{user_id}")).or_insert((0, t));
    if t - e.1 >= 60 {
        *e = (0, t);
    }
    e.0 += 1;
    e.0 > RATE
}

/// A new message `{body, card?: {kind, id}, mentions?: [user ids]}` (only people who can read the
/// channel count as mentioned).
fn post(st: &AppState, u: &User, id: &str, b: &Value) -> Result<ChatMessage, ApiError> {
    let sc = channel_for(st, id, u)?;
    if sc.archived {
        return Err(ApiError::bad("This channel is archived."));
    }
    let card_ref = b.get("card").filter(|c| c.is_object());
    let body = clean_body(&text(b, "body"), card_ref.is_some())?;
    if too_fast(st, &u.id) {
        return Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, "You're sending very fast. Wait a minute and try again."));
    }
    let msg = {
        let c = st.conn();
        let card = card_ref.map(|r| card(&c, &sc, id, &u.id, r)).transpose()?;
        let mut mentions: Vec<String> = vec![];
        let picked = b.get("mentions").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        for m in picked.iter().filter_map(Value::as_str).take(20) {
            let here = if !sc.to.is_empty() {
                sc.to.iter().any(|x| x == m)
            } else if !sc.team.is_empty() {
                db::team_role(&c, &sc.team, m)?.is_some()
            } else {
                db::role_in(&c, &sc.wid, m)?.is_some()
            };
            if m != u.id && !mentions.iter().any(|x| x == m) && here {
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
    emit(st, &sc, id, None, Some(msg.clone()), 0);
    Ok(msg)
}

fn owner(st: &AppState, id: i64, u: &User) -> Result<(ChatMessage, Scope, bool), ApiError> {
    let m = st.conn().query_row(&format!("SELECT {MSG_COLS} FROM chat_messages WHERE id=?1"), [id], msg_row).optional()?.ok_or_else(ApiError::not_found)?;
    let s = channel_for(st, &m.channel_id, u)?;
    let manage = manages(st, &s, u)?;
    Ok((m, s, manage))
}

/// Change your own message `{body}`.
fn edit(st: &AppState, u: &User, id: i64, b: &Value) -> Result<ChatMessage, ApiError> {
    let (mut m, s, _) = owner(st, id, u)?;
    if m.user_id != u.id {
        return Err(ApiError::forbidden());
    }
    m.body = clean_body(&text(b, "body"), m.card.is_some())?;
    m.edited_at = now();
    st.conn().execute("UPDATE chat_messages SET body=?2, edited_at=?3 WHERE id=?1", params![id, m.body, m.edited_at])?;
    let cid = m.channel_id.clone();
    emit(st, &s, &cid, None, Some(m.clone()), 0);
    Ok(m)
}

/// Delete your own message, or anyone's in a channel if you manage the team (or the personal workspace).
fn delete(st: &AppState, u: &User, id: i64) -> Result<Value, ApiError> {
    let (m, s, manage) = owner(st, id, u)?;
    if m.user_id != u.id && !manage {
        return Err(ApiError::forbidden());
    }
    let c = st.conn();
    c.execute("DELETE FROM chat_messages WHERE id=?1", [id])?;
    if let Some(f) = m.card.as_ref().filter(|x| x.kind == "file") {
        c.execute("DELETE FROM chat_files WHERE id=?1 AND channel_id=?2", params![f.id, m.channel_id])?;
    }
    if let Some(f) = m.card.as_ref().filter(|x| x.kind == "snippet") {
        c.execute("DELETE FROM snippets WHERE id=?1 AND channel_id=?2", params![f.id, m.channel_id])?;
    }
    drop(c);
    emit(st, &s, &m.channel_id, None, None, id);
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
    let s = channel_for(st, id, u)?;
    let moved = {
        let c = st.conn();
        let before: i64 = c.query_row("SELECT COALESCE((SELECT last_read FROM chat_reads WHERE channel_id=?1 AND user_id=?2),0)", params![id, u.id], |r| r.get(0))?;
        mark(&c, id, &u.id, last_id)?;
        last_id > before
    };
    // the other person's seen ticks
    if moved && !s.to.is_empty() {
        emit_read(st, &s, id, None, None, 0, &u.id, last_id);
    }
    Ok(json!({ "ok": true }))
}

const MAX_FILE: usize = 10 * 1024 * 1024;

/// Percent-decoding of a query value (`+` is a space).
fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let hex = |x: u8| (x as char).to_digit(16);
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' if i + 2 < b.len() && hex(b[i + 1]).is_some() && hex(b[i + 2]).is_some() => {
                out.push((hex(b[i + 1]).unwrap_or(0) * 16 + hex(b[i + 2]).unwrap_or(0)) as u8);
                i += 3;
                continue;
            }
            b'+' => out.push(b' '),
            x => out.push(x),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A file name without folders or control characters, 200 characters at most.
fn clean_file_name(n: &str) -> String {
    let n: String = n.chars().filter(|c| !c.is_control() && !matches!(c, '/' | '\\')).collect();
    let n: String = n.trim().trim_start_matches('.').chars().take(200).collect();
    if n.trim().is_empty() { "file".into() } else { n }
}

/// Keep a file (the request body, `mime` from its Content-Type) for the channel. Post a message
/// with `card: {kind: "file", id}` to share it.
fn upload(st: &AppState, u: &User, id: &str, name: &str, mime: &str, data: &Bytes) -> Result<Value, ApiError> {
    let sc = channel_for(st, id, u)?;
    if sc.archived {
        return Err(ApiError::bad("This channel is archived."));
    }
    if data.is_empty() {
        return Err(ApiError::bad("That file is empty."));
    }
    if data.len() > MAX_FILE {
        return Err(ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "Files can be up to 10 MB."));
    }
    if too_fast(st, &u.id) {
        return Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, "You're sending very fast. Wait a minute and try again."));
    }
    let mime = mime.trim();
    let mime = if mime.is_empty() || mime.len() > 100 || !mime.chars().all(|c| c.is_ascii_graphic() || c == ' ') { "application/octet-stream" } else { mime };
    let (fid, name) = (new_id(), clean_file_name(name));
    st.conn().execute(
        "INSERT INTO chat_files(id,channel_id,user_id,name,mime,size,data,at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
        params![fid, id, u.id, name, mime, data.len() as i64, &data[..], now()],
    )?;
    Ok(json!({ "id": fid, "name": name, "size": data.len(), "mime": mime }))
}

/// A file of a channel the user can read, as a download.
fn download(st: &AppState, u: &User, fid: &str) -> Result<Response, ApiError> {
    let row: Option<(String, String, String, Vec<u8>)> = st
        .conn()
        .query_row("SELECT channel_id,name,mime,data FROM chat_files WHERE id=?1", [fid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .optional()?;
    let (cid, name, mime, data) = row.ok_or_else(ApiError::not_found)?;
    channel_for(st, &cid, u).map_err(|_| ApiError::not_found())?;
    let plain: String = name.chars().map(|c| if (c.is_ascii_graphic() && c != '"' && c != '\\' && c != '%') || c == ' ' { c } else { '_' }).collect();
    let utf8: String = name.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    let hv = |s: String| header::HeaderValue::from_str(&s).unwrap_or_else(|_| header::HeaderValue::from_static("application/octet-stream"));
    Ok((
        [
            (header::CONTENT_TYPE, hv(mime)),
            (header::CONTENT_DISPOSITION, hv(format!("attachment; filename=\"{plain}\"; filename*=UTF-8''{utf8}"))),
            (header::X_CONTENT_TYPE_OPTIONS, header::HeaderValue::from_static("nosniff")),
        ],
        data,
    )
        .into_response())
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
