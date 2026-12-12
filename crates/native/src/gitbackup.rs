//! Back up personal workspaces to a Git folder (Settings → Data). Off by default.
//!
//! Each personal workspace gets a folder with one pretty JSON file per collection (Postman v2.1,
//! so **Import** restores it) and one per environment. A change is committed about 20 seconds
//! after editing stops, and pushed when a remote is set. Secrets are left out unless the person
//! opts in. It uses the `git` already on the computer (no Git library in the app), and all file
//! writing and git calls run on a background thread, so the app never waits for it.
use apiferry_core::gitbackup as gb;
use apiferry_core::{Collection, Environment, Item};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What the person chose (kept in settings).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct GitBackup {
    pub on: bool,
    /// The folder that is (or becomes) a Git repository.
    pub folder: String,
    /// Optional: push here after each backup (e.g. a private GitHub repository).
    pub remote: String,
    /// Also write tokens, passwords and secret variables. Off: they are left empty.
    pub secrets: bool,
}

/// Quiet time after the last change before a backup.
const QUIET: Duration = Duration::from_secs(20);
/// How often the workspace is looked at for changes.
const LOOK: Duration = Duration::from_secs(3);

/// Runtime state (not saved).
#[derive(Default)]
pub struct Backup {
    /// Fingerprint of what was last backed up, per workspace.
    done: HashMap<String, u64>,
    /// A change seen and not yet backed up: (workspace, fingerprint, when it was seen).
    seen: Option<(String, u64, Instant)>,
    looked: Option<Instant>,
    busy: Arc<AtomicBool>,
    /// The last result, shown under the setting: ("Backed up", or what went wrong; when).
    pub status: Arc<Mutex<(String, i64)>>,
}

impl Backup {
    /// "Backed up and pushed · 2 min ago", or empty before the first backup.
    pub fn status(&self) -> String {
        let (msg, at) = self.status.lock().map(|s| s.clone()).unwrap_or_default();
        if msg.is_empty() {
            return msg;
        }
        format!("{msg} · {}", crate::team::ago(at, crate::team::now_s()))
    }
    pub fn busy(&self) -> bool {
        self.busy.load(Ordering::Relaxed)
    }
}

pub use gb::git_found;

/// Called every frame of the main screen. Cheap: looks at the workspace every few seconds, and
/// starts a backup on a background thread once changes have been quiet for a while. Returns when
/// the app should look again (so the last change is backed up even if nobody touches the app).
pub fn tick(st: &mut crate::state::State) -> Option<Duration> {
    let cfg = st.settings.git_backup.clone();
    if !cfg.on || cfg.folder.trim().is_empty() {
        return None;
    }
    let ws = st.workspace()?.clone();
    if ws.team_id.is_some() {
        return None; // team workspaces live on the team server, with its own history
    }
    if st.collections.is_empty() && st.envs.is_empty() {
        return None; // still loading (never back up an empty view over real files)
    }
    let now = Instant::now();
    let b = &mut st.backup;
    if b.looked.is_none_or(|t| now - t >= LOOK) {
        b.looked = Some(now);
        let fp = fingerprint(&st.collections, &st.items, &st.envs, &cfg);
        if b.done.get(&ws.id) == Some(&fp) {
            b.seen = None;
        } else if b.seen.as_ref().is_none_or(|s| s.0 != ws.id || s.1 != fp) {
            b.seen = Some((ws.id.clone(), fp, now));
        }
    }
    let (id, fp, at) = b.seen.clone()?;
    let wait = QUIET.saturating_sub(now - at);
    if !wait.is_zero() || b.busy() {
        return Some(wait.max(Duration::from_secs(1)));
    }
    b.seen = None;
    b.done.insert(id, fp);
    b.busy.store(true, Ordering::Relaxed);
    let files = files(&ws.name, &st.collections, &st.items, &st.envs, cfg.secrets);
    let (busy, status) = (b.busy.clone(), b.status.clone());
    let name = ws.name.clone();
    std::thread::spawn(move || {
        let msg = match run(&cfg, &name, &files) {
            Ok(m) => m,
            Err(e) => format!("Backup failed: {e}"),
        };
        if let Ok(mut s) = status.lock() {
            *s = (msg, crate::team::now_s());
        }
        busy.store(false, Ordering::Relaxed);
    });
    None
}

fn fingerprint(cols: &[Collection], items: &[Item], envs: &[Environment], cfg: &GitBackup) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    // whole data, as JSON: a few milliseconds for a big workspace, every few seconds at most
    serde_json::to_vec(&(cols, items, envs)).unwrap_or_default().hash(&mut h);
    (cfg.secrets, &cfg.folder).hash(&mut h);
    h.finish()
}

/// The files of one workspace, in a folder named after it.
fn files(workspace: &str, cols: &[Collection], items: &[Item], envs: &[Environment], secrets: bool) -> Vec<(PathBuf, String)> {
    gb::workspace_files(Path::new(&gb::name_part(workspace)), cols, items, envs, secrets)
}

/// Write the files, commit, push (on a background thread). Only this workspace's folder is touched.
fn run(cfg: &GitBackup, workspace: &str, files: &[(PathBuf, String)]) -> Result<String, String> {
    gb::run(&cfg.folder, Path::new(&gb::name_part(workspace)), files, workspace, &cfg.remote)
}
