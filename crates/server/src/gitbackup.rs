//! Team backup to Git (admin, off by default): every team workspace as readable files in a Git
//! folder on the server machine, committed a few seconds after changes stop, optionally pushed
//! to a private repository. Personal workspaces are not included. Secrets are left out unless the
//! admin opts in. Same file layout as the desktop app's personal backup
//! (`apiferry_core::gitbackup`); the `git` already on the server machine does the work.
use crate::api::{need_admin, ApiResult, AuthUser};
use crate::{db, AppState};
use apiferry_core::gitbackup as gb;
use axum::extract::State;
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

type S = State<Arc<AppState>>;

/// Quiet time after the last change before a backup.
const QUIET: Duration = Duration::from_secs(15);

/// What the admin chose (the `git_backup` setting).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Cfg {
    pub on: bool,
    /// A folder on the server machine; it becomes a Git repository.
    pub folder: String,
    /// Optional: push here after each backup (a private repository).
    pub remote: String,
    /// Also write tokens, passwords and secret variables.
    pub secrets: bool,
}

fn cfg(st: &AppState) -> Cfg {
    db::setting(&st.conn(), "git_backup")
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// One backup at a time.
static BUSY: AtomicBool = AtomicBool::new(false);

/// Runs for the life of the server: after changes go quiet, back up (when it is on).
/// Waits for events, so it does nothing while the server is idle.
pub async fn worker(st: Arc<AppState>) {
    let mut rx = st.events.subscribe();
    backup(st.clone()).await; // once at start: catches changes made while it was off
    loop {
        match rx.recv().await {
            Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
            Err(_) => return,
        }
        // wait until QUIET passes with no new event
        loop {
            match tokio::time::timeout(QUIET, rx.recv()).await {
                Ok(Ok(_)) | Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => continue,
                Ok(Err(_)) => return,
                Err(_) => break,
            }
        }
        backup(st.clone()).await;
    }
}

/// Back up now (when it is on); the result goes to the audit log and the admin page.
pub async fn backup(st: Arc<AppState>) {
    let c = cfg(&st);
    if !c.on || c.folder.trim().is_empty() || BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    let s2 = st.clone();
    let res = tokio::task::spawn_blocking(move || run(&s2, &c)).await;
    BUSY.store(false, Ordering::SeqCst);
    let msg = match res {
        Ok(Ok(m)) => m,
        Ok(Err(e)) => format!("Backup failed: {e}"),
        Err(e) => format!("Backup failed: {e}"),
    };
    let _ = db::set_setting(&st.conn(), "git_backup_last", &json!({ "msg": msg, "at": db::now() }).to_string());
    st.audit_as("server", "", "backup.git", msg);
}

/// Team workspaces as files under `<team>/<workspace>/`, then commit and push.
fn run(st: &AppState, c: &Cfg) -> Result<String, String> {
    let spaces: Vec<(String, String, String)> = {
        let conn = st.conn();
        let mut q = conn
            .prepare(
                "SELECT w.id, t.name, w.name FROM workspaces w JOIN teams t ON t.id = w.team_id \
                 ORDER BY t.name COLLATE NOCASE, w.name COLLATE NOCASE, w.id",
            )
            .map_err(|e| e.to_string())?;
        let rows = q
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<_, _>>().map_err(|e| e.to_string())?
    };
    let mut files = Vec::new();
    let mut taken = std::collections::HashSet::new();
    for (id, team, name) in spaces {
        // two workspaces with the same name get their own folders
        let base = Path::new(&gb::name_part(&team)).join(gb::name_part(&name));
        let mut dir = base.clone();
        let mut n = 2;
        while !taken.insert(dir.clone()) {
            dir = PathBuf::from(format!("{}-{n}", base.display()));
            n += 1;
        }
        // one workspace at a time, so the database is never held for long
        let snap = db::snapshot(&st.conn(), &id).map_err(|e| e.to_string())?;
        files.extend(gb::workspace_files(&dir, &snap.collections, &snap.items, &snap.environments, c.secrets));
    }
    gb::run(&c.folder, Path::new(""), &files, "Team backup", &c.remote)
}

/// GET /admin/git-backup: the setting, whether Git is installed, and the last result.
pub async fn get(State(st): S, AuthUser(u): AuthUser) -> ApiResult<Value> {
    need_admin(&u)?;
    let last: Value = db::setting(&st.conn(), "git_backup_last")
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Null);
    Ok(Json(json!({ "config": cfg(&st), "git": gb::git_found(), "last": last })))
}

/// PUT /admin/git-backup: save the setting and back up right away when it is on.
pub async fn put(State(st): S, AuthUser(u): AuthUser, Json(b): Json<Cfg>) -> ApiResult<Value> {
    need_admin(&u)?;
    db::set_setting(&st.conn(), "git_backup", &serde_json::to_string(&b).unwrap_or_default())?;
    st.audit(&u, "backup.settings", format!("team backup to Git {}", if b.on { "on" } else { "off" }));
    if b.on {
        tokio::spawn(backup(st.clone()));
    }
    Ok(Json(json!({ "config": b, "git": gb::git_found() })))
}
