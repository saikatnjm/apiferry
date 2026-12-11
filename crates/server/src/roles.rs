//! Roles per collection: one person gets Editor or Viewer on one collection, over their
//! workspace role. Workspace admins set them; admins and owners can always edit.
use crate::api::{role, ApiError, ApiResult, AuthUser, S};
use crate::db;
use apiferry_core::*;
use axum::extract::{Path, State};
use axum::Json;
use rusqlite::params;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;

/// Everyone with a role of their own on this collection.
pub async fn list(State(st): S, AuthUser(u): AuthUser, Path(cid): Path<String>) -> ApiResult<Value> {
    let col = db::get_collection(&st.conn(), &cid)?.ok_or_else(ApiError::not_found)?;
    role(&st, &col.workspace_id, &u)?;
    let c = st.conn();
    let mut q = c.prepare("SELECT r.user_id, u.name, u.email, r.role FROM collection_roles r JOIN users u ON u.id=r.user_id WHERE r.collection_id=?1 ORDER BY u.name")?;
    let rows: Vec<Value> = q
        .query_map([&cid], |r| Ok(json!({ "user_id": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?, "email": r.get::<_, String>(2)?, "role": r.get::<_, String>(3)? })))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Json(json!(rows)))
}

#[derive(Deserialize)]
pub struct SetRole {
    /// "editor", "viewer", or null to go back to the workspace role.
    role: Option<String>,
}

pub async fn set(State(st): S, AuthUser(u): AuthUser, Path((cid, uid)): Path<(String, String)>, Json(b): Json<SetRole>) -> ApiResult<Value> {
    let col = db::get_collection(&st.conn(), &cid)?.ok_or_else(ApiError::not_found)?;
    if !role(&st, &col.workspace_id, &u)?.can_manage() {
        return Err(ApiError::new(axum::http::StatusCode::FORBIDDEN, "Only workspace admins can set roles on a collection."));
    }
    let r = b.role.filter(|r| !r.is_empty());
    if r.as_deref().is_some_and(|r| r != "editor" && r != "viewer") {
        return Err(ApiError::bad("A collection role is Editor or Viewer."));
    }
    {
        let c = st.conn();
        if db::role_in(&c, &col.workspace_id, &uid)?.is_none() {
            return Err(ApiError::bad("That person isn't in this workspace."));
        }
        match &r {
            Some(r) => c.execute(
                "INSERT INTO collection_roles(collection_id,user_id,role) VALUES(?1,?2,?3) ON CONFLICT(collection_id,user_id) DO UPDATE SET role=?3",
                params![cid, uid, r],
            )?,
            None => c.execute("DELETE FROM collection_roles WHERE collection_id=?1 AND user_id=?2", params![cid, uid])?,
        };
    }
    st.audit(&u, "collection.role", format!("user:{uid} {} on \"{}\" in ws:{}", r.as_deref().map(|r| format!("is {r}")).unwrap_or("uses the workspace role".into()), col.name, col.workspace_id));
    st.emit(Event::CollectionRolesChanged { workspace_id: col.workspace_id, user_id: uid });
    Ok(Json(json!({ "ok": true })))
}

/// The caller's own collection roles in a workspace (the app greys out what they can't change).
pub async fn mine(State(st): S, AuthUser(u): AuthUser, Path(wid): Path<String>) -> ApiResult<HashMap<String, String>> {
    role(&st, &wid, &u)?;
    let c = st.conn();
    let mut q = c.prepare("SELECT r.collection_id, r.role FROM collection_roles r JOIN collections k ON k.id=r.collection_id WHERE k.workspace_id=?1 AND r.user_id=?2")?;
    let m = q.query_map([&wid, &u.id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<HashMap<_, _>>>()?;
    Ok(Json(m))
}
