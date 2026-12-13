//! Text snippets: a titled piece of text (a payload, a script, a log) kept for a chat channel and
//! shared in chat only through a `{kind: "snippet", id}` message card. Readers of the channel can
//! open it; deleting the message (or the channel) deletes the snippet.
//!
//!   POST /api/snippets        {channel_id, title, lang, body} -> the snippet
//!   GET  /api/snippets/{id}   the snippet (404 unless you can read its channel)
use crate::api::{ApiError, ApiResult, AuthUser, S};
use crate::chat::{channel_for, too_fast};
use crate::db::{new_id, now};
use apiferry_core::*;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value;

pub const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS snippets(
       id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL DEFAULT '',
       channel_id TEXT NOT NULL REFERENCES chat_channels(id) ON DELETE CASCADE,
       user_id TEXT NOT NULL, title TEXT NOT NULL, lang TEXT NOT NULL, body TEXT NOT NULL,
       at INTEGER NOT NULL, lines INTEGER NOT NULL);
    CREATE INDEX IF NOT EXISTS snippets_by_channel ON snippets(channel_id);";

const MAX_BODY: usize = 256 * 1024;

fn clean_title(t: &str) -> String {
    let t: String = t.chars().filter(|c| !c.is_control()).collect();
    let t: String = t.trim().chars().take(200).collect();
    if t.trim().is_empty() { "snippet".into() } else { t }
}

fn clean_lang(l: &str) -> String {
    let l: String = l.trim().to_lowercase().chars().filter(|c| matches!(c, 'a'..='z' | '0'..='9' | '+' | '#' | '-')).take(20).collect();
    if l.is_empty() { "text".into() } else { l }
}

fn row(r: &rusqlite::Row) -> rusqlite::Result<Snippet> {
    Ok(Snippet { id: r.get(0)?, workspace_id: r.get(1)?, channel_id: r.get(2)?, title: r.get(3)?, lang: r.get(4)?, body: r.get(5)?, user_id: r.get(6)?, user_name: String::new(), at: r.get(7)?, lines: r.get(8)? })
}

const COLS: &str = "id,workspace_id,channel_id,title,lang,body,user_id,at,lines";

/// The poster's name now (the table keeps only the id).
fn name_of(c: &Connection, id: &str) -> String {
    c.query_row("SELECT name FROM users WHERE id=?1", [id], |r| r.get(0)).optional().ok().flatten().unwrap_or_default()
}

/// Keep a snippet in a channel the user can post in.
pub async fn create(State(st): S, AuthUser(u): AuthUser, Json(b): Json<Value>) -> ApiResult<Snippet> {
    let text = |k: &str| b.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let cid = text("channel_id");
    let sc = channel_for(&st, &cid, &u)?;
    if sc.archived {
        return Err(ApiError::bad("This channel is archived."));
    }
    let body = text("body");
    if body.trim().is_empty() {
        return Err(ApiError::bad("The snippet is empty."));
    }
    if body.len() > MAX_BODY {
        return Err(ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "Snippets can be up to 256 KB."));
    }
    if too_fast(&st, &u.id) {
        return Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, "You're sending very fast. Wait a minute and try again."));
    }
    let s = Snippet {
        id: new_id(),
        workspace_id: sc.wid,
        channel_id: cid,
        title: clean_title(&text("title")),
        lang: clean_lang(&text("lang")),
        lines: body.lines().count() as i64,
        body,
        user_id: u.id.clone(),
        user_name: u.name.clone(),
        at: now(),
    };
    st.conn().execute(
        &format!("INSERT INTO snippets({COLS}) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)"),
        params![s.id, s.workspace_id, s.channel_id, s.title, s.lang, s.body, s.user_id, s.at, s.lines],
    )?;
    Ok(Json(s))
}

/// A snippet of a channel the user can read; "not found" for anything else.
pub async fn get_one(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>) -> ApiResult<Snippet> {
    let mut s = st.conn().query_row(&format!("SELECT {COLS} FROM snippets WHERE id=?1"), [&id], row).optional()?.ok_or_else(ApiError::not_found)?;
    channel_for(&st, &s.channel_id, &u).map_err(|_| ApiError::not_found())?;
    s.user_name = name_of(&st.conn(), &s.user_id);
    Ok(Json(s))
}

/// The message card for a snippet the poster made in this channel.
pub fn card(c: &Connection, cid: &str, me: &str, id: String) -> Result<ChatCard, ApiError> {
    let (title, lang, lines): (String, String, i64) = c
        .query_row("SELECT title,lang,lines FROM snippets WHERE id=?1 AND channel_id=?2 AND user_id=?3", params![id, cid, me], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()?
        .ok_or_else(|| ApiError::bad("Create the snippet again."))?;
    Ok(ChatCard { kind: "snippet".into(), id, name: title, method: String::new(), mime: lang, size: lines })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_and_languages_are_cleaned() {
        assert_eq!(clean_title("  \n\t "), "snippet");
        assert_eq!(clean_title(" a\u{0}b\nc "), "abc");
        assert_eq!(clean_title(&"x".repeat(300)).chars().count(), 200);
        assert_eq!(clean_lang(" C++ "), "c++");
        assert_eq!(clean_lang("Type Script!"), "typescript");
        assert_eq!(clean_lang("..."), "text");
        assert_eq!(clean_lang(&"a".repeat(40)).len(), 20);
    }

    #[test]
    fn a_snippet_card_needs_your_own_snippet_in_the_channel_and_goes_with_the_channel() {
        let c = crate::db::open(":memory:").unwrap();
        c.execute_batch(
            "INSERT INTO users(id,name,email,pw_hash,created_at) VALUES('a','Ann','a@x.test','!',1),('b','Bo','b@x.test','!',1);
             INSERT INTO workspaces(id,name,created_at) VALUES('w','W',1);
             INSERT INTO chat_channels(id,workspace_id,name,created_by,created_at) VALUES('g','w','general','a',1),('h','w','other','a',1);
             INSERT INTO snippets(id,workspace_id,channel_id,user_id,title,lang,body,at,lines) VALUES('s','w','g','a','T','json','{}',1,1);",
        )
        .unwrap();
        let k = card(&c, "g", "a", "s".into()).ok().unwrap();
        assert_eq!((k.kind.as_str(), k.name.as_str(), k.mime.as_str(), k.size), ("snippet", "T", "json", 1));
        assert!(card(&c, "g", "b", "s".into()).is_err());
        assert!(card(&c, "h", "a", "s".into()).is_err());
        c.execute("DELETE FROM chat_channels WHERE id='g'", []).unwrap();
        assert_eq!(c.query_row::<i64, _, _>("SELECT COUNT(*) FROM snippets", [], |r| r.get(0)).unwrap(), 0);
    }
}
