//! Back up personal workspaces to a Git folder (Settings → Data). Off by default.
//!
//! Each personal workspace gets a folder with one pretty JSON file per collection (Postman v2.1,
//! so **Import** restores it) and one per environment. A change is committed about 20 seconds
//! after editing stops, and pushed when a remote is set. Secrets are left out unless the person
//! opts in. It uses the `git` already on the computer (no Git library in the app), and all file
//! writing and git calls run on a background thread, so the app never waits for it.
use apiferry_core::import::postman::{export_collection, export_environment};
use apiferry_core::{Auth, Body, Collection, Environment, Item, ItemData, KV};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;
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

/// Is `git` installed? (asked once)
pub fn git_found() -> bool {
    static FOUND: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FOUND.get_or_init(|| git(Path::new("."), &["--version"]).is_ok())
}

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

/// The files of one workspace: (path inside the backup folder, contents).
pub fn files(workspace: &str, cols: &[Collection], items: &[Item], envs: &[Environment], secrets: bool) -> Vec<(PathBuf, String)> {
    let dir = PathBuf::from(name_part(workspace));
    let mut out = Vec::new();
    let mut taken = std::collections::HashSet::new();
    let mut unique = |sub: &str, name: &str, ext: &str| {
        let base = name_part(name);
        let mut n = 1;
        loop {
            let file = if n == 1 {
                format!("{base}.{ext}")
            } else {
                format!("{base}-{n}.{ext}")
            };
            let p = dir.join(sub).join(file);
            if taken.insert(p.clone()) {
                return p;
            }
            n += 1;
        }
    };
    let mut sorted: Vec<&Collection> = cols.iter().collect();
    sorted.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.id.cmp(&b.id)));
    for c in sorted {
        let mut c = c.clone();
        let mut its: Vec<Item> = items.iter().filter(|i| i.collection_id == c.id).cloned().collect();
        if !secrets {
            strip_collection(&mut c, &mut its);
        }
        let v = export_collection(&c, &its);
        let p = unique("collections", &c.name, "postman_collection.json");
        out.push((p, pretty(&v)));
    }
    let mut sorted: Vec<&Environment> = envs.iter().collect();
    sorted.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.id.cmp(&b.id)));
    for e in sorted {
        let mut e = e.clone();
        if !secrets {
            for kv in &mut e.variables {
                if kv.secret || secret_name(&kv.key) {
                    blank(&mut kv.value);
                }
            }
        }
        let p = unique("environments", &e.name, "postman_environment.json");
        out.push((p, pretty(&export_environment(&e))));
    }
    out
}

fn pretty(v: &serde_json::Value) -> String {
    serde_json::to_string_pretty(v).unwrap_or_default() + "\n"
}

/// A readable file or folder name: letters, digits, spaces, - and _ kept.
fn name_part(s: &str) -> String {
    let t: String = s
        .trim()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .take(80)
        .collect();
    let t = t.trim().to_string();
    if t.is_empty() {
        "untitled".into()
    } else {
        t
    }
}

/// Names that usually hold a secret.
fn secret_name(key: &str) -> bool {
    let k = key.to_ascii_lowercase().replace(['-', '_', ' '], "");
    [
        "token",
        "secret",
        "password",
        "passwd",
        "pwd",
        "apikey",
        "authorization",
        "cookie",
        "session",
        "privatekey",
        "credential",
    ]
    .iter()
    .any(|w| k.contains(w))
}

/// Empty a secret value, but keep `{{variable}}` references (they hold no secret themselves).
fn blank(v: &mut String) {
    if !v.contains("{{") {
        v.clear();
    }
}

fn strip_kvs(kvs: &mut [KV]) {
    for kv in kvs {
        if kv.secret || secret_name(&kv.key) {
            blank(&mut kv.value);
        }
    }
}

fn strip_auth(a: &mut Auth) {
    match a {
        Auth::Bearer { token } => blank(token),
        Auth::Basic { password, .. } | Auth::Digest { password, .. } => blank(password),
        Auth::ApiKey { value, .. } => blank(value),
        Auth::OAuth2 {
            client_secret,
            password,
            access_token,
            ..
        } => {
            blank(client_secret);
            blank(password);
            blank(access_token);
        }
        Auth::AwsV4 {
            secret_key, session_token, ..
        } => {
            blank(secret_key);
            blank(session_token);
        }
        Auth::Other { raw, .. } => *raw = serde_json::Value::Null,
        Auth::Inherit | Auth::None => {}
    }
}

fn strip_collection(c: &mut Collection, items: &mut [Item]) {
    strip_auth(&mut c.auth);
    strip_kvs(&mut c.variables);
    for it in items {
        match &mut it.data {
            ItemData::Folder(f) => strip_auth(&mut f.auth),
            ItemData::Request(r) => {
                strip_auth(&mut r.auth);
                strip_kvs(&mut r.headers);
                strip_kvs(&mut r.params);
                if let Body::UrlEncoded { fields } = &mut r.body {
                    strip_kvs(fields);
                }
            }
        }
    }
}

/// Write the files, commit, push. Runs on a background thread.
fn run(cfg: &GitBackup, workspace: &str, files: &[(PathBuf, String)]) -> Result<String, String> {
    if !git_found() {
        return Err("Git isn't installed on this computer.".into());
    }
    let root = PathBuf::from(shellexpand(cfg.folder.trim()));
    std::fs::create_dir_all(&root).map_err(|e| format!("can't create {}: {e}", root.display()))?;
    if git(&root, &["rev-parse", "--git-dir"]).is_err() {
        git(&root, &["init", "-q"])?;
    }
    // write what changed, and remove files of collections or environments that are gone
    let dir = root.join(name_part(workspace));
    let wanted: std::collections::HashSet<PathBuf> = files.iter().map(|(p, _)| root.join(p)).collect();
    for sub in ["collections", "environments"] {
        if let Ok(rd) = std::fs::read_dir(dir.join(sub)) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().is_some_and(|x| x == "json") && !wanted.contains(&p) {
                    let _ = std::fs::remove_file(&p);
                }
            }
        }
    }
    for (rel, text) in files {
        let p = root.join(rel);
        if std::fs::read_to_string(&p).ok().as_deref() == Some(text.as_str()) {
            continue;
        }
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(&p, text).map_err(|e| format!("can't write {}: {e}", p.display()))?;
    }
    let ws_dir = name_part(workspace);
    git(&root, &["add", "-A", "--", &ws_dir])?;
    let changed = git(&root, &["diff", "--cached", "--name-only", "--", &ws_dir])?;
    if !changed.trim().is_empty() {
        let mut names: Vec<String> = changed
            .lines()
            .filter_map(|l| Path::new(l).file_name()?.to_str()?.split('.').next().map(str::to_string))
            .collect();
        names.dedup();
        let more = names.len().saturating_sub(3);
        names.truncate(3);
        let mut msg = format!("{workspace}: {}", names.join(", "));
        if more > 0 {
            msg += &format!(" and {more} more");
        }
        // an identity only if the person has none set up, so their own name is used when it is
        let who = git(&root, &["config", "user.email"]).map(|s| !s.trim().is_empty()).unwrap_or(false);
        let mut args: Vec<&str> = Vec::new();
        if !who {
            args.extend(["-c", "user.name=Apiferry backup", "-c", "user.email=backup@apiferry.invalid"]);
        }
        args.extend(["commit", "-q", "-m", &msg]);
        git(&root, &args)?;
    }
    let remote = cfg.remote.trim();
    if remote.is_empty() {
        return Ok("Backed up".into());
    }
    match git(&root, &["remote", "get-url", "origin"]) {
        Ok(u) if u.trim() == remote => {}
        Ok(_) => drop(git(&root, &["remote", "set-url", "origin", remote])?),
        Err(_) => drop(git(&root, &["remote", "add", "origin", remote])?),
    }
    match git(&root, &["push", "-q", "-u", "origin", "HEAD"]) {
        Ok(_) => Ok("Backed up and pushed".into()),
        Err(e) => Ok(format!("Backed up, but the push failed: {e}")),
    }
}

/// `~/x` → home folder.
fn shellexpand(p: &str) -> String {
    match (
        p.strip_prefix("~/"),
        std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }),
    ) {
        (Some(rest), Some(home)) => Path::new(&home).join(rest).to_string_lossy().into_owned(),
        _ => p.to_string(),
    }
}

/// Run git in `dir`, never waiting for a password or a host-key question.
fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let mut c = Command::new("git");
    c.arg("-C").arg(dir).args(args);
    c.env("GIT_TERMINAL_PROMPT", "0").env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // no console window
    }
    let out = c.output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        Err(err
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("git failed")
            .trim()
            .to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use apiferry_core::RequestData;

    fn col() -> (Collection, Vec<Item>, Environment) {
        let c = Collection {
            id: "c1".into(),
            workspace_id: "w".into(),
            name: "Shop / API".into(),
            description: String::new(),
            auth: Auth::Bearer { token: "{{TOKEN}}".into() },
            variables: vec![KV::new("base", "http://h.test"), KV::new("api_key", "k-123")],
            pre_request_script: String::new(),
            test_script: String::new(),
            rev: 1,
            updated_by: String::new(),
            updated_at: 0,
        };
        let item = Item {
            id: "i1".into(),
            collection_id: "c1".into(),
            parent_id: None,
            name: "Login".into(),
            sort: 1.0,
            data: ItemData::Request(RequestData {
                url: "{{base}}/login".into(),
                headers: vec![KV::new("Authorization", "Bearer abc.def"), KV::new("Accept", "json")],
                auth: Auth::Basic {
                    username: "me".into(),
                    password: "hunter2".into(),
                },
                ..Default::default()
            }),
            rev: 1,
            updated_by: String::new(),
            updated_at: 0,
        };
        let e = Environment {
            id: "e1".into(),
            workspace_id: "w".into(),
            name: "Dev".into(),
            variables: vec![KV::new("TOKEN", "eyJ.secret"), KV::new("host", "dev.test")],
            rev: 1,
            updated_by: String::new(),
            updated_at: 0,
        };
        (c, vec![item], e)
    }

    #[test]
    fn secrets_are_left_out_unless_asked() {
        let (c, items, e) = col();
        let f = files("My space", std::slice::from_ref(&c), &items, std::slice::from_ref(&e), false);
        let all: String = f.iter().map(|x| x.1.as_str()).collect();
        for s in ["hunter2", "abc.def", "k-123", "eyJ.secret"] {
            assert!(!all.contains(s), "{s} must not be written");
        }
        for s in ["{{TOKEN}}", "http://h.test", "dev.test", "Accept", "me"] {
            assert!(all.contains(s), "{s} is kept");
        }
        let with = files("My space", &[c], &items, &[e], true);
        let all: String = with.iter().map(|x| x.1.as_str()).collect();
        assert!(all.contains("hunter2") && all.contains("eyJ.secret"));
    }

    #[test]
    fn one_readable_file_each_and_import_restores_it() {
        let (c, items, e) = col();
        let mut c2 = c.clone();
        c2.id = "c2".into(); // same name: gets its own file
        let f = files("My space", &[c, c2], &items, &[e], false);
        let paths: Vec<String> = f.iter().map(|x| x.0.to_string_lossy().replace('\\', "/")).collect();
        assert_eq!(
            paths,
            [
                "My space/collections/Shop _ API.postman_collection.json",
                "My space/collections/Shop _ API-2.postman_collection.json",
                "My space/environments/Dev.postman_environment.json",
            ]
        );
        let back = apiferry_core::import::import_text(&f[0].1, None).expect("imports");
        assert_eq!(back.collections[0].name, "Shop / API");
    }

    #[test]
    fn commits_only_when_something_changed() {
        if !git_found() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("apiferry-gitbackup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cfg = GitBackup {
            on: true,
            folder: dir.to_string_lossy().into(),
            ..Default::default()
        };
        let (c, items, e) = col();
        let f = files("W", std::slice::from_ref(&c), &items, std::slice::from_ref(&e), false);
        run(&cfg, "W", &f).unwrap();
        run(&cfg, "W", &f).unwrap();
        let log = git(&dir, &["rev-list", "--count", "HEAD"]).unwrap();
        assert_eq!(log.trim(), "1", "no empty commits");
        let f2 = files("W", &[c], &items, &[], false); // the environment was deleted
        run(&cfg, "W", &f2).unwrap();
        assert!(!dir.join("W/environments/Dev.postman_environment.json").exists());
        assert_eq!(git(&dir, &["rev-list", "--count", "HEAD"]).unwrap().trim(), "2");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
