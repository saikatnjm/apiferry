//! Monitors: a collection run on a schedule by the server (every 5 minutes to daily), with an
//! environment, keeping the last result. One monitor per collection; one small table.
use crate::api::{need_edit, role, ApiError, ApiResult, AuthUser};
use crate::{db, runner, AppState};
use apiferry_core::import::{ImportedCollection, ImportedItem};
use apiferry_core::*;
use axum::extract::{Path, State};
use axum::Json;
use rusqlite::OptionalExtension;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

type S = State<Arc<AppState>>;

/// The intervals offered, in minutes.
const EVERY: [i64; 6] = [5, 15, 30, 60, 360, 1440];

/// A stored collection as the runner reads it.
pub fn tree(col: &Collection, items: &[Item]) -> ImportedCollection {
    fn kids(parent: Option<&String>, items: &[Item]) -> Vec<ImportedItem> {
        let mut list: Vec<&Item> = items.iter().filter(|i| i.parent_id.as_ref() == parent).collect();
        list.sort_by(|a, b| a.sort.partial_cmp(&b.sort).unwrap_or(std::cmp::Ordering::Equal));
        list.into_iter().map(|i| ImportedItem { name: i.name.clone(), data: i.data.clone(), children: kids(Some(&i.id), items) }).collect()
    }
    ImportedCollection {
        name: col.name.clone(),
        description: col.description.clone(),
        auth: col.auth.clone(),
        variables: col.variables.clone(),
        items: kids(None, items),
        pre_request_script: col.pre_request_script.clone(),
        test_script: col.test_script.clone(),
    }
}

/// Run one collection now with an environment; the runner's report.
async fn run_now(st: &Arc<AppState>, collection_id: &str, environment_id: &str) -> Result<Value, String> {
    let (col, items, env, packages) = {
        let c = st.conn();
        let col = db::get_collection(&c, collection_id).map_err(|e| e.to_string())?.ok_or("The collection was deleted")?;
        let items = db::collection_items(&c, collection_id).map_err(|e| e.to_string())?;
        let env = if environment_id.is_empty() { None } else { db::get_env(&c, environment_id).map_err(|e| e.to_string())? };
        let mut q = c.prepare("SELECT name, code FROM packages WHERE workspace_id=?").map_err(|e| e.to_string())?;
        let packages = q.query_map([col.workspace_id.clone()], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(|e| e.to_string())?.flatten().collect();
        (col, items, env, packages)
    };
    let steps = runner::steps(&tree(&col, &items), None)?;
    let scopes = runner::Scopes { collection: runner::kv_map(&col.variables), environment: env.map(|e| runner::kv_map(&e.variables)).unwrap_or_default(), ..Default::default() };
    let o = runner::Options { iterations: 1, packages, ..Default::default() };
    Ok(runner::run(&steps, scopes, &o, |_| {}).await)
}

fn store(st: &AppState, collection_id: &str, report: &Value) {
    let mut r = report.clone();
    // the text the app shows (the command line's output)
    r["text"] = json!(match report["error"].as_str() {
        Some(e) => e.to_string(),
        None => report["results"].as_array().into_iter().flatten().map(runner::result_text).collect::<Vec<_>>().join("\n") + "\n" + &runner::summary(report),
    });
    if let Some(t) = r["text"].as_str().filter(|t| t.len() > 128 * 1024) {
        let cut: String = t.chars().take(128 * 1024).collect();
        r["text"] = json!(cut + "\n…");
    }
    // keep the stored report small: every request's line, but bodies are never kept
    let text = r.to_string();
    if text.len() > 256 * 1024 {
        r["results"] = json!(r["results"].as_array().map(|a| a.iter().filter(|x| x.get("error").is_some() || x["tests"].as_array().is_some_and(|t| t.iter().any(|t| t["passed"] == false))).take(200).cloned().collect::<Vec<_>>()).unwrap_or_default());
        r["notes"] = json!(["Only the failures are kept: the report was large."]);
    }
    let _ = st.conn().execute(
        "UPDATE monitors SET last_run=?1, last_ok=?2, last_report=?3 WHERE collection_id=?4",
        rusqlite::params![db::now(), report["ok"].as_bool().unwrap_or(false) as i64, r.to_string(), collection_id],
    );
}

/// Wakes the scheduler when a monitor is set, so it can sleep until the next one is due.
static WAKE: tokio::sync::Notify = tokio::sync::Notify::const_new();

/// Runs monitors when they are due. It sleeps until the next one (no wakeups at all while
/// there are none) and at most an hour at a time, so a changed clock is noticed.
pub async fn scheduler(st: Arc<AppState>) {
    loop {
        let due: Vec<(String, String, i64)> = {
            let c = st.conn();
            let rows = match c.prepare("SELECT collection_id, environment_id, every_min FROM monitors WHERE enabled=1 AND next_run<=?") {
                Ok(mut q) => q.query_map([db::now()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map(|x| x.flatten().collect()).unwrap_or_default(),
                Err(_) => vec![],
            };
            rows
        };
        for (cid, eid, every) in due {
            let _ = st.conn().execute("UPDATE monitors SET next_run=?1 WHERE collection_id=?2", rusqlite::params![db::now() + every * 60, cid]);
            let report = run_now(&st, &cid, &eid).await.unwrap_or_else(|e| json!({ "ok": false, "error": e }));
            store(&st, &cid, &report);
        }
        let next: Option<i64> = st.conn().query_row("SELECT MIN(next_run) FROM monitors WHERE enabled=1", [], |r| r.get(0)).unwrap_or(None);
        let wait = match next {
            Some(t) => (t - db::now()).clamp(1, 3600) as u64,
            None => 24 * 3600,
        };
        tokio::select! {
            _ = tokio::time::sleep(std::time::Duration::from_secs(wait)) => {}
            _ = WAKE.notified() => {}
        }
    }
}

fn row(r: &rusqlite::Row) -> rusqlite::Result<Value> {
    let report: String = r.get(7)?;
    Ok(json!({
        "collection_id": r.get::<_, String>(0)?, "environment_id": r.get::<_, String>(1)?, "every_min": r.get::<_, i64>(2)?,
        "enabled": r.get::<_, i64>(3)? == 1, "next_run": r.get::<_, i64>(4)?, "last_run": r.get::<_, i64>(5)?, "last_ok": r.get::<_, i64>(6)? == 1,
        "report": serde_json::from_str::<Value>(&report).unwrap_or(Value::Null), "created_by": r.get::<_, String>(8)?,
    }))
}

const COLS: &str = "collection_id, environment_id, every_min, enabled, next_run, last_run, last_ok, last_report, created_by";

fn workspace_of(st: &AppState, collection_id: &str) -> Result<String, ApiError> {
    db::get_collection(&st.conn(), collection_id)?.map(|c| c.workspace_id).ok_or_else(ApiError::not_found)
}

/// GET /api/collections/{cid}/monitor
pub async fn get(State(st): S, AuthUser(u): AuthUser, Path(cid): Path<String>) -> ApiResult<Value> {
    role(&st, &workspace_of(&st, &cid)?, &u)?;
    let v = st.conn().query_row(&format!("SELECT {COLS} FROM monitors WHERE collection_id=?"), [cid], row).optional()?;
    Ok(Json(v.unwrap_or(Value::Null)))
}

#[derive(Deserialize)]
pub struct Set {
    #[serde(default)]
    environment_id: String,
    every_min: i64,
    enabled: bool,
}

/// PUT /api/collections/{cid}/monitor
pub async fn put(State(st): S, AuthUser(u): AuthUser, Path(cid): Path<String>, Json(b): Json<Set>) -> ApiResult<Value> {
    let wid = workspace_of(&st, &cid)?;
    need_edit(&st, &wid, &u)?;
    if !EVERY.contains(&b.every_min) {
        return Err(ApiError::bad("Run every 5, 15 or 30 minutes, hourly, every 6 hours or daily"));
    }
    if !b.environment_id.is_empty() && db::get_env(&st.conn(), &b.environment_id)?.is_none_or(|e| e.workspace_id != wid) {
        return Err(ApiError::bad("That environment isn't in this workspace"));
    }
    st.conn().execute(
        "INSERT INTO monitors(collection_id, workspace_id, environment_id, every_min, enabled, next_run, created_by) VALUES(?1,?2,?3,?4,?5,?6,?7)
         ON CONFLICT(collection_id) DO UPDATE SET environment_id=excluded.environment_id, every_min=excluded.every_min, enabled=excluded.enabled, next_run=excluded.next_run",
        rusqlite::params![cid, wid, b.environment_id, b.every_min, b.enabled as i64, db::now() + b.every_min * 60, u.name],
    )?;
    st.audit(&u, "monitor.set", format!("collection:{cid} every {} min{}", b.every_min, if b.enabled { "" } else { ", paused" }));
    WAKE.notify_one();
    get(State(st), AuthUser(u), Path(cid)).await
}

/// DELETE /api/collections/{cid}/monitor
pub async fn delete(State(st): S, AuthUser(u): AuthUser, Path(cid): Path<String>) -> ApiResult<Value> {
    need_edit(&st, &workspace_of(&st, &cid)?, &u)?;
    st.conn().execute("DELETE FROM monitors WHERE collection_id=?", [cid])?;
    Ok(Json(json!({ "ok": true })))
}

/// POST /api/collections/{cid}/monitor/run: run now (the monitor's environment), keep the result.
pub async fn run(State(st): S, AuthUser(u): AuthUser, Path(cid): Path<String>) -> ApiResult<Value> {
    need_edit(&st, &workspace_of(&st, &cid)?, &u)?;
    let eid: String = st.conn().query_row("SELECT environment_id FROM monitors WHERE collection_id=?", [cid.clone()], |r| r.get(0)).optional()?.ok_or_else(|| ApiError::bad("Set up the monitor first"))?;
    let report = run_now(&st, &cid, &eid).await.map_err(ApiError::bad)?;
    store(&st, &cid, &report);
    get(State(st), AuthUser(u), Path(cid)).await
}
