//! Comments on requests, folders and collections. Anyone who can open the workspace can
//! comment (viewers too, as in Postman); you edit and delete your own, workspace admins any.
use crate::api::{role, ApiError, ApiResult, AuthUser, S};
use crate::db::{self, now};
use apiferry_core::*;
use axum::extract::{Path, State};
use axum::Json;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;

const MAX_BODY: usize = 5000;

/// The workspace a request, folder or collection belongs to.
fn workspace_of(c: &Connection, doc: &str) -> Result<String, ApiError> {
    if let Some(col) = db::get_collection(c, doc)? {
        return Ok(col.workspace_id);
    }
    let it = db::get_item(c, doc)?.ok_or_else(ApiError::not_found)?;
    Ok(db::get_collection(c, &it.collection_id)?.ok_or_else(ApiError::not_found)?.workspace_id)
}

fn row(r: &rusqlite::Row) -> rusqlite::Result<Comment> {
    Ok(Comment { id: r.get(0)?, doc_id: r.get(1)?, user_id: r.get(2)?, user_name: r.get(3)?, body: r.get(4)?, at: r.get(5)?, edited_at: r.get(6)? })
}

fn count(c: &Connection, doc: &str) -> rusqlite::Result<i64> {
    c.query_row("SELECT COUNT(*) FROM comments WHERE doc_id=?1", [doc], |r| r.get(0))
}

fn clean(body: &str) -> Result<String, ApiError> {
    let b = body.trim();
    if b.is_empty() {
        return Err(ApiError::bad("Write something first."));
    }
    if b.chars().count() > MAX_BODY {
        return Err(ApiError::bad(format!("A comment can be up to {MAX_BODY} characters.")));
    }
    Ok(b.to_string())
}

pub async fn list(State(st): S, AuthUser(u): AuthUser, Path(doc): Path<String>) -> ApiResult<Vec<Comment>> {
    let wid = workspace_of(&st.conn(), &doc)?;
    role(&st, &wid, &u)?;
    let c = st.conn();
    let mut q = c.prepare("SELECT id,doc_id,user_id,user_name,body,at,edited_at FROM comments WHERE doc_id=?1 ORDER BY id")?;
    let v = q.query_map([&doc], row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Json(v))
}

/// How many comments each document in the workspace has (for the buttons' counts).
pub async fn counts(State(st): S, AuthUser(u): AuthUser, Path(wid): Path<String>) -> ApiResult<HashMap<String, i64>> {
    role(&st, &wid, &u)?;
    let c = st.conn();
    let mut q = c.prepare("SELECT doc_id, COUNT(*) FROM comments WHERE workspace_id=?1 GROUP BY doc_id")?;
    let m = q.query_map([&wid], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?.collect::<rusqlite::Result<HashMap<_, _>>>()?;
    Ok(Json(m))
}

#[derive(Deserialize)]
pub struct Body {
    body: String,
}

pub async fn add(State(st): S, AuthUser(u): AuthUser, Path(doc): Path<String>, Json(b): Json<Body>) -> ApiResult<Comment> {
    let body = clean(&b.body)?;
    let wid = workspace_of(&st.conn(), &doc)?;
    role(&st, &wid, &u)?;
    let (cm, n) = {
        let c = st.conn();
        let t = now();
        c.execute("INSERT INTO comments(workspace_id,doc_id,user_id,user_name,body,at) VALUES(?1,?2,?3,?4,?5,?6)", params![wid, doc, u.id, u.name, body, t])?;
        let cm = Comment { id: c.last_insert_rowid(), doc_id: doc.clone(), user_id: u.id.clone(), user_name: u.name.clone(), body, at: t, edited_at: 0 };
        (cm, count(&c, &doc)?)
    };
    st.emit(Event::CommentsChanged { workspace_id: wid, doc_id: doc, count: n });
    Ok(Json(cm))
}

fn owner(c: &Connection, id: i64) -> Result<(String, String, String), ApiError> {
    c.query_row("SELECT workspace_id,doc_id,user_id FROM comments WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()?
        .ok_or_else(ApiError::not_found)
}

pub async fn edit(State(st): S, AuthUser(u): AuthUser, Path(id): Path<i64>, Json(b): Json<Body>) -> ApiResult<Value> {
    let body = clean(&b.body)?;
    let (wid, doc, by) = owner(&st.conn(), id)?;
    role(&st, &wid, &u)?;
    if by != u.id {
        return Err(ApiError::forbidden());
    }
    let n = {
        let c = st.conn();
        c.execute("UPDATE comments SET body=?2, edited_at=?3 WHERE id=?1", params![id, body, now()])?;
        count(&c, &doc)?
    };
    st.emit(Event::CommentsChanged { workspace_id: wid, doc_id: doc, count: n });
    Ok(Json(json!({ "ok": true })))
}

pub async fn delete(State(st): S, AuthUser(u): AuthUser, Path(id): Path<i64>) -> ApiResult<Value> {
    let (wid, doc, by) = owner(&st.conn(), id)?;
    let r = role(&st, &wid, &u)?;
    if by != u.id && !r.can_manage() {
        return Err(ApiError::forbidden());
    }
    let n = {
        let c = st.conn();
        c.execute("DELETE FROM comments WHERE id=?1", [id])?;
        count(&c, &doc)?
    };
    st.emit(Event::CommentsChanged { workspace_id: wid, doc_id: doc, count: n });
    Ok(Json(json!({ "ok": true })))
}
