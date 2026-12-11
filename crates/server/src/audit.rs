//! The admin audit log: sign-ins, accounts, teams, roles, invites, tokens and server
//! settings. Handlers hand an entry to one background writer (never waiting on the database
//! lock), which turns ids into names and keeps the newest 20,000 entries.
use crate::api::{ApiError, ApiResult, AuthUser, S};
use crate::db::now;
use crate::AppState;
use apiferry_core::User;
use axum::extract::{Query, State};
use axum::Json;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedReceiver;

const KEEP: i64 = 20_000;

pub struct Entry {
    pub actor: String,
    pub ip: String,
    pub action: &'static str,
    /// Plain text, where `user:ID`, `team:ID` and `ws:ID` words become names.
    pub target: String,
    pub at: i64,
}

pub fn label(u: &User) -> String {
    format!("{} <{}>", u.name, u.email)
}

impl AppState {
    /// Record something an admin may want to look back on.
    pub fn audit(&self, who: &User, action: &'static str, target: impl Into<String>) {
        self.audit_as(label(who), "", action, target);
    }

    pub fn audit_as(&self, actor: impl Into<String>, ip: &str, action: &'static str, target: impl Into<String>) {
        if let Some(tx) = &self.audit_tx {
            let _ = tx.send(Entry { actor: actor.into(), ip: ip.to_string(), action, target: target.into(), at: now() });
        }
    }
}

fn name_of(c: &Connection, word: &str) -> Option<String> {
    let (kind, id) = word.split_once(':')?;
    let q = match kind {
        "user" => "SELECT name || ' <' || email || '>' FROM users WHERE id=?1",
        "team" => "SELECT name FROM teams WHERE id=?1",
        "ws" => "SELECT name FROM workspaces WHERE id=?1",
        _ => return None,
    };
    c.query_row(q, [id], |r| r.get::<_, String>(0)).optional().ok().flatten().map(|n| format!("\"{n}\""))
}

fn resolve(c: &Connection, text: &str) -> String {
    text.split(' ').map(|w| name_of(c, w).unwrap_or_else(|| w.to_string())).collect::<Vec<_>>().join(" ")
}

pub async fn writer(st: Arc<AppState>, mut rx: UnboundedReceiver<Entry>) {
    let mut n = 0u32;
    while let Some(e) = rx.recv().await {
        let c = st.conn();
        let target = resolve(&c, &e.target);
        let _ = c.execute("INSERT INTO audit(at,actor,ip,action,target) VALUES(?1,?2,?3,?4,?5)", params![e.at, e.actor, e.ip, e.action, target]);
        n += 1;
        if n % 100 == 1 {
            let _ = c.execute("DELETE FROM audit WHERE id <= (SELECT MAX(id) FROM audit) - ?1", [KEEP]);
        }
    }
}

#[derive(Serialize)]
pub struct Row {
    id: i64,
    at: i64,
    actor: String,
    ip: String,
    action: String,
    target: String,
}

#[derive(Deserialize)]
pub struct Q {
    before: Option<i64>,
    q: Option<String>,
    action: Option<String>,
}

/// Admins only: newest first, 100 at a time, optionally filtered.
pub async fn list(State(st): S, AuthUser(u): AuthUser, Query(q): Query<Q>) -> ApiResult<Vec<Row>> {
    if !u.is_admin {
        return Err(ApiError::forbidden());
    }
    let like = format!("%{}%", q.q.unwrap_or_default().trim().replace('%', "\\%").replace('_', "\\_"));
    let act = q.action.unwrap_or_default();
    let c = st.conn();
    let mut s = c.prepare(
        "SELECT id,at,actor,ip,action,target FROM audit WHERE id < ?1 AND (?2 = '' OR action = ?2)
         AND (actor LIKE ?3 ESCAPE '\\' OR target LIKE ?3 ESCAPE '\\' OR ip LIKE ?3 ESCAPE '\\') ORDER BY id DESC LIMIT 100",
    )?;
    let rows = s
        .query_map(params![q.before.unwrap_or(i64::MAX), act, like], |r| {
            Ok(Row { id: r.get(0)?, at: r.get(1)?, actor: r.get(2)?, ip: r.get(3)?, action: r.get(4)?, target: r.get(5)? })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Json(rows))
}
