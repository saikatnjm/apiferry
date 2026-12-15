//! App state: the open workspace (kept in sync over WebSocket), open tabs, team updates, UI state.
use crate::api::{self, ls_get, ls_set};
use apiferry_core::resolve::{auth_chain, build_request, effective_auth, Vars};
use apiferry_core::*;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Panel {
    Collections,
    Environments,
    History,
    Activity,
}

/// The right-side panel: a document's Changelog or Comments.
#[derive(Clone, PartialEq, Debug)]
pub struct SidePane {
    /// "changelog" | "comments"
    pub kind: &'static str,
    pub doc_id: String,
}

#[derive(Clone, PartialEq, Debug)]
pub enum TabKind {
    Request,
    Collection(String),
    Environment(String),
    /// Collection Runner: (collection id, folder id)
    Runner(String, Option<String>),
    /// A folder's settings (Overview, Authorization, Scripts).
    Folder(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum RespState {
    Done(SendResponse),
    Failed(String),
}

#[derive(Clone, Copy)]
pub struct Tab {
    pub key: u64,
    pub kind: StoredValue<TabKind>,
    /// Saved item (request tabs) — None for a new unsaved request.
    pub item_id: RwSignal<Option<String>>,
    pub name: RwSignal<String>,
    pub draft: RwSignal<RequestData>,
    pub saved: RwSignal<RequestData>,
    pub rev: RwSignal<i64>,
    /// Someone else saved this request while we have unsaved changes.
    pub conflict: RwSignal<Option<String>>,
    pub response: RwSignal<Option<RespState>>,
    pub sending: RwSignal<bool>,
    pub saving: RwSignal<bool>,
    pub section: RwSignal<&'static str>,
    pub resp_section: RwSignal<&'static str>,
    pub preview: RwSignal<bool>,
    /// The last run of the request's test script (Test Results).
    pub tests: RwSignal<Option<Vec<crate::scripts::TestResult>>>,
    /// pm.visualizer.set output of the last run (the Visualize view).
    pub visual: RwSignal<Option<String>>,
    /// WebSocket requests: the message log and 0 / 1 / 2 = closed / connecting / open.
    pub ws_log: RwSignal<Vec<crate::wsreq::WsMsg>>,
    pub ws_state: RwSignal<crate::wsreq::WsState>,
    /// Runner tabs only.
    pub runner: Option<crate::runner::Runner>,
    /// The response pane shows this saved example, not a live response.
    pub example: RwSignal<Option<String>>,
    /// "Send and Download": save the body as a file when it arrives.
    pub download: RwSignal<bool>,
    /// Bumped on each send and on Cancel: a reply for an older number is dropped.
    pub send_id: RwSignal<u64>,
}

impl Tab {
    pub fn dirty(&self) -> bool {
        self.kind.with_value(|k| *k == TabKind::Request) && self.draft.with(|d| self.saved.with(|s| d != s))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct HistoryEntry {
    pub at: f64,
    pub name: String,
    pub req: RequestData,
    pub status: u16,
}

/// Per-browser preferences. New fields get their default when older saved settings lack them.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub insecure: bool,
    pub timeout_ms: u64,
    /// Save edits by themselves, this long after the last change.
    pub autosave: bool,
    pub autosave_ms: u64,
    /// Team updates: a system notification / a short sound when a teammate posts.
    pub notify: bool,
    pub sound: bool,
    /// Proxy: "" = system proxy, "none" = direct, else a URL. Kept on this device.
    pub proxy: String,
    pub no_proxy: String,
    /// Extra trusted CA certificates (PEM).
    pub ca_pem: String,
    /// Client certificates by host, as in Postman's Settings > Certificates.
    pub certs: Vec<ClientCertEntry>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ClientCertEntry {
    /// host, or host:port
    pub host: String,
    pub cert: String,
    pub key: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            insecure: false,
            timeout_ms: 60_000,
            autosave: false,
            autosave_ms: 2000,
            notify: true,
            sound: true,
            proxy: String::new(),
            no_proxy: String::new(),
            ca_pem: String::new(),
            certs: vec![],
        }
    }
}

impl Settings {
    /// Proxy and certificates for a URL: the client certificate whose host matches.
    pub fn net_for(&self, url: &str) -> NetConfig {
        let (host, port) = match url.split_once("://").map(|x| x.1).unwrap_or(url).split(['/', '?', '#']).next() {
            Some(hp) => {
                let hp = hp.rsplit('@').next().unwrap_or(hp).to_ascii_lowercase();
                match hp.rsplit_once(':') {
                    Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) && !h.is_empty() => (h.to_string(), Some(p.to_string())),
                    _ => (hp, None),
                }
            }
            None => (String::new(), None),
        };
        let cert = self.certs.iter().find(|c| {
            let ch = c.host.trim().to_ascii_lowercase();
            let ch = ch.split_once("://").map(|x| x.1.to_string()).unwrap_or(ch);
            match ch.rsplit_once(':') {
                Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) => h == host && Some(p) == port.as_deref(),
                _ => !ch.is_empty() && ch == host,
            }
        });
        NetConfig {
            // a custom proxy still being typed ("http://") is not used yet
            proxy: match self.proxy.trim() {
                p if p != "none" && p.split_once("://").map(|x| x.1).unwrap_or(p).trim_matches('/').is_empty() => String::new(),
                p => p.to_string(),
            },
            no_proxy: self.no_proxy.trim().to_string(),
            client_cert: cert.map(|c| c.cert.clone()).unwrap_or_default(),
            client_key: cert.map(|c| c.key.clone()).unwrap_or_default(),
            ca_pem: self.ca_pem.clone(),
        }
    }
}

/// The shortest and longest autosave delay the app accepts.
pub const AUTOSAVE_MIN_MS: u64 = 500;
pub const AUTOSAVE_MAX_MS: u64 = 600_000;

#[derive(Clone, Debug, PartialEq)]
pub enum Modal {
    NewMenu,
    Import,
    Rename { kind: &'static str, id: String, name: String },
    Confirm { title: String, body: String, action: ConfirmAction },
    SaveAs { tab: u64 },
    /// A team: its people, invite links, workspaces, name.
    Team { id: String },
    NewTeam,
    /// `team`: the team it starts in (None: personal).
    NewWorkspace { team: Option<String> },
    /// A workspace: name, who can see it, its people, moving it to a team.
    Workspace { id: String },
    Users,
    Audit,
    Settings,
    Shortcuts,
    /// Your own name and password.
    Account,
    /// Code snippet of a request tab (Postman's `</>`).
    Code { tab: u64 },
    /// The cookie jar.
    Cookies,
    /// Global variables (pm.globals).
    Globals,
    /// The vault (pm.vault): secrets kept in this browser.
    Vault,
    /// pm.require packages of the workspace.
    Packages,
    /// A collection's monitor (scheduled runs on the server).
    Monitor { id: String },
    /// One version from a Changelog or the Activity feed: what changed, and Restore.
    Version { id: i64 },
    CollectionRoles { id: String },
    Fork { id: String },
    Merge { id: String, pull: bool },
    Resync { id: String },
    Share { id: String },
    Mock { id: String },
}

#[derive(Clone, Debug, PartialEq)]
pub enum ConfirmAction {
    DeleteCollection(String),
    DeleteItem(String),
    DeleteEnv(String),
    CloseDirtyTab(u64),
}

#[derive(Clone, Copy)]
pub struct Store {
    pub me: RwSignal<Option<Me>>,
    pub booted: RwSignal<bool>,
    /// The open workspace.
    pub workspace_id: RwSignal<Option<String>>,
    pub collections: RwSignal<Vec<Collection>>,
    pub items: RwSignal<Vec<Item>>,
    pub envs: RwSignal<Vec<Environment>>,
    pub active_env: RwSignal<Option<String>>,
    pub tabs: RwSignal<Vec<Tab>>,
    pub active: RwSignal<Option<u64>>,
    pub expanded: RwSignal<HashSet<String>>,
    pub panel: RwSignal<Panel>,
    pub filter: RwSignal<String>,
    pub toasts: RwSignal<Vec<(u64, String, bool)>>,
    pub modal: RwSignal<Option<Modal>>,
    pub history: RwSignal<Vec<HistoryEntry>>,
    pub online: RwSignal<bool>,
    pub settings: RwSignal<Settings>,
    pub sidebar_w: RwSignal<f64>,
    pub split: RwSignal<f64>,
    pub selected: RwSignal<Option<String>>,
    /// Bumped by Ctrl+S on a collection / environment tab; that view saves.
    pub save_signal: RwSignal<u32>,
    /// parent key ("c:<collection>" or item id) -> ordered child item ids
    pub children: Memo<HashMap<String, Vec<String>>>,
    /// Team updates of the open workspace, oldest first.
    pub notices: RwSignal<Vec<Notice>>,
    /// There are older posts on the server ("Show earlier").
    pub notices_more: RwSignal<bool>,
    /// Unread posts by other people, per workspace id.
    pub unread: RwSignal<HashMap<String, i64>>,
    /// Password-reset requests waiting for an admin (admins only).
    pub pending_resets: RwSignal<i64>,
    /// This user's API tokens with the AI tools seen on them (`GET /tokens`).
    pub tokens: RwSignal<Vec<serde_json::Value>>,
    /// The Team updates panel is open.
    pub dock: RwSignal<bool>,
    pub side: RwSignal<Option<SidePane>>,
    /// Bumped on every change from the server: open history panels refresh.
    pub activity_rev: RwSignal<u64>,
    /// Comments per document in the open workspace (for the Comments buttons).
    pub comment_counts: RwSignal<std::collections::HashMap<String, i64>>,
    /// This person's own roles on single collections ("editor"/"viewer"), over the workspace role.
    pub col_roles: RwSignal<std::collections::HashMap<String, String>>,
    /// The request the next post is about ("Notify team").
    pub compose_item: RwSignal<Option<String>>,
    /// Saves of collection / environment settings that are on their way ("c:<id>", "e:<id>").
    pub doc_saves: RwSignal<Vec<String>>,
    /// The Console (as in Postman): each request sent, and what scripts logged. Newest last.
    pub console: RwSignal<Vec<ConsoleLine>>,
    pub console_open: RwSignal<bool>,
    /// Bumped when an environment's current values (this device only) change.
    pub cur_rev: RwSignal<u64>,
    /// Postman's two-pane view (Ctrl+Alt+V): response beside the request.
    pub two_pane: RwSignal<bool>,
    /// Ctrl+\ hides the left sidebar.
    pub sidebar_hidden: RwSignal<bool>,
    /// The find bar over the response body (Ctrl+F).
    pub find_open: RwSignal<bool>,
    /// Search everything (Ctrl+K).
    pub palette: RwSignal<bool>,
}

/// One request to run (Send, or a step of the Collection Runner).
pub struct Exec {
    pub item_id: Option<String>,
    pub name: String,
    pub draft: RequestData,
    /// The data file row of this iteration (pm.iterationData).
    pub data: BTreeMap<String, String>,
    pub iteration: usize,
    pub iterations: usize,
    /// No error toasts (the Runner shows errors in its results).
    pub quiet: bool,
}

#[derive(Default)]
pub struct ExecResult {
    /// None when a pre-request script skipped the request.
    pub response: Option<Result<SendResponse, String>>,
    pub tests: Option<Vec<crate::scripts::TestResult>>,
    pub visual: Option<String>,
    pub skipped: bool,
    pub script_error: Option<String>,
    /// pm.execution.setNextRequest(name): Some(None) means stop.
    pub next: Option<Option<String>>,
    pub url: String,
    pub draft: RequestData,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ConsoleLine {
    pub id: u64,
    pub at: f64,
    /// log | info | warn | error | request
    pub level: String,
    pub text: String,
    /// For a request line: the response status (0 = failed).
    pub status: u16,
    /// For a request line: what was sent and received (expand it in the Console).
    pub detail: Option<std::sync::Arc<ReqLog>>,
}

/// One request as the Console shows it, as in Postman: Network, headers and bodies.
#[derive(Debug, Default, PartialEq)]
pub struct ReqLog {
    pub method: String,
    pub url: String,
    pub time_ms: u64,
    pub size: u64,
    pub req_headers: Vec<(String, String)>,
    pub req_body: String,
    pub resp_headers: Vec<(String, String)>,
    pub resp_body: String,
    pub error: Option<String>,
}

/// Console copies of bodies are capped: the Console keeps up to 500 lines.
fn cap_text(s: &str) -> String {
    const MAX: usize = 16 * 1024;
    if s.len() <= MAX {
        return s.to_string();
    }
    let mut end = MAX;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n… ({} more bytes)", &s[..end], s.len() - end)
}

thread_local! {
    static GLOBAL: RefCell<Option<Store>> = const { RefCell::new(None) };
    /// When this user last deleted or left a workspace (ms): losing it then is no surprise.
    static LEFT_BY_CHOICE: Cell<f64> = const { Cell::new(0.0) };
}

pub fn set_global(s: Store) {
    GLOBAL.with(|g| *g.borrow_mut() = Some(s));
    ROOT.with(|r| *r.borrow_mut() = Owner::current());
}

thread_local! {
    /// The app's root reactive owner. Tab signals live under a child of it, never under
    /// whichever component handled the click, so they survive that component being rebuilt.
    static ROOT: RefCell<Option<Owner>> = const { RefCell::new(None) };
    static TAB_OWNERS: RefCell<HashMap<u64, Owner>> = RefCell::new(HashMap::new());
}

/// Free a closed tab's signals (and its response body). Deferred one tick so views that
/// still reference the tab unmount first.
fn dispose_tabs(keys: Vec<u64>) {
    if keys.is_empty() {
        return;
    }
    set_timeout(
        move || {
            for k in keys {
                cancel_autosave(k, true);
                if let Some(o) = TAB_OWNERS.with(|m| m.borrow_mut().remove(&k)) {
                    o.cleanup();
                }
            }
        },
        std::time::Duration::from_millis(50),
    );
}

/// The app store; works inside async tasks too (no reactive owner needed).
pub fn store() -> Store {
    GLOBAL.with(|g| *g.borrow()).expect("store initialised")
}

thread_local! {
    static SOCKET: RefCell<Option<api::Socket>> = const { RefCell::new(None) };
    static NEXT: RefCell<u64> = const { RefCell::new(1) };
    /// Sync bookkeeping (not reactive).
    static SYNC: RefCell<SyncState> = RefCell::new(SyncState::default());
    /// Variable saves from scripts: key ("c:<id>"/"e:<id>") -> (a save is in flight, newest list to send).
    static SCRIPT_SAVES: RefCell<HashMap<String, (bool, Option<Vec<KV>>)>> = RefCell::new(HashMap::new());
}

/// The variables scripts set that the server doesn't have yet (shown until saved).
fn script_vars_pending(key: &str) -> Option<Vec<KV>> {
    let s = store();
    SCRIPT_SAVES.with(|m| m.borrow().contains_key(key)).then(|| {
        match key.split_once(':') {
            Some(("c", id)) => s.collections.with_untracked(|cs| cs.iter().find(|c| c.id == id).map(|c| c.variables.clone())),
            Some((_, id)) => s.envs.with_untracked(|es| es.iter().find(|e| e.id == id).map(|e| e.variables.clone())),
            None => None,
        }
    })?
}

#[derive(Default)]
struct SyncState {
    /// We have been connected before: a new "ready" means we reconnected and must resync.
    connected_once: bool,
    /// Generation of the latest snapshot request; older responses are dropped.
    snap_gen: u64,
    /// Events that arrived while a snapshot was loading, replayed after it.
    pending: Option<Vec<Event>>,
    /// Ids that were deleted. Ids are never reused, so a late upsert for one is stale.
    tombstones: HashSet<String>,
    /// The workspace whose saved tabs were restored. Until then nothing may overwrite the
    /// saved tabs (a failed first load would otherwise wipe unsaved drafts).
    tabs_restored: Option<String>,
    /// Fires when the server has been silent too long. Re-armed by every message, so an idle
    /// app wakes only for the server's pings, never on a timer of its own.
    watchdog: Option<TimeoutHandle>,
}

#[derive(Default)]
struct AutoSave {
    timer: Option<TimeoutHandle>,
    /// The draft the last autosave sent. A save that failed is not sent again until the
    /// request is edited again or the connection returns.
    tried: Option<RequestData>,
}

thread_local! {
    /// Autosave bookkeeping by tab key (timers can't live in the tab's signals).
    static AUTOSAVE: RefCell<HashMap<u64, AutoSave>> = RefCell::new(HashMap::new());
    /// Tabs to close as soon as the save that is on its way finishes.
    static CLOSE_AFTER_SAVE: RefCell<HashSet<u64>> = RefCell::new(HashSet::new());
    /// A write of the open tabs to this browser's storage is already scheduled.
    static PERSIST_DUE: Cell<bool> = const { Cell::new(false) };
    /// A request to open once the workspace it lives in has loaded.
    static OPEN_AFTER_LOAD: RefCell<Option<String>> = const { RefCell::new(None) };
}

fn cancel_autosave(key: u64, forget: bool) {
    AUTOSAVE.with(|m| {
        let mut m = m.borrow_mut();
        if let Some(h) = m.get_mut(&key).and_then(|a| a.timer.take()) {
            h.clear();
        }
        if forget {
            m.remove(&key);
        }
    });
    if forget {
        CLOSE_AFTER_SAVE.with(|c| c.borrow_mut().remove(&key));
    }
}

/// What a post says, in one line (toasts, notifications).
pub fn notice_text(n: &Notice) -> String {
    match (n.item_label.is_empty(), n.body.is_empty()) {
        (true, _) => n.body.clone(),
        (false, true) => format!("updated {}", n.item_label),
        (false, false) => format!("{}: {}", n.item_label, n.body),
    }
}

fn sync<R>(f: impl FnOnce(&mut SyncState) -> R) -> R {
    SYNC.with(|s| f(&mut s.borrow_mut()))
}

fn close_socket() {
    SOCKET.with(|so| {
        if let Some(x) = so.borrow_mut().take() {
            x.close()
        }
    });
}

fn next_id() -> u64 {
    NEXT.with(|n| {
        let mut n = n.borrow_mut();
        *n += 1;
        *n
    })
}

pub fn parent_key(it: &Item) -> String {
    it.parent_id.clone().unwrap_or_else(|| format!("c:{}", it.collection_id))
}

impl Store {
    pub fn new() -> Store {
        let items = RwSignal::new(Vec::<Item>::new());
        let children = Memo::new(move |_| {
            items.with(|items| {
                let mut m: HashMap<String, Vec<(f64, bool, String)>> = HashMap::new();
                for it in items {
                    m.entry(parent_key(it)).or_default().push((it.sort, !it.data.is_folder(), it.id.clone()));
                }
                m.into_iter()
                    .map(|(k, mut v)| {
                        // manual order, folders and requests mixed (like Postman)
                        crate::util::sort_with(&mut v, |a, b| a.0.total_cmp(&b.0));
                        (k, v.into_iter().map(|x| x.2).collect())
                    })
                    .collect()
            })
        });
        let settings: Settings = ls_get("af.settings").and_then(|s| apiferry_core::de::from_json(&s).ok()).unwrap_or_default();
        // History is per user (loaded on sign-in): a shared PC must not show the last person's calls.
        api::ls_del("af.history");
        let history: Vec<HistoryEntry> = vec![];
        Store {
            me: RwSignal::new(None),
            booted: RwSignal::new(false),
            workspace_id: RwSignal::new(None),
            collections: RwSignal::new(vec![]),
            items,
            envs: RwSignal::new(vec![]),
            active_env: RwSignal::new(None),
            tabs: RwSignal::new(vec![]),
            active: RwSignal::new(None),
            expanded: RwSignal::new(HashSet::new()),
            panel: RwSignal::new(Panel::Collections),
            filter: RwSignal::new(String::new()),
            toasts: RwSignal::new(vec![]),
            modal: RwSignal::new(None),
            history: RwSignal::new(history),
            online: RwSignal::new(false),
            settings: RwSignal::new(settings),
            sidebar_w: RwSignal::new(ls_get("af.sidebar").and_then(|s| s.parse().ok()).unwrap_or(300.0)),
            split: RwSignal::new(ls_get("af.split").and_then(|s| s.parse().ok()).unwrap_or(0.5)),
            selected: RwSignal::new(None),
            save_signal: RwSignal::new(0),
            children,
            notices: RwSignal::new(vec![]),
            notices_more: RwSignal::new(false),
            unread: RwSignal::new(HashMap::new()),
            pending_resets: RwSignal::new(0),
            tokens: RwSignal::new(vec![]),
            dock: RwSignal::new(ls_get("af.dock").is_some()),
            side: RwSignal::new(None),
            activity_rev: RwSignal::new(0),
            comment_counts: RwSignal::new(Default::default()),
            col_roles: RwSignal::new(Default::default()),
            compose_item: RwSignal::new(None),
            doc_saves: RwSignal::new(vec![]),
            console: RwSignal::new(vec![]),
            console_open: RwSignal::new(false),
            cur_rev: RwSignal::new(0),
            two_pane: RwSignal::new(ls_get("af.twopane").as_deref() == Some("1")),
            sidebar_hidden: RwSignal::new(ls_get("af.sidebar").as_deref() == Some("hidden")),
            find_open: RwSignal::new(false),
            palette: RwSignal::new(false),
        }
    }

    pub fn log(&self, level: &str, text: impl Into<String>, status: u16) {
        let line = ConsoleLine { id: next_id(), at: api::now_ms(), level: level.into(), text: text.into(), status, detail: None };
        self.push_line(line);
    }

    fn push_line(&self, line: ConsoleLine) {
        self.console.update(|c| {
            c.push(line);
            // a ring: the console never grows without bound
            if c.len() > 500 {
                c.drain(..c.len() - 500);
            }
        });
    }

    /// An environment's current values, as in Postman: kept on this device only, never sent to
    /// the server or the team. They win over the shared initial values.
    pub fn current_values(&self, env_id: &str) -> BTreeMap<String, String> {
        self.cur_rev.track();
        ls_get(&format!("af.cur.{env_id}")).and_then(|t| apiferry_core::de::from_json(&t).ok()).unwrap_or_default()
    }

    pub fn set_current_values(&self, env_id: &str, m: &BTreeMap<String, String>) {
        let k = format!("af.cur.{env_id}");
        if m.is_empty() {
            api::ls_del(&k);
        } else {
            ls_set(&k, &serde_json::to_string(m).unwrap_or_default());
        }
        self.cur_rev.update(|n| *n += 1);
    }

    /// The variables a request uses: initial values, with this device's current values on top
    /// (and variables only set here, by scripts or by hand).
    pub fn effective_env(&self, e: &Environment) -> Vec<KV> {
        let cur = self.current_values(&e.id);
        let mut v = e.variables.clone();
        for x in v.iter_mut() {
            if let Some(c) = cur.get(&x.key) {
                x.value = c.clone();
            }
        }
        for (k, c) in &cur {
            if !v.iter().any(|x| &x.key == k) {
                v.push(KV::new(k.clone(), c.clone()));
            }
        }
        v
    }

    /// Scripts, captures and "Set as variable" change current values (this device only), as in
    /// Postman: a token you log in with is never shared by accident.
    fn set_current(&self, env_id: &str, changes: &BTreeMap<String, Option<String>>) {
        let mut cur = untrack(|| self.current_values(env_id));
        for (k, v) in changes {
            match v {
                Some(v) => {
                    cur.insert(k.clone(), v.clone());
                }
                None => {
                    cur.remove(k);
                }
            }
        }
        self.set_current_values(env_id, &cur);
    }

    pub fn toggle_two_pane(&self) {
        let v = !self.two_pane.get_untracked();
        self.two_pane.set(v);
        self.split.set(0.5);
        ls_set("af.twopane", if v { "1" } else { "0" });
    }

    pub fn toggle_sidebar(&self) {
        let v = !self.sidebar_hidden.get_untracked();
        self.sidebar_hidden.set(v);
        ls_set("af.sidebar", if v { "hidden" } else { "shown" });
    }

    /// Globals (pm.globals): kept in this browser, per workspace.
    pub fn globals(&self) -> Vec<KV> {
        let Some(w) = self.workspace_id.get_untracked() else { return vec![] };
        ls_get(&format!("af.globals.{w}")).and_then(|t| apiferry_core::de::from_json(&t).ok()).unwrap_or_default()
    }

    /// The vault (pm.vault, {{vault:key}}): secrets kept only in this browser, never sent to the server.
    pub fn vault(&self) -> Vec<KV> {
        ls_get("af.vault").and_then(|t| apiferry_core::de::from_json(&t).ok()).unwrap_or_default()
    }

    pub fn set_vault(&self, list: &[KV]) {
        ls_set("af.vault", &serde_json::to_string(list).unwrap_or_default());
    }

    pub fn set_globals(&self, list: &[KV]) {
        if let Some(w) = self.workspace_id.get_untracked() {
            ls_set(&format!("af.globals.{w}"), &serde_json::to_string(list).unwrap_or_default());
        }
    }

    // ---------- feedback ----------

    pub fn toast(&self, msg: impl Into<String>) {
        self.push_toast(msg.into(), false);
    }

    pub fn error(&self, msg: impl Into<String>) {
        self.push_toast(msg.into(), true);
    }

    fn push_toast(&self, msg: String, err: bool) {
        let id = next_id();
        self.toasts.update(|t| t.push((id, msg, err)));
        let toasts = self.toasts;
        set_timeout(move || toasts.update(|t| t.retain(|x| x.0 != id)), std::time::Duration::from_millis(if err { 6000 } else { 3000 }));
    }

    // ---------- lookups ----------

    pub fn item(&self, id: &str) -> Option<Item> {
        self.items.with(|v| v.iter().find(|i| i.id == id).cloned())
    }

    pub fn collection(&self, id: &str) -> Option<Collection> {
        self.collections.with(|v| v.iter().find(|c| c.id == id).cloned())
    }

    /// The open workspace, as the server describes it for this user.
    pub fn workspace(&self) -> Option<WorkspaceInfo> {
        let wid = self.workspace_id.get();
        self.me.with(|m| m.as_ref().and_then(|m| m.workspaces.iter().find(|w| Some(&w.id) == wid.as_ref()).cloned()))
    }

    pub fn workspace_untracked(&self) -> Option<WorkspaceInfo> {
        let wid = self.workspace_id.get_untracked();
        self.me.with_untracked(|m| m.as_ref().and_then(|m| m.workspaces.iter().find(|w| Some(&w.id) == wid.as_ref()).cloned()))
    }

    pub fn team(&self, id: &str) -> Option<TeamInfo> {
        self.me.with(|m| m.as_ref().and_then(|m| m.teams.iter().find(|t| t.id == id).cloned()))
    }

    pub fn role(&self) -> Role {
        let wid = self.workspace_id.get();
        self.me.with(|m| m.as_ref().and_then(|m| m.workspaces.iter().find(|w| Some(&w.id) == wid.as_ref()).map(|w| w.role)).unwrap_or(Role::Viewer))
    }

    /// The account still has the password someone else chose: the person must set their own.
    pub fn must_change(&self) -> bool {
        self.me.with_untracked(|m| m.as_ref().is_some_and(|m| m.must_change))
    }

    pub fn my_id(&self) -> String {
        self.me.with_untracked(|m| m.as_ref().map(|m| m.user.id.clone()).unwrap_or_default())
    }

    pub fn can_edit(&self) -> bool {
        self.role().can_edit()
    }

    /// May change things in this collection: the person's own role on it, else the workspace
    /// role. Workspace admins and owners always may.
    pub fn can_edit_col(&self, collection_id: &str) -> bool {
        let r = self.role();
        if r.can_manage() {
            return true;
        }
        match self.col_roles.with(|m| m.get(collection_id).cloned()).as_deref() {
            Some("editor") => true,
            Some(_) => false,
            None => r.can_edit(),
        }
    }

    /// The same for a saved request or folder (unsaved ones: the workspace role).
    pub fn can_edit_item(&self, item_id: Option<&str>) -> bool {
        match item_id.and_then(|i| self.item(i)) {
            Some(it) => self.can_edit_col(&it.collection_id),
            None => self.can_edit(),
        }
    }

    pub fn load_col_roles(&self) {
        let Some(wid) = self.workspace_id.get_untracked() else { return };
        let s = *self;
        spawn_local(async move {
            if let Ok(m) = api::get::<std::collections::HashMap<String, String>>(&format!("/workspaces/{wid}/my-collection-roles")).await {
                if s.workspace_id.get_untracked().as_ref() == Some(&wid) {
                    s.col_roles.set(m);
                }
            }
        });
    }

    pub fn tab(&self, key: u64) -> Option<Tab> {
        self.tabs.with(|t| t.iter().find(|t| t.key == key).copied())
    }

    pub fn tab_untracked(&self, key: u64) -> Option<Tab> {
        self.tabs.with_untracked(|t| t.iter().find(|t| t.key == key).copied())
    }

    pub fn active_tab_untracked(&self) -> Option<Tab> {
        self.active.get_untracked().and_then(|k| self.tab_untracked(k))
    }

    pub fn active_tab(&self) -> Option<Tab> {
        self.active.get().and_then(|k| self.tab(k))
    }

    /// "Collection / Folder / ..." path of an item, for breadcrumbs.
    pub fn path_of(&self, item_id: &str) -> Vec<String> {
        let mut out = vec![];
        let mut cur = self.item(item_id).and_then(|i| {
            let c = i.collection_id.clone();
            out.push(c.clone());
            i.parent_id
        });
        let mut names = vec![];
        let mut guard = 0;
        while let Some(pid) = cur {
            guard += 1;
            if guard > 64 {
                break;
            }
            match self.item(&pid) {
                Some(p) => {
                    names.push(p.name.clone());
                    cur = p.parent_id;
                }
                None => break,
            }
        }
        let col = out.first().and_then(|c| self.collection(c)).map(|c| c.name).unwrap_or_default();
        names.push(col);
        names.reverse();
        names
    }

    // ---------- session ----------

    pub fn boot(&self) {
        let s = *self;
        // An invite link (/invite/<token>): remember it, then clean the address bar.
        if let Some(w) = web_sys::window() {
            if let Ok(path) = w.location().pathname() {
                if let Some(t) = path.strip_prefix("/invite/").filter(|t| !t.is_empty() && t.len() < 100) {
                    ls_set("af.invite", t);
                    if let Ok(h) = w.history() {
                        let _ = h.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some("/"));
                    }
                }
            }
        }
        spawn_local(async move {
            if api::token().is_some() {
                match api::get::<Me>("/me").await {
                    Ok(me) => s.signed_in(me),
                    Err(e) if e.status == 401 => {}
                    Err(e) => s.error(e.msg),
                }
            }
            s.booted.set(true);
        });
    }

    pub fn history_key(&self) -> String {
        format!("af.history.{}", self.me.with_untracked(|m| m.as_ref().map(|m| m.user.id.clone()).unwrap_or_default()))
    }

    pub fn signed_in(&self, me: Me) {
        let key = format!("af.history.{}", me.user.id);
        self.history.set(ls_get(&key).and_then(|s| apiferry_core::de::from_json(&s).ok()).unwrap_or_default());
        // "af.team" is the key from before teams had several workspaces; ids are unchanged.
        let saved = ls_get("af.team");
        let first = me.workspaces.iter().find(|w| Some(&w.id) == saved.as_ref()).or_else(|| me.workspaces.first()).map(|w| w.id.clone());
        self.me.set(Some(me));
        if let Some(w) = first {
            self.switch_workspace(w);
        }
        self.connect();
        self.load_unread();
        self.load_pending_resets();
        self.accept_pending_invite();
        self.load_tokens();
        TOKEN_TIMER.with(|t| {
            if let Some(h) = t.take() { h.clear() }
            let s = *self;
            t.set(set_interval_with_handle(move || s.load_tokens(), std::time::Duration::from_secs(60)).ok());
        });
    }

    /// Refresh the token list (the AI tools chip and the API tokens table read it).
    pub fn load_tokens(&self) {
        if api::is_local() { return }
        let t = self.tokens;
        spawn_local(async move {
            if let Ok(v) = api::get::<Vec<serde_json::Value>>("/tokens").await {
                t.set(v);
            }
        });
    }

    /// Admins: how many password-reset requests wait for an answer.
    pub fn load_pending_resets(&self) {
        if !self.me.with_untracked(|m| m.as_ref().is_some_and(|m| m.user.is_admin)) {
            return;
        }
        let n = self.pending_resets;
        spawn_local(async move {
            if let Ok(v) = api::get::<serde_json::Value>("/admin/reset-requests/count").await {
                n.set(v["pending"].as_i64().unwrap_or(0));
            }
        });
    }

    /// Signed in with an invite link pending: join that team and open its workspace.
    pub fn accept_pending_invite(&self) {
        let Some(token) = ls_get("af.invite") else { return };
        api::ls_del("af.invite");
        let s = *self;
        spawn_local(async move {
            match api::post::<serde_json::Value>(&format!("/invite/{token}"), &serde_json::json!({})).await {
                Ok(v) => {
                    let team = v.get("team").and_then(|t| t.as_str()).unwrap_or("the team").to_string();
                    let wid = v.get("workspace_id").and_then(|t| t.as_str()).map(|t| t.to_string());
                    if let Ok(me) = api::get::<Me>("/me").await {
                        s.me.set(Some(me));
                    }
                    if let Some(wid) = wid {
                        s.switch_workspace(wid);
                    }
                    let already = v.get("already").and_then(|a| a.as_bool()).unwrap_or(false);
                    s.toast(if already { format!("You are already in {team}") } else { format!("You joined {team}") });
                }
                Err(e) => s.error(e.msg),
            }
        });
    }

    pub fn sign_out(&self) {
        let s = *self;
        spawn_local(async move {
            let _ = api::post::<serde_json::Value>("/auth/logout", &serde_json::json!({})).await;
            api::ls_del("af.token");
            s.reset();
        });
    }

    /// Back to the signed-out state (sign out, or the session expired).
    pub fn reset(&self) {
        self.persist_tabs();
        TOKEN_TIMER.with(|t| if let Some(h) = t.take() { h.clear() });
        self.tokens.set(vec![]);
        self.modal.set(None);
        self.history.set(vec![]);
        self.me.set(None);
        close_socket();
        sync(|st| *st = SyncState::default());
        self.online.set(false);
        self.workspace_id.set(None);
        self.active.set(None);
        self.clear_tabs();
        self.collections.set(vec![]);
        self.items.set(vec![]);
        self.envs.set(vec![]);
        self.notices.set(vec![]);
        self.unread.set(HashMap::new());
        self.compose_item.set(None);
        crate::request::forget_docs();
    }

    pub fn refresh_me(&self) {
        let s = *self;
        spawn_local(async move {
            s.sync_me().await;
        });
    }

    /// Fetch /api/me and follow what changed: workspaces, roles, the Team updates switch.
    /// False when the open workspace is no longer ours (we have moved to another one, and
    /// that move loads everything itself).
    async fn sync_me(&self) -> bool {
        let s = *self;
        // (offline or failing: nothing learned, the caller carries on as before)
        let Ok(me) = api::get::<Me>("/me").await else { return true };
        let cur = s.workspace_id.get_untracked();
        let still = me.workspaces.iter().any(|w| Some(&w.id) == cur.as_ref());
        let first = me.workspaces.first().map(|w| w.id.clone());
        let (was_on, on) = (s.notices_on_untracked(), me.notices);
        if s.me.with_untracked(|m| m.as_ref() != Some(&me)) {
            s.me.set(Some(me));
        }
        if !still {
            if let Some(f) = first {
                let by_choice = api::now_ms() - LEFT_BY_CHOICE.with(|l| l.get()) < 5000.0;
                if cur.is_some() && !by_choice {
                    s.toast("You no longer have access to that workspace.");
                }
                s.switch_workspace(f);
            }
        }
        if on != was_on {
            s.on_server_settings(on);
        } else if on {
            s.load_unread();
        }
        still
    }

    /// We were not listening for a while (the connection dropped, or the server says we fell
    /// behind), so anything may have changed: first who we are and what we may open — a
    /// removal or a new role is easy to miss — then the open workspace.
    fn resync(&self) {
        let s = *self;
        spawn_local(async move {
            if s.sync_me().await {
                s.load_snapshot(false);
                if s.dock.get_untracked() {
                    s.load_notices();
                }
            }
        });
    }

    /// Losing the open workspace in the next moments is our own doing (deleted, left or
    /// moved it): no "you no longer have access" toast.
    pub fn leaving_workspace(&self) {
        LEFT_BY_CHOICE.with(|l| l.set(api::now_ms()));
    }

    pub fn switch_workspace(&self, id: String) {
        if self.workspace_id.get_untracked().as_ref() == Some(&id) {
            return;
        }
        self.persist_tabs();
        // ids deleted (or moved away) in the old workspace may be alive in the new one
        sync(|st| {
            st.tombstones.clear();
            st.tabs_restored = None;
        });
        self.modal.set(None);
        ls_set("af.team", &id);
        self.workspace_id.set(Some(id.clone()));
        self.clear_tabs();
        self.active.set(None);
        self.collections.set(vec![]);
        self.items.set(vec![]);
        self.envs.set(vec![]);
        self.notices.set(vec![]);
        self.notices_more.set(false);
        self.compose_item.set(None);
        self.active_env.set(ls_get(&format!("af.env.{id}")));
        self.load_snapshot(true);
        if self.dock.get_untracked() {
            self.load_notices();
        }
    }

    pub fn load_snapshot(&self, restore_tabs: bool) {
        let Some(tid) = self.workspace_id.get_untracked() else { return };
        let generation = sync(|st| {
            st.snap_gen += 1;
            // keep events that arrive meanwhile; they may be newer than the snapshot
            st.pending.get_or_insert_with(Vec::new);
            st.snap_gen
        });
        let s = *self;
        let t2 = tid.clone();
        spawn_local(async move {
            if let Ok(m) = api::get::<std::collections::HashMap<String, i64>>(&format!("/workspaces/{t2}/comment-counts")).await {
                if s.workspace_id.get_untracked().as_ref() == Some(&t2) {
                    s.comment_counts.set(m);
                }
            }
        });
        self.load_col_roles();
        spawn_local(async move {
            let res = api::get::<Snapshot>(&format!("/workspaces/{tid}/snapshot")).await;
            if sync(|st| st.snap_gen) != generation || s.workspace_id.get_untracked().as_ref() != Some(&tid) {
                return; // a newer request (or another workspace) superseded this one
            }
            let pending = sync(|st| st.pending.take()).unwrap_or_default();
            match res {
                Ok(snap) => {
                    s.collections.set(snap.collections);
                    s.items.set(snap.items);
                    s.envs.set(snap.environments);
                    for ev in pending {
                        s.apply(ev);
                    }
                    if restore_tabs || sync(|st| st.tabs_restored.as_ref() != Some(&tid)) {
                        s.restore_tabs();
                        sync(|st| st.tabs_restored = Some(tid.clone()));
                        s.persist_tabs();
                    } else {
                        s.after_resync();
                    }
                    // a request someone pointed at (a notification) in this workspace
                    if let Some(id) = OPEN_AFTER_LOAD.with(|o| o.borrow_mut().take()) {
                        s.open_item(&id, false);
                    }
                }
                Err(e) => {
                    for ev in pending {
                        s.apply(ev);
                    }
                    s.error(e.msg)
                }
            }
        });
    }

    /// After reloading the workspace: refresh clean tabs, keep edits, drop tabs of deleted things.
    fn after_resync(&self) {
        for t in self.tabs.get_untracked() {
            if let Some(id) = t.item_id.get_untracked() {
                if let Some(it) = self.item(&id) {
                    self.on_remote_item(&it);
                }
            }
        }
        self.orphan_tabs();
        let cols: HashSet<String> = self.collections.with_untracked(|c| c.iter().map(|c| c.id.clone()).collect());
        let envs: HashSet<String> = self.envs.with_untracked(|e| e.iter().map(|e| e.id.clone()).collect());
        self.close_tabs_where(|k| match k {
            TabKind::Collection(id) => !cols.contains(id),
            TabKind::Environment(id) => !envs.contains(id),
            TabKind::Runner(id, _) => !cols.contains(id),
            TabKind::Folder(id) => self.item(id).is_none(),
            TabKind::Request => false,
        });
        if self.active_env.get_untracked().is_some_and(|e| !envs.contains(&e)) {
            self.set_env(None);
        }
        self.persist_tabs();
    }

    // ---------- realtime ----------

    fn connect(&self) {
        let s = *self;
        self.arm_watchdog();
        let sock = api::connect(
            move |msg| s.on_message(&msg),
            move || {
                s.online.set(false);
                close_socket();
                // reconnect after a short delay while signed in
                set_timeout(
                    move || {
                        if s.me.get_untracked().is_some() && SOCKET.with(|so| so.borrow().is_none()) {
                            s.connect();
                        }
                    },
                    std::time::Duration::from_millis(2000),
                );
            },
        );
        let failed = sock.is_none();
        SOCKET.with(|so| *so.borrow_mut() = sock);
        if failed {
            // no socket at all (offline, or no token yet): try again shortly while signed in
            set_timeout(
                move || {
                    if s.me.get_untracked().is_some() && SOCKET.with(|so| so.borrow().is_none()) {
                        s.connect();
                    }
                },
                std::time::Duration::from_millis(3000),
            );
        }
    }

    /// The server pings every 25 s: 65 s of silence means a dead link, so reconnect.
    fn arm_watchdog(&self) {
        let s = *self;
        if let Some(h) = sync(|st| st.watchdog.take()) {
            h.clear();
        }
        let h = set_timeout_with_handle(
            move || {
                sync(|st| st.watchdog = None);
                if s.me.get_untracked().is_some() {
                    s.online.set(false);
                    close_socket();
                    s.connect();
                }
            },
            std::time::Duration::from_secs(65),
        )
        .ok();
        sync(|st| st.watchdog = h);
    }

    fn on_message(&self, msg: &str) {
        self.arm_watchdog();
        let v: serde_json::Value = serde_json::from_str(msg).unwrap_or_default();
        match v.get("type").and_then(|t| t.as_str()) {
            Some("ping") => return,
            Some("ready") => {
                self.online.set(true);
                // reconnected: anything could have changed while we were away
                // First connect: changes made between the snapshot and this subscription
                // would be missed, so reload if the snapshot already arrived.
                if sync(|st| std::mem::replace(&mut st.connected_once, true) || st.tabs_restored.is_some()) {
                    self.resync();
                }
                return;
            }
            Some("resync") => return self.resync(),
            Some("auth_failed") => return on_unauthorized(),
            _ => {}
        }
        let Ok(ev) = apiferry_core::de::from_value::<Event>(v) else { return };
        // these concern every workspace, not just the open one
        let ev = match ev {
            Event::TeamsChanged { .. } => return self.refresh_me(),
            Event::ResetRequests { pending } => return self.pending_resets.set(pending as i64),
            Event::ServerSettings { notices } => return self.on_server_settings(notices),
            Event::NoticePosted { workspace_id, notice } => return self.on_notice(workspace_id, notice),
            Event::NoticeDeleted { workspace_id, id } => return self.on_notice_deleted(&workspace_id, id),
            other => other,
        };
        if ev.workspace_id().map(|t| t.to_string()) != self.workspace_id.get_untracked() {
            return;
        }
        // a snapshot is loading: apply this after it, so the snapshot can't overwrite it
        let buffered = sync(|st| match st.pending.as_mut() {
            Some(p) => {
                p.push(ev.clone());
                true
            }
            None => false,
        });
        if !buffered {
            self.apply(ev);
        }
    }

    /// Apply a change (from the server echo or another member) to local state.
    pub fn apply(&self, ev: Event) {
        self.activity_rev.update(|n| *n += 1);
        let dead = |id: &str| sync(|st| st.tombstones.contains(id));
        // a reply that lands after switching workspace belongs to the old one
        let here = |wid: &str| self.workspace_id.with_untracked(|w| w.as_deref() == Some(wid));
        let known_col = |cid: &str| self.collections.with_untracked(|cs| cs.iter().any(|c| c.id == cid));
        match ev {
            Event::CollectionUpserted { mut collection, .. } => {
                if dead(&collection.id) || !here(&collection.workspace_id) {
                    return;
                }
                // scripts are still saving variables: keep what they set until the last save is back
                if let Some(v) = script_vars_pending(&format!("c:{}", collection.id)) {
                    collection.variables = v;
                }
                let c2 = collection.clone();
                self.collections.update(|cs| match cs.iter_mut().find(|c| c.id == collection.id) {
                    Some(c) => {
                        if collection.rev > c.rev {
                            *c = collection
                        }
                    }
                    None => {
                        cs.push(collection);
                        crate::util::sort_with(cs, |a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
                    }
                });
                // keep the collection's tab name in sync
                for t in self.tabs.get_untracked() {
                    if t.kind.with_value(|k| *k == TabKind::Collection(c2.id.clone())) {
                        t.name.set(c2.name.clone());
                    }
                }
            }
            Event::CollectionDeleted { id, .. } => {
                sync(|st| st.tombstones.insert(id.clone()));
                self.collections.update(|cs| cs.retain(|c| c.id != id));
                self.items.update(|is| is.retain(|i| i.collection_id != id));
                self.orphan_tabs();
                self.close_tabs_where(|k| *k == TabKind::Collection(id.clone()));
            }
            Event::CollectionImported { collection, items, .. } => {
                if dead(&collection.id) {
                    return;
                }
                let cid = collection.id.clone();
                self.apply(Event::CollectionUpserted { workspace_id: String::new(), collection });
                self.items.update(|is| {
                    is.retain(|i| i.collection_id != cid);
                    is.extend(items);
                });
            }
            Event::ItemsUpserted { items, .. } => {
                let items: Vec<Item> = items.into_iter().filter(|i| !dead(&i.id) && !dead(&i.collection_id) && known_col(&i.collection_id)).collect();
                let mut fresh = vec![];
                self.items.update(|is| {
                    for item in items {
                        match is.iter_mut().find(|i| i.id == item.id) {
                            Some(i) => {
                                if item.rev > i.rev {
                                    *i = item.clone();
                                    fresh.push(item);
                                }
                            }
                            None => {
                                is.push(item.clone());
                                fresh.push(item);
                            }
                        }
                    }
                });
                for it in fresh {
                    self.on_remote_item(&it);
                }
            }
            Event::ItemUpserted { item, .. } => {
                if dead(&item.id) || dead(&item.collection_id) || !known_col(&item.collection_id) {
                    return;
                }
                let mut newer = true;
                self.items.update(|is| match is.iter_mut().find(|i| i.id == item.id) {
                    Some(i) => {
                        if item.rev > i.rev {
                            *i = item.clone()
                        } else {
                            newer = false
                        }
                    }
                    None => is.push(item.clone()),
                });
                if newer {
                    self.on_remote_item(&item);
                }
            }
            Event::ItemsDeleted { ids, .. } => {
                sync(|st| st.tombstones.extend(ids.iter().cloned()));
                let set: HashSet<String> = ids.into_iter().collect();
                self.items.update(|is| is.retain(|i| !set.contains(&i.id)));
                self.orphan_tabs();
                self.close_tabs_where(|k| matches!(k, TabKind::Folder(id) if set.contains(id)));
            }
            Event::EnvironmentUpserted { mut environment, .. } => {
                if dead(&environment.id) || !here(&environment.workspace_id) {
                    return;
                }
                if let Some(v) = script_vars_pending(&format!("e:{}", environment.id)) {
                    environment.variables = v;
                }
                let e2 = environment.clone();
                self.envs.update(|es| match es.iter_mut().find(|e| e.id == environment.id) {
                    Some(e) => {
                        if environment.rev > e.rev {
                            *e = environment
                        }
                    }
                    None => {
                        es.push(environment);
                        crate::util::sort_with(es, |a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
                    }
                });
                for t in self.tabs.get_untracked() {
                    if t.kind.with_value(|k| *k == TabKind::Environment(e2.id.clone())) {
                        t.name.set(e2.name.clone());
                    }
                }
            }
            Event::EnvironmentDeleted { id, .. } => {
                sync(|st| st.tombstones.insert(id.clone()));
                self.envs.update(|es| es.retain(|e| e.id != id));
                if self.active_env.get_untracked().as_ref() == Some(&id) {
                    self.set_env(None);
                }
                self.close_tabs_where(|k| *k == TabKind::Environment(id.clone()));
            }
            Event::TeamsChanged { .. } => self.refresh_me(),
            Event::ServerSettings { notices } => self.on_server_settings(notices),
            Event::NoticePosted { workspace_id, notice } => self.on_notice(workspace_id, notice),
            Event::NoticeDeleted { workspace_id, id } => self.on_notice_deleted(&workspace_id, id),
            // team chat lives in the desktop app
            Event::Chat { .. } => {}
            Event::CollectionRolesChanged { user_id, .. } => {
                if self.me.with_untracked(|m| m.as_ref().is_some_and(|m| m.user.id == user_id)) {
                    self.load_col_roles();
                }
            }
            Event::CommentsChanged { doc_id, count, .. } => self.comment_counts.update(|m| {
                if count > 0 {
                    m.insert(doc_id, count);
                } else {
                    m.remove(&doc_id);
                }
            }),
            Event::Restored { ids, .. } => sync(|st| {
                for id in &ids {
                    st.tombstones.remove(id);
                }
            }),
            // handled in on_message
            Event::ResetRequests { .. } => {}
        }
    }

    /// A newer version of an item arrived: refresh clean tabs, flag dirty ones.
    fn on_remote_item(&self, item: &Item) {
        let ItemData::Request(req) = &item.data else { return };
        for t in self.tabs.get_untracked() {
            if t.item_id.get_untracked().as_ref() != Some(&item.id) {
                continue;
            }
            t.name.set(item.name.clone());
            if t.rev.get_untracked() >= item.rev {
                continue;
            }
            if t.dirty() {
                let same_as_mine = t.draft.with_untracked(|d| d == req);
                if !same_as_mine && t.saved.with_untracked(|s| s != req) && !t.saving.get_untracked() {
                    t.conflict.set(Some(item.updated_by.clone()));
                }
                t.saved.set(req.clone());
                t.rev.set(item.rev);
            } else {
                t.draft.set(req.clone());
                t.saved.set(req.clone());
                t.rev.set(item.rev);
            }
        }
    }

    /// Tabs whose item was deleted become unsaved requests (nothing typed is lost).
    fn orphan_tabs(&self) {
        for t in self.tabs.get_untracked() {
            if let Some(id) = t.item_id.get_untracked() {
                if self.item(&id).is_none() {
                    t.item_id.set(None);
                    t.saved.set(RequestData { url: "\u{0}deleted".into(), ..Default::default() });
                }
            }
        }
        self.persist_tabs();
    }

    fn close_tabs_where(&self, f: impl Fn(&TabKind) -> bool) {
        let keys: Vec<u64> = self.tabs.with_untracked(|ts| ts.iter().filter(|t| t.kind.with_value(&f)).map(|t| t.key).collect());
        for k in keys {
            self.close_tab_now(k);
        }
    }

    // ---------- tabs ----------

    fn new_tab(&self, kind: TabKind, item_id: Option<String>, name: String, req: RequestData, rev: i64) -> Tab {
        let owner = ROOT.with(|r| r.borrow().clone()).map(|o| o.child()).unwrap_or_default();
        let key = next_id();
        let runner = match &kind {
            TabKind::Runner(c, f) => owner.with(|| Some(crate::runner::Runner::new(self, c.clone(), f.clone()))),
            _ => None,
        };
        let t = owner.with(|| Tab {
            key,
            kind: StoredValue::new(kind),
            item_id: RwSignal::new(item_id),
            name: RwSignal::new(name),
            draft: RwSignal::new(req.clone()),
            saved: RwSignal::new(req),
            rev: RwSignal::new(rev),
            conflict: RwSignal::new(None),
            response: RwSignal::new(None),
            sending: RwSignal::new(false),
            saving: RwSignal::new(false),
            section: RwSignal::new("params"),
            resp_section: RwSignal::new("body"),
            preview: RwSignal::new(false),
            tests: RwSignal::new(None),
            visual: RwSignal::new(None),
            ws_log: RwSignal::new(vec![]),
            ws_state: RwSignal::new(0),
            runner,
            example: RwSignal::new(None),
            download: RwSignal::new(false),
            send_id: RwSignal::new(0),
        });
        if t.kind.with_value(|k| *k == TabKind::Request) {
            let s = *self;
            owner.with(|| {
                // Autosave (Settings): save by itself a moment after the last edit.
                Effect::new(move |_| s.plan_autosave(t));
                // Unsaved edits are also kept in this browser, so a crash or a power cut loses
                // nothing. Written a moment after a change, not on a timer.
                Effect::new(move |seen: Option<()>| {
                    t.draft.track();
                    if seen.is_some() {
                        s.persist_soon();
                    }
                });
            });
        }
        TAB_OWNERS.with(|m| m.borrow_mut().insert(key, owner));
        // Postman-like: open on Body when the request has one
        if t.draft.with_untracked(|d| d.body != Body::None && d.params.is_empty()) {
            t.section.set("body");
        }
        t
    }

    /// Single click opens a "preview" tab that the next single click replaces (like Postman).
    pub fn open_item(&self, id: &str, preview: bool) {
        self.selected.set(Some(id.to_string()));
        if let Some(t) = self.tabs.with_untracked(|ts| ts.iter().find(|t| t.item_id.get_untracked().as_deref() == Some(id)).copied()) {
            if !preview {
                t.preview.set(false);
            }
            self.active.set(Some(t.key));
            return;
        }
        let Some(it) = self.item(id) else { return };
        let ItemData::Request(req) = it.data else { return };
        let tab = self.new_tab(TabKind::Request, Some(it.id), it.name, req, it.rev);
        tab.preview.set(preview);
        self.insert_tab(tab, preview);
    }

    fn insert_tab(&self, tab: Tab, replace_preview: bool) {
        let key = tab.key;
        self.tabs.update(|ts| {
            let active = self.active.get_untracked();
            let pos = if replace_preview {
                ts.iter().position(|t| t.preview.get_untracked() && !t.dirty())
            } else {
                None
            };
            match pos {
                Some(p) => ts[p] = tab,
                None => {
                    let at = active.and_then(|a| ts.iter().position(|t| t.key == a)).map(|p| p + 1).unwrap_or(ts.len());
                    ts.insert(at, tab)
                }
            }
        });
        self.active.set(Some(key));
        self.persist_tabs();
    }

    pub fn open_collection_tab(&self, id: &str) {
        self.open_special(TabKind::Collection(id.to_string()), self.collection(id).map(|c| c.name).unwrap_or_default());
    }

    /// The Collection Runner for a collection, or one folder of it.
    pub fn open_runner(&self, collection: &str, folder: Option<String>) {
        let name = match folder.as_ref().and_then(|f| self.item(f)) {
            Some(f) => format!("Runner · {}", f.name),
            None => format!("Runner · {}", self.collection(collection).map(|c| c.name).unwrap_or_default()),
        };
        self.open_special(TabKind::Runner(collection.to_string(), folder), name);
    }

    pub fn open_folder_tab(&self, id: &str) {
        let name = self.item(id).map(|i| i.name).unwrap_or_default();
        self.open_special(TabKind::Folder(id.to_string()), name);
    }

    pub fn open_env_tab(&self, id: &str) {
        let name = self.envs.with_untracked(|es| es.iter().find(|e| e.id == id).map(|e| e.name.clone())).unwrap_or_default();
        self.open_special(TabKind::Environment(id.to_string()), name);
    }

    fn open_special(&self, kind: TabKind, name: String) {
        if let Some(t) = self.tabs.with_untracked(|ts| ts.iter().find(|t| t.kind.with_value(|k| *k == kind)).copied()) {
            self.active.set(Some(t.key));
            return;
        }
        let tab = self.new_tab(kind, None, name, RequestData::default(), 0);
        self.insert_tab(tab, false);
    }

    /// A tab for a request from history: not dirty (nothing to save until edited).
    pub fn open_history(&self, req: RequestData, name: &str) {
        let tab = self.new_tab(TabKind::Request, None, name.to_string(), req, 0);
        self.insert_tab(tab, false);
    }

    pub fn new_request_tab(&self, req: RequestData, name: &str) {
        let blank = RequestData::default();
        let tab = self.new_tab(TabKind::Request, None, name.to_string(), blank, 0);
        tab.draft.set(req);
        self.insert_tab(tab, false);
    }

    pub fn close_tab(&self, key: u64) {
        if let Some(t) = self.tab_untracked(key) {
            if t.dirty() {
                // Autosave on: closing saves first, like any other pause in editing.
                if self.can_autosave(t) {
                    if t.saving.get_untracked() {
                        // a save is on its way: close when it lands
                        CLOSE_AFTER_SAVE.with(|c| c.borrow_mut().insert(key));
                        return;
                    }
                    cancel_autosave(key, false);
                    let s = *self;
                    return self.save_then(t, false, true, move |ok| if ok { s.close_tab_now(key) } else { s.ask_close(key) });
                }
                return self.ask_close(key);
            }
        }
        self.close_tab_now(key);
    }

    fn ask_close(&self, key: u64) {
        let Some(t) = self.tab_untracked(key) else { return };
        self.modal.set(Some(Modal::Confirm {
            title: "Close tab?".into(),
            body: format!("\"{}\" has unsaved changes. Close it anyway and lose them?", t.name.get_untracked()),
            action: ConfirmAction::CloseDirtyTab(key),
        }));
    }

    // ---------- autosave ----------

    /// Autosave is on and this tab's request could be saved right now without asking anything.
    pub fn can_autosave(&self, t: Tab) -> bool {
        self.settings.with_untracked(|x| x.autosave)
            && t.item_id.with_untracked(|i| i.is_some())
            && t.conflict.with_untracked(|c| c.is_none())
            && self.online.get_untracked()
            && self.can_edit_item(t.item_id.get_untracked().as_deref())
    }

    /// Runs inside the tab's own effect, so it reruns whenever something it reads changes:
    /// the draft, the saved copy, the settings, the connection. Arms or cancels the timer.
    fn plan_autosave(&self, t: Tab) {
        let (on, ms) = self.settings.with(|x| (x.autosave, x.autosave_ms));
        let online = self.online.get();
        if !online {
            // back online later: a save that failed for lack of a connection may try again
            AUTOSAVE.with(|m| {
                if let Some(a) = m.borrow_mut().get_mut(&t.key) {
                    a.tried = None;
                }
            });
        }
        let ready = on
            && online
            && t.dirty()
            && t.item_id.with(|i| i.is_some())
            && !t.saving.get()
            && t.conflict.with(|c| c.is_none())
            && self.can_edit_item(t.item_id.get().as_deref());
        cancel_autosave(t.key, false);
        if !ready {
            return;
        }
        let failed_already = AUTOSAVE.with(|m| m.borrow().get(&t.key).is_some_and(|a| a.tried.as_ref().is_some_and(|d| t.draft.with_untracked(|cur| cur == d))));
        if failed_already {
            return;
        }
        let s = *self;
        let wait = std::time::Duration::from_millis(ms.clamp(AUTOSAVE_MIN_MS, AUTOSAVE_MAX_MS));
        let h = set_timeout_with_handle(move || s.autosave_now(t), wait).ok();
        AUTOSAVE.with(|m| m.borrow_mut().entry(t.key).or_default().timer = h);
    }

    fn autosave_now(&self, t: Tab) {
        AUTOSAVE.with(|m| {
            if let Some(a) = m.borrow_mut().get_mut(&t.key) {
                a.timer = None;
            }
        });
        // the tab may have closed meanwhile (its signals are freed shortly after)
        if self.tab_untracked(t.key).is_none() || !self.can_autosave(t) || t.saving.get_untracked() || !t.dirty() {
            return;
        }
        let draft = t.draft.get_untracked();
        AUTOSAVE.with(|m| m.borrow_mut().entry(t.key).or_default().tried = Some(draft));
        self.save_then(t, false, true, move |ok| {
            if ok {
                AUTOSAVE.with(|m| {
                    if let Some(a) = m.borrow_mut().get_mut(&t.key) {
                        a.tried = None;
                    }
                });
            }
        });
    }

    /// Write the open tabs to this browser's storage shortly, once, however many edits ask.
    pub fn persist_soon(&self) {
        if PERSIST_DUE.with(|p| p.replace(true)) {
            return;
        }
        let s = *self;
        set_timeout(
            move || {
                PERSIST_DUE.with(|p| p.set(false));
                s.persist_tabs();
            },
            std::time::Duration::from_millis(1500),
        );
    }

    pub fn close_tab_now(&self, key: u64) {
        crate::wsreq::disconnect(key);
        let mut next = None;
        self.tabs.update(|ts| {
            if let Some(p) = ts.iter().position(|t| t.key == key) {
                ts.remove(p);
                dispose_tabs(vec![key]);
                next = ts.get(p).or_else(|| ts.last()).map(|t| t.key);
            }
        });
        if self.active.get_untracked() == Some(key) {
            self.active.set(next);
        }
        self.persist_tabs();
    }

    fn clear_tabs(&self) {
        let old: Vec<u64> = self.tabs.with_untracked(|ts| ts.iter().map(|t| t.key).collect());
        self.tabs.set(vec![]);
        dispose_tabs(old);
    }

    pub fn persist_tabs(&self) {
        let Some(tid) = self.workspace_id.get_untracked() else { return };
        if sync(|st| st.tabs_restored.as_ref() != Some(&tid)) {
            return;
        }
        #[derive(Serialize)]
        struct Saved {
            item: Option<String>,
            name: String,
            kind: String,
            draft: Option<RequestData>,
            rev: i64,
            active: bool,
        }
        let active = self.active.get_untracked();
        let list: Vec<Saved> = self.tabs.with_untracked(|ts| {
            ts.iter()
                // a runner's results live only as long as the page
                .filter(|t| t.kind.with_value(|k| !matches!(k, TabKind::Runner(..) | TabKind::Folder(_))))
                .map(|t| {
                    let kind = t.kind.with_value(|k| match k {
                        TabKind::Request => "r".to_string(),
                        TabKind::Collection(id) => format!("c:{id}"),
                        TabKind::Environment(id) => format!("e:{id}"),
                        TabKind::Runner(..) | TabKind::Folder(_) => String::new(),
                    });
                    Saved {
                        item: t.item_id.get_untracked(),
                        name: t.name.get_untracked(),
                        draft: (t.item_id.get_untracked().is_none() || t.dirty()).then(|| t.draft.get_untracked()).filter(|_| kind == "r"),
                        kind,
                        rev: t.rev.get_untracked(),
                        active: Some(t.key) == active,
                    }
                })
                .collect()
        });
        let json = serde_json::to_string(&list).unwrap_or_default();
        // Called after every change: skip the write when the result is the same.
        thread_local! { static LAST: RefCell<String> = const { RefCell::new(String::new()) }; }
        let key = format!("af.tabs.{tid}");
        if LAST.with(|l| *l.borrow() != format!("{key}\u{0}{json}")) {
            ls_set(&key, &json);
            LAST.with(|l| *l.borrow_mut() = format!("{key}\u{0}{json}"));
        }
    }

    fn restore_tabs(&self) {
        let Some(tid) = self.workspace_id.get_untracked() else { return };
        #[derive(Deserialize)]
        struct Saved {
            item: Option<String>,
            name: String,
            kind: String,
            draft: Option<RequestData>,
            #[serde(default)]
            rev: i64,
            active: bool,
        }
        let list: Vec<Saved> = ls_get(&format!("af.tabs.{tid}")).and_then(|s| apiferry_core::de::from_json(&s).ok()).unwrap_or_default();
        let mut tabs = vec![];
        let mut active = None;
        for s in list {
            let tab = if let Some(id) = s.kind.strip_prefix("c:") {
                if self.collection(id).is_none() {
                    continue;
                }
                self.new_tab(TabKind::Collection(id.into()), None, self.collection(id).map(|c| c.name).unwrap_or(s.name), RequestData::default(), 0)
            } else if let Some(id) = s.kind.strip_prefix("e:") {
                let Some(e) = self.envs.with_untracked(|es| es.iter().find(|e| e.id == id).cloned()) else { continue };
                self.new_tab(TabKind::Environment(id.into()), None, e.name, RequestData::default(), 0)
            } else {
                match s.item.as_ref().and_then(|id| self.item(id)) {
                    Some(it) => {
                        let ItemData::Request(req) = it.data else { continue };
                        let t = self.new_tab(TabKind::Request, Some(it.id), it.name, req.clone(), it.rev);
                        if let Some(d) = s.draft {
                            // the edit was based on revision s.rev; if a teammate saved since,
                            // saving must hit the conflict check instead of overwriting them
                            if s.rev > 0 && s.rev != it.rev && d != req {
                                t.rev.set(s.rev);
                                t.conflict.set(Some(it.updated_by.clone()));
                            }
                            t.draft.set(d);
                        }
                        t
                    }
                    None => match s.draft {
                        Some(d) => {
                            let t = self.new_tab(TabKind::Request, None, s.name, RequestData::default(), 0);
                            t.draft.set(d);
                            t
                        }
                        None => continue,
                    },
                }
            };
            if s.active {
                active = Some(tab.key);
            }
            tabs.push(tab);
        }
        let first = tabs.first().map(|t| t.key);
        let old: Vec<u64> = self.tabs.with_untracked(|ts| ts.iter().map(|t| t.key).collect());
        self.tabs.set(tabs);
        dispose_tabs(old);
        self.active.set(active.or(first));
    }

    // ---------- environments ----------

    pub fn set_env(&self, id: Option<String>) {
        if let Some(tid) = self.workspace_id.get_untracked() {
            match &id {
                Some(i) => ls_set(&format!("af.env.{tid}"), i),
                None => api::ls_del(&format!("af.env.{tid}")),
            }
        }
        self.active_env.set(id);
    }

    /// Variables visible to a tab: active environment + the request's collection.
    /// Store values as variables: in the active environment, or (with no environment
    /// selected) in the request's collection. Syncs to the team like any other save.
    pub fn set_variables(&self, item_id: Option<String>, vals: Vec<(String, String)>) {
        fn merge(list: &mut Vec<KV>, vals: &[(String, String)]) {
            for (k, v) in vals {
                match list.iter_mut().find(|x| &x.key == k) {
                    Some(x) => {
                        x.value = v.clone();
                        x.enabled = true;
                    }
                    None => list.push(KV::new(k.clone(), v.clone())),
                }
            }
        }
        let names = vals.iter().map(|(k, _)| format!("{{{{{k}}}}}")).collect::<Vec<_>>().join(", ");
        let s = *self;
        if let Some(env) = self.active_env.get_untracked().and_then(|id| self.envs.with_untracked(|es| es.iter().find(|e| e.id == id).cloned())) {
            let ch: BTreeMap<String, Option<String>> = vals.iter().map(|(k, v)| (k.clone(), Some(v.clone()))).collect();
            self.set_current(&env.id, &ch);
            s.toast(format!("Set {names} in {} (current value, on this device)", env.name));
            return;
        }
        if !self.can_edit() {
            return self.error("You can view this workspace but not change its variables.");
        }
        let Some(col) = item_id.and_then(|id| self.item(&id)).and_then(|it| self.collection(&it.collection_id)) else {
            return self.error("Select an environment (top right) to store captured values.");
        };
        let mut vars = col.variables.clone();
        merge(&mut vars, &vals);
        spawn_local(async move {
            match api::put::<Collection>(&format!("/collections/{}", col.id), &serde_json::json!({ "variables": vars, "force": true })).await {
                Ok(c) => {
                    let cn = c.name.clone();
                    s.apply(Event::CollectionUpserted { workspace_id: String::new(), collection: c });
                    s.toast(format!("Set {names} in collection {cn}"));
                }
                Err(e) => s.error(e.msg),
            }
        });
    }

    pub fn vars_for(&self, tab: &Tab) -> Vars {
        let env = self.active_env.get().and_then(|id| self.envs.with(|es| es.iter().find(|e| e.id == id).cloned())).map(|e| self.effective_env(&e));
        let col_vars = tab
            .item_id
            .get()
            .and_then(|id| self.item(&id))
            .and_then(|it| self.collection(&it.collection_id))
            .map(|c| c.variables)
            .unwrap_or_default();
        let mut v = Vars::new(env.as_deref(), &col_vars);
        for g in untrack(|| self.globals()).iter().filter(|g| g.enabled && !g.key.is_empty()) {
            v.set_default(&g.key, &g.value);
        }
        for g in self.vault().iter().filter(|g| g.enabled && !g.key.is_empty()) {
            v.set(&format!("vault:{}", g.key), &g.value);
        }
        v
    }

    // ---------- send / save ----------

    pub fn send(&self, tab: Tab) {
        if tab.draft.with_untracked(|d| crate::wsreq::is_socket(&d.method)) {
            return crate::wsreq::primary(tab);
        }
        if tab.draft.with_untracked(|d| d.method == crate::grpcreq::METHOD) {
            return crate::grpcreq::primary(tab);
        }
        if !tab.sending.get_untracked() && tab.draft.with_untracked(crate::graphql::is_subscription) {
            return crate::graphql::subscribe(tab);
        }
        if tab.sending.get_untracked() {
            return;
        }
        let draft = tab.draft.get_untracked();
        if draft.url.trim().is_empty() {
            return self.error("Enter a URL first.");
        }
        resolve::set_clock(api::now_ms() as u64);
        tab.sending.set(true);
        tab.send_id.update(|n| *n += 1);
        let s = *self;
        spawn_local(async move { s.send_async(tab, draft).await });
    }

    /// The auth a request is sent with: its own, or inherited from its folders and collection.
    pub(crate) fn auth_for(&self, item_id: Option<&str>, draft: &RequestData) -> Auth {
        match item_id.and_then(|id| self.item(id)) {
            Some(it) => match self.collection(&it.collection_id) {
                Some(col) => {
                    let items = self.items.get_untracked();
                    effective_auth(auth_chain(&draft.auth, it.parent_id.as_deref(), &items, &col))
                }
                None => effective_auth([&draft.auth]),
            },
            None => effective_auth([&draft.auth]),
        }
    }

    /// The request as Send would build it now (variables resolved, auth applied), for snippets.
    pub fn built_request(&self, tab: &Tab) -> SendRequest {
        let draft = tab.draft.get_untracked();
        let id = tab.item_id.get_untracked();
        let vars = untrack(|| self.vars_for(tab));
        build_request(&draft, &self.auth_for(id.as_deref(), &draft), &vars)
    }

    fn env_vars(&self) -> Option<Vec<KV>> {
        let e = self.active_env.get_untracked().and_then(|id| self.envs.with_untracked(|es| es.iter().find(|e| e.id == id).cloned()))?;
        Some(untrack(|| self.effective_env(&e)))
    }

    fn col_vars(&self, item_id: Option<&str>) -> Vec<KV> {
        item_id.and_then(|id| self.item(id)).and_then(|it| self.collection(&it.collection_id)).map(|c| c.variables).unwrap_or_default()
    }

    /// The scopes a script sees, as they are now.
    fn script_scopes(&self, item_id: Option<&str>, local: &BTreeMap<String, String>, data: &BTreeMap<String, String>) -> crate::scripts::VarScopes {
        use crate::scripts::kv_map;
        crate::scripts::VarScopes {
            environment: self.env_vars().as_deref().map(kv_map).unwrap_or_default(),
            collection: kv_map(&self.col_vars(item_id)),
            globals: kv_map(&self.globals()),
            local: local.clone(),
            data: data.clone(),
            vault: kv_map(&self.vault()),
        }
    }

    /// The scripts that run for a request, outermost first: collection, folders, request.
    fn script_chain(&self, item_id: Option<&str>, own: &str, pre: bool) -> Vec<(String, String)> {
        let mut out = vec![];
        if let Some(it) = item_id.and_then(|id| self.item(id)) {
            if let Some(c) = self.collection(&it.collection_id) {
                let code = if pre { c.pre_request_script } else { c.test_script };
                if !code.trim().is_empty() {
                    out.push((format!("Collection \"{}\"", c.name), code));
                }
            }
            let mut folders = vec![];
            let mut cur = it.parent_id.clone();
            while let Some(p) = cur {
                match self.item(&p) {
                    Some(f) => {
                        cur = f.parent_id.clone();
                        if let ItemData::Folder(d) = f.data {
                            let code = if pre { d.pre_request_script } else { d.test_script };
                            if !code.trim().is_empty() {
                                folders.push((format!("Folder \"{}\"", f.name), code));
                            }
                        }
                    }
                    None => break,
                }
                if folders.len() > 64 {
                    break;
                }
            }
            folders.reverse();
            out.extend(folders);
        }
        if !own.trim().is_empty() {
            out.push((String::new(), own.to_string()));
        }
        out
    }

    fn log_script(&self, phase: &str, out: &crate::scripts::ScriptOut) {
        for l in &out.logs {
            self.log(&l.level, l.text.clone(), 0);
        }
        if let Some(e) = &out.error {
            self.log("error", format!("{phase} script: {e}"), 0);
        }
    }

    /// Run one request the full Postman way: pre-request script, send, test script, keep the
    /// variables scripts set. Used by Send and by the Collection Runner.
    pub async fn execute(&self, x: Exec) -> ExecResult {
        use crate::scripts::{run, ScriptRequest, ScriptRun};
        let Exec { item_id, name, mut draft, data, iteration, iterations, quiet } = x;
        let id = item_id.as_deref();
        resolve::set_clock(api::now_ms() as u64);
        // variables of this run: data file row, then what scripts set locally (pm.variables)
        let mut local: BTreeMap<String, String> = BTreeMap::new();
        let mut result = ExecResult::default();
        let base_vars = |local: &BTreeMap<String, String>| {
            let mut v = Vars::new(self.env_vars().as_deref(), &self.col_vars(id));
            for g in self.globals().iter().filter(|g| g.enabled && !g.key.is_empty()) {
                v.set_default(&g.key, &g.value);
            }
            for (k, val) in data.iter().chain(local.iter()) {
                v.set(k, val);
            }
            v
        };

        // 1. pre-request scripts: may set variables and change the request before it is built
        let pre = self.script_chain(id, &draft.pre_request_script, true);
        if !pre.is_empty() {
            let scopes = self.script_scopes(id, &local, &data);
            let out = run(ScriptRun {
                phase: "prerequest",
                chain: pre,
                vars: &scopes,
                request: ScriptRequest { method: draft.method.clone(), url: draft.url.clone(), headers: draft.headers.clone() },
                response: None,
                request_name: &name,
                request_id: id.unwrap_or(""),
                iteration,
                iterations,
            })
            .await;
            self.log_script("Pre-request", &out);
            if let (Some(e), false) = (&out.error, quiet) {
                self.error(format!("Pre-request script: {e}"));
            }
            for (k, v) in &out.vars.local {
                match v {
                    Some(v) => { local.insert(k.clone(), v.clone()); }
                    None => { local.remove(k); }
                }
            }
            if let Some(r) = &out.request {
                draft.url = r.url.clone();
                draft.method = r.method.clone();
                draft.headers = r.headers.clone();
            }
            self.store_script_vars(id, &out.vars);
            result.script_error = out.error.clone();
            result.next = out.next.clone();
            if out.skip {
                result.skipped = true;
                self.log("info", format!("{name}: skipped by pm.execution.skipRequest()"), 0);
                result.draft = draft;
                return result;
            }
        }

        // 2. send
        let auth = self.auth_for(id, &draft);
        if let (Auth::Other { kind, .. }, false) = (&auth, quiet) {
            self.error(format!("\"{kind}\" auth isn't supported yet; sending without it."));
        }
        let vars = base_vars(&local);
        let mut req = build_request(&draft, &auth, &vars);
        // scripts after the response see the request as sent (variables filled in)
        let sent = ScriptRequest {
            method: req.method.clone(),
            url: req.url.clone(),
            headers: req.headers.iter().map(|(k, v)| KV::new(k.clone(), v.clone())).collect(),
        };
        let settings = self.settings.get_untracked();
        // the request's own Settings tab wins over the app settings
        req.insecure = draft.settings.ssl_verify.map(|v| !v).unwrap_or(settings.insecure);
        req.timeout_ms = draft.settings.timeout_ms.unwrap_or(settings.timeout_ms);
        req.net = settings.net_for(&req.url);
        result.url = req.url.clone();
        let line = format!("{} {}", req.method, req.url);
        let jar = !draft.settings.no_cookie_jar;
        let cookie_on = jar && !req.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("cookie"));
        if cookie_on {
            if let Some(c) = crate::cookies::header_for(&req.url) {
                req.headers.push(("Cookie".into(), c));
            }
        }
        let mut detail = ReqLog {
            method: req.method.clone(),
            url: req.url.clone(),
            req_headers: req.headers.clone(),
            req_body: match &req.body {
                SendBody::None => String::new(),
                SendBody::Text(t) => cap_text(t),
                SendBody::Form(f) | SendBody::Multipart(f) => f.iter().map(|(k, v)| format!("{k}: {v}")).collect::<Vec<_>>().join("\n"),
            } + &req.files.iter().map(|f| match &f.field {
                Some(k) => format!("\n{k}: [file] {}", f.file_name),
                None => format!("[file] {}", f.file_name),
            }).collect::<String>(),
            ..Default::default()
        };
        let res = api::send(req).await;
        let (text, status) = match &res {
            Ok(r) => {
                if jar {
                    crate::cookies::store_from(&result.url, &r.headers);
                }
                detail.time_ms = r.time_ms;
                detail.size = r.size;
                detail.resp_headers = r.headers.clone();
                detail.resp_body = if r.body_is_base64 { format!("(binary, {})", crate::util::fmt_size(r.size)) } else { cap_text(&r.body) };
                (format!("{line}  →  {} {} · {} ms · {}", r.status, r.status_text, r.time_ms, crate::util::fmt_size(r.size)), r.status)
            }
            Err(e) => {
                detail.error = Some(e.clone());
                (format!("{line}  →  failed: {e}"), 0)
            }
        };
        self.push_line(ConsoleLine { id: next_id(), at: api::now_ms(), level: "request".into(), text, status, detail: Some(std::sync::Arc::new(detail)) });

        // 3. post-response scripts (Postman's "tests")
        let post = self.script_chain(id, &draft.test_script, false);
        if let (Ok(r), false) = (&res, post.is_empty()) {
            let scopes = self.script_scopes(id, &local, &data);
            let out = run(ScriptRun {
                phase: "test",
                chain: post,
                vars: &scopes,
                request: sent,
                response: Some(r),
                request_name: &name,
                request_id: id.unwrap_or(""),
                iteration,
                iterations,
            })
            .await;
            self.log_script("Post-response", &out);
            if let (Some(e), false) = (&out.error, quiet) {
                self.error(format!("Post-response script: {e}"));
            }
            self.store_script_vars(id, &out.vars);
            if out.error.is_some() {
                result.script_error = out.error.clone();
            }
            if out.next.is_some() {
                result.next = out.next.clone();
            }
            result.visual = out.visual;
            result.tests = Some(out.tests);
        }
        result.response = Some(res);
        result.draft = draft;
        result
    }

    async fn send_async(&self, tab: Tab, draft: RequestData) {
        let s = *self;
        let name = tab.name.get_untracked();
        let my_send = tab.send_id.get_untracked();
        tab.tests.set(None);
        tab.visual.set(None);
        tab.example.set(None);
        let r = self.execute(Exec { item_id: tab.item_id.get_untracked(), name: name.clone(), draft, data: BTreeMap::new(), iteration: 0, iterations: 1, quiet: false }).await;
        if tab.send_id.get_untracked() != my_send {
            return; // cancelled (or a newer send started): drop this reply
        }
        let mut draft = r.draft;
        let Some(res) = r.response else {
            tab.sending.set(false);
            return;
        };
        let status = match &res {
            Ok(r) => r.status,
            Err(_) => 0,
        };
        // no-code captures (Capture tab)
        let captured: Vec<(String, String)> = match &res {
            Ok(r) => draft
                .captures
                .iter()
                .filter(|c| c.enabled && !c.var.trim().is_empty())
                .filter_map(|c| apiferry_core::capture::extract(r, &c.from).map(|v| (c.var.trim().to_string(), v)))
                .collect(),
            Err(_) => vec![],
        };
        tab.tests.set(r.tests);
        tab.visual.set(r.visual);
        if std::mem::take(&mut *tab.download.write()) {
            if let Ok(resp) = &res {
                api::download_response(&api::response_file_name(&r.url, resp), resp);
            }
        }
        tab.response.set(Some(match res {
            Ok(r) => RespState::Done(r),
            Err(e) => RespState::Failed(e),
        }));
        tab.sending.set(false);
        if !captured.is_empty() {
            s.set_variables(tab.item_id.get_untracked(), captured);
        }
        // keep localStorage small: big bodies are not worth storing in history
        if let Body::Raw { text, .. } = &mut draft.body {
            const MAX: usize = 4 * 1024;
            if text.len() > MAX {
                let mut end = MAX;
                while !text.is_char_boundary(end) {
                    end -= 1;
                }
                text.truncate(end);
            }
        }
        s.history.update(|h| {
            h.insert(0, HistoryEntry { at: api::now_ms(), name, req: draft, status });
            h.truncate(100);
        });
        ls_set(&s.history_key(), &serde_json::to_string(&s.history.get_untracked()).unwrap_or_default());
    }

    /// Save variables scripts changed, one save at a time per environment / collection, always
    /// the newest full list: saves can't arrive out of order or undo each other.
    fn queue_vars_save(&self, key: String, path: String, vars: Vec<KV>) {
        let busy = SCRIPT_SAVES.with(|m| {
            let mut m = m.borrow_mut();
            let e = m.entry(key.clone()).or_insert((false, None));
            e.1 = Some(vars);
            std::mem::replace(&mut e.0, true)
        });
        if busy {
            return; // the save in flight sends the newest list when it is back
        }
        let s = *self;
        spawn_local(async move {
            loop {
                let Some(vars) = SCRIPT_SAVES.with(|m| m.borrow_mut().get_mut(&key).and_then(|e| e.1.take())) else { break };
                let body = serde_json::json!({ "variables": vars, "force": true });
                let res = if key.starts_with("e:") {
                    api::put::<Environment>(&path, &body).await.map(|e| Event::EnvironmentUpserted { workspace_id: e.workspace_id.clone(), environment: e })
                } else {
                    api::put::<Collection>(&path, &body).await.map(|c| Event::CollectionUpserted { workspace_id: c.workspace_id.clone(), collection: c })
                };
                let last = SCRIPT_SAVES.with(|m| m.borrow().get(&key).is_none_or(|e| e.1.is_none()));
                if last {
                    SCRIPT_SAVES.with(|m| m.borrow_mut().remove(&key));
                }
                match res {
                    Ok(ev) if last => s.apply(ev),
                    Ok(_) => {}
                    Err(e) => s.error(e.msg),
                }
                if last {
                    break;
                }
            }
        });
    }

    /// Keep what a script set: environment (the selected one), collection variables, globals.
    /// Quietly, like Postman: the Console says what changed. The change shows at once (the next
    /// request of a run sees it), then is saved.
    fn store_script_vars(&self, item_id: Option<&str>, ch: &crate::scripts::VarChanges) {
        use crate::scripts::merge_into;
        if ch.is_empty() {
            return;
        }
        if !ch.vault.is_empty() {
            let mut g = self.vault();
            merge_into(&mut g, &ch.vault);
            self.set_vault(&g);
        }
        if !ch.globals.is_empty() {
            let mut g = self.globals();
            merge_into(&mut g, &ch.globals);
            self.set_globals(&g);
        }
        if !ch.environment.is_empty() {
            match self.active_env.get_untracked() {
                Some(id) => self.set_current(&id, &ch.environment),
                None => self.log("warn", "pm.environment.set: no environment is selected (top right), so nothing was stored.", 0),
            }
        }
        if !ch.collection.is_empty() {
            let col = item_id.and_then(|id| self.item(id)).and_then(|it| self.collection(&it.collection_id));
            match col {
                Some(col) if self.can_edit_col(&col.id) => {
                    let mut vars = col.variables.clone();
                    merge_into(&mut vars, &ch.collection);
                    if vars != col.variables {
                        let id = col.id.clone();
                        self.collections.update(|cs| if let Some(c) = cs.iter_mut().find(|c| c.id == id) { c.variables = vars.clone() });
                        self.queue_vars_save(format!("c:{id}"), format!("/collections/{id}"), vars);
                    }
                }
                Some(_) => self.log("warn", "pm.collectionVariables.set: you can view this workspace but not change its variables.", 0),
                None => self.log("warn", "pm.collectionVariables.set: save the request into a collection first.", 0),
            }
        }
    }

    pub fn save(&self, tab: Tab, force: bool) {
        self.save_then(tab, force, false, |_| {});
    }

    /// Save a request tab, then call `done` (true once the server has it). `auto`: nobody
    /// pressed Save, so an error says what it was about.
    fn save_then(&self, tab: Tab, force: bool, auto: bool, done: impl FnOnce(bool) + 'static) {
        self.save_then_boxed(tab, force, auto, Box::new(done))
    }

    /// One copy of the saving code for every caller (`done` boxed).
    fn save_then_boxed(&self, tab: Tab, force: bool, auto: bool, done: Box<dyn FnOnce(bool)>) {
        match tab.kind.get_value() {
            TabKind::Request => {}
            _ => return done(false),
        }
        if !self.workspace_untracked().is_some_and(|w| w.role.can_edit()) {
            self.error("You have view-only access in this workspace.");
            return done(false);
        }
        let Some(id) = tab.item_id.get_untracked() else {
            self.modal.set(Some(Modal::SaveAs { tab: tab.key }));
            return done(false);
        };
        if tab.saving.get_untracked() {
            return done(false);
        }
        tab.saving.set(true);
        let draft = tab.draft.get_untracked();
        let body = serde_json::json!({
            "data": ItemData::Request(draft.clone()),
            "base_rev": tab.rev.get_untracked(),
            "force": force,
        });
        let s = *self;
        let key = tab.key;
        spawn_local(async move {
            let ok = match api::put::<Item>(&format!("/items/{id}"), &body).await {
                Ok(item) => {
                    tab.saved.set(draft);
                    tab.rev.set(item.rev);
                    tab.conflict.set(None);
                    tab.preview.set(false);
                    s.apply(Event::ItemUpserted { workspace_id: String::new(), item });
                    s.persist_tabs();
                    true
                }
                Err(e) if e.status == 409 => {
                    // we missed their version: take it in, then let the user choose
                    if let Some(cur) = e.body.get("current").and_then(|c| apiferry_core::de::from_value::<Item>(c.clone()).ok()) {
                        let by = cur.updated_by.clone();
                        s.items.update(|is| {
                            if let Some(i) = is.iter_mut().find(|i| i.id == cur.id) {
                                *i = cur.clone();
                            }
                        });
                        if let ItemData::Request(r) = &cur.data {
                            tab.saved.set(r.clone());
                        }
                        tab.rev.set(cur.rev);
                        tab.conflict.set(Some(by));
                    } else {
                        tab.conflict.set(Some("someone".into()));
                    }
                    false
                }
                Err(e) => {
                    let open = s.tab_untracked(key);
                    match open.filter(|_| auto) {
                        Some(t) => s.error(format!("Couldn't autosave \"{}\": {}", t.name.get_untracked(), e.msg)),
                        None => s.error(e.msg),
                    }
                    false
                }
            };
            tab.saving.set(false);
            done(ok);
            // closed while this save was on its way
            if CLOSE_AFTER_SAVE.with(|c| c.borrow_mut().remove(&key)) && s.tab_untracked(key).is_some() {
                s.close_tab(key);
            }
        });
    }

    /// Use the other person's version (discard local edits).
    pub fn take_theirs(&self, tab: Tab) {
        if let Some(it) = tab.item_id.get_untracked().and_then(|id| self.item(&id)) {
            if let ItemData::Request(r) = it.data {
                tab.draft.set(r.clone());
                tab.saved.set(r);
                tab.rev.set(it.rev);
            }
        }
        tab.conflict.set(None);
    }

    pub fn save_as(&self, tab: Tab, collection_id: String, parent: Option<String>, name: String) {
        let s = *self;
        // One save at a time: a double click must not create two copies.
        if tab.saving.get_untracked() {
            return;
        }
        tab.saving.set(true);
        let draft = tab.draft.get_untracked();
        spawn_local(async move {
            let body = serde_json::json!({ "parent_id": parent, "name": name, "data": ItemData::Request(draft.clone()) });
            let res = api::post::<Item>(&format!("/collections/{collection_id}/items"), &body).await;
            tab.saving.set(false);
            match res {
                Ok(item) => {
                    tab.item_id.set(Some(item.id.clone()));
                    tab.name.set(item.name.clone());
                    tab.saved.set(draft);
                    tab.rev.set(item.rev);
                    s.expand_to(&item);
                    s.apply(Event::ItemUpserted { workspace_id: String::new(), item });
                    s.modal.set(None);
                    s.persist_tabs();
                }
                Err(e) => s.error(e.msg),
            }
        });
    }

    pub fn expand_to(&self, item: &Item) {
        let mut ids = vec![item.collection_id.clone()];
        let mut cur = item.parent_id.clone();
        while let Some(p) = cur {
            ids.push(p.clone());
            cur = self.item(&p).and_then(|i| i.parent_id);
        }
        self.expanded.update(|e| e.extend(ids));
    }

    // ---------- create / modify ----------

    pub fn create_collection(&self, name: &str) {
        let Some(tid) = self.workspace_id.get_untracked() else { return };
        let s = *self;
        let name = name.to_string();
        spawn_local(async move {
            match api::post::<Collection>(&format!("/workspaces/{tid}/collections"), &serde_json::json!({ "name": name })).await {
                Ok(c) => {
                    let id = c.id.clone();
                    s.apply(Event::CollectionUpserted { workspace_id: tid, collection: c });
                    s.expanded.update(|e| {
                        e.insert(id.clone());
                    });
                    s.modal.set(Some(Modal::Rename { kind: "collection", id, name }));
                }
                Err(e) => s.error(e.msg),
            }
        });
    }

    pub fn add_item(&self, collection_id: &str, parent: Option<String>, folder: bool) {
        let s = *self;
        let cid = collection_id.to_string();
        let (name, data) = if folder {
            ("New Folder", ItemData::Folder(FolderData::default()))
        } else {
            ("New Request", ItemData::Request(RequestData::default()))
        };
        spawn_local(async move {
            let body = serde_json::json!({ "parent_id": parent, "name": name, "data": data });
            match api::post::<Item>(&format!("/collections/{cid}/items"), &body).await {
                Ok(item) => {
                    s.expand_to(&item);
                    let id = item.id.clone();
                    s.apply(Event::ItemUpserted { workspace_id: String::new(), item });
                    if folder {
                        s.expanded.update(|e| {
                            e.insert(id.clone());
                        });
                        s.modal.set(Some(Modal::Rename { kind: "item", id, name: name.into() }));
                    } else {
                        s.open_item(&id, false);
                    }
                }
                Err(e) => s.error(e.msg),
            }
        });
    }

    pub fn rename(&self, kind: &str, id: String, name: String) {
        let s = *self;
        let kind = kind.to_string();
        spawn_local(async move {
            let res = match kind.as_str() {
                "collection" => api::put::<Collection>(&format!("/collections/{id}"), &serde_json::json!({ "name": name }))
                    .await
                    .map(|c| s.apply(Event::CollectionUpserted { workspace_id: String::new(), collection: c })),
                "env" => api::put::<Environment>(&format!("/environments/{id}"), &serde_json::json!({ "name": name }))
                    .await
                    .map(|e| s.apply(Event::EnvironmentUpserted { workspace_id: String::new(), environment: e })),
                _ => api::put::<Item>(&format!("/items/{id}"), &serde_json::json!({ "name": name }))
                    .await
                    .map(|it| s.apply(Event::ItemUpserted { workspace_id: String::new(), item: it })),
            };
            match res {
                Ok(()) => s.modal.set(None),
                Err(e) => s.error(e.msg),
            }
        });
    }

    pub fn delete(&self, what: ConfirmAction) {
        let s = *self;
        if let ConfirmAction::CloseDirtyTab(k) = what {
            self.close_tab_now(k);
            self.modal.set(None);
            return;
        }
        spawn_local(async move {
            let (path, ev) = match &what {
                ConfirmAction::DeleteCollection(id) => (format!("/collections/{id}"), Event::CollectionDeleted { workspace_id: String::new(), id: id.clone() }),
                ConfirmAction::DeleteEnv(id) => (format!("/environments/{id}"), Event::EnvironmentDeleted { workspace_id: String::new(), id: id.clone() }),
                ConfirmAction::DeleteItem(id) => {
                    let items = s.items.get_untracked();
                    let mut ids = vec![id.clone()];
                    let mut i = 0;
                    while i < ids.len() {
                        let cur = ids[i].clone();
                        ids.extend(items.iter().filter(|it| it.parent_id.as_deref() == Some(&cur)).map(|it| it.id.clone()));
                        i += 1;
                    }
                    (format!("/items/{id}"), Event::ItemsDeleted { workspace_id: String::new(), ids })
                }
                ConfirmAction::CloseDirtyTab(_) => return,
            };
            // Our own delete: its tabs close instead of showing "deleted by a teammate". Found
            // now: the server's event can arrive before its reply and unlink them.
            let gone: Vec<String> = match &ev {
                Event::ItemsDeleted { ids, .. } => ids.clone(),
                Event::CollectionDeleted { id, .. } => s.items.with_untracked(|is| is.iter().filter(|i| &i.collection_id == id).map(|i| i.id.clone()).collect()),
                _ => vec![],
            };
            let keys: Vec<u64> = s.tabs.with_untracked(|ts| ts.iter().filter(|t| t.item_id.get_untracked().is_some_and(|i| gone.contains(&i))).map(|t| t.key).collect());
            match api::del(&path).await {
                Ok(_) => {
                    let keys: Vec<u64> = keys.into_iter().filter(|k| s.tabs.with_untracked(|ts| ts.iter().any(|t| t.key == *k))).collect();
                    for k in keys {
                        s.close_tab_now(k);
                    }
                    s.apply(ev);
                    s.modal.set(None);
                }
                Err(e) => s.error(e.msg),
            }
        });
    }

    pub fn duplicate_item(&self, id: &str) {
        let s = *self;
        let id = id.to_string();
        spawn_local(async move {
            match api::post::<Vec<Item>>(&format!("/items/{id}/duplicate"), &serde_json::json!({})).await {
                Ok(items) => s.apply(Event::ItemsUpserted { workspace_id: String::new(), items }),
                Err(e) => s.error(e.msg),
            }
        });
    }

    pub fn duplicate_collection(&self, id: &str) {
        let s = *self;
        let id = id.to_string();
        spawn_local(async move {
            if let Err(e) = api::post::<Collection>(&format!("/collections/{id}/duplicate"), &serde_json::json!({})).await {
                s.error(e.msg);
            }
            // the full copy arrives over the WebSocket (CollectionImported)
        });
    }

    pub fn export(&self, kind: &str, id: &str, name: &str) {
        let s = *self;
        let path = format!("/{}/{id}/export", if kind == "env" { "environments" } else { "collections" });
        let file = format!(
            "{}.{}.json",
            name.replace(|c: char| !c.is_alphanumeric() && c != '-' && c != '_', "_"),
            if kind == "env" { "postman_environment" } else { "postman_collection" }
        );
        spawn_local(async move {
            match api::get::<serde_json::Value>(&path).await {
                Ok(v) => api::download(&file, &serde_json::to_string_pretty(&v).unwrap_or_default()),
                Err(e) => s.error(e.msg),
            }
        });
    }

    pub fn create_env(&self) {
        self.create_env_with("New Environment".into(), vec![]);
    }

    /// A new environment with these variables; one with variables becomes the active one.
    pub fn create_env_with(&self, name: String, variables: Vec<KV>) {
        let Some(tid) = self.workspace_id.get_untracked() else { return };
        let s = *self;
        spawn_local(async move {
            let select = !variables.is_empty();
            match api::post::<Environment>(&format!("/workspaces/{tid}/environments"), &serde_json::json!({ "name": name, "variables": variables })).await {
                Ok(e) => {
                    let id = e.id.clone();
                    s.apply(Event::EnvironmentUpserted { workspace_id: tid, environment: e });
                    if select {
                        s.set_env(Some(id.clone()));
                        s.modal.set(None);
                        s.toast("Environment created and selected");
                    }
                    s.panel.set(Panel::Environments);
                    s.open_env_tab(&id);
                }
                Err(e) => s.error(e.msg),
            }
        });
    }

    /// Move an item (drag & drop) before `target` or into folder/collection.
    /// The item after `id` among its siblings (for "drop below").
    pub fn next_sibling(&self, id: &str) -> Option<String> {
        let it = self.item(id)?;
        self.items.with_untracked(|is| {
            let mut v: Vec<&Item> = is.iter().filter(|i| i.collection_id == it.collection_id && i.parent_id == it.parent_id).collect();
            crate::util::sort_with(&mut v, |a, b| a.sort.total_cmp(&b.sort));
            let p = v.iter().position(|i| i.id == id)?;
            v.get(p + 1).map(|i| i.id.clone())
        })
    }

    pub fn move_item(&self, id: String, collection_id: String, parent: Option<String>, before: Option<String>) {
        let Some(it) = self.item(&id) else { return };
        let cross = it.collection_id != collection_id;
        let siblings: Vec<Item> = self.items.with_untracked(|is| {
            let mut v: Vec<Item> = is.iter().filter(|i| i.collection_id == collection_id && i.parent_id == parent && i.id != id).cloned().collect();
            crate::util::sort_with(&mut v, |a, b| a.sort.partial_cmp(&b.sort).unwrap_or(std::cmp::Ordering::Equal));
            v
        });
        let sort = match before.and_then(|b| siblings.iter().position(|s| s.id == b)) {
            Some(0) => siblings[0].sort - 1024.0,
            Some(p) => (siblings[p - 1].sort + siblings[p].sort) / 2.0,
            None => siblings.last().map(|s| s.sort + 1024.0).unwrap_or(1024.0),
        };
        let s = *self;
        if cross {
            spawn_local(async move {
                let body = serde_json::json!({ "collection_id": collection_id, "parent_id": parent, "sort": sort });
                match api::post::<Vec<Item>>(&format!("/items/{id}/move"), &body).await {
                    Ok(items) => {
                        if let Some(top) = items.iter().find(|i| i.id == id) {
                            s.expand_to(top);
                        }
                        s.apply(Event::ItemsUpserted { workspace_id: String::new(), items });
                        s.toast("Moved");
                    }
                    Err(e) => s.error(e.msg),
                }
            });
            return;
        }
        spawn_local(async move {
            match api::put::<Item>(&format!("/items/{id}"), &serde_json::json!({ "parent_id": parent, "sort": sort })).await {
                Ok(item) => {
                    s.expand_to(&item);
                    s.apply(Event::ItemUpserted { workspace_id: String::new(), item });
                }
                Err(e) => s.error(e.msg),
            }
        });
    }
}

// ---------- team updates ----------

impl Store {
    /// The admin switched Team updates on for this server.
    pub fn notices_on(&self) -> bool {
        self.me.with(|m| m.as_ref().is_some_and(|m| m.notices))
    }

    pub fn notices_on_untracked(&self) -> bool {
        self.me.with_untracked(|m| m.as_ref().is_some_and(|m| m.notices))
    }

    pub fn unread_total(&self) -> i64 {
        self.unread.with(|u| u.values().sum())
    }

    pub fn unread_in(&self, workspace_id: &str) -> i64 {
        self.unread.with(|u| u.get(workspace_id).copied().unwrap_or(0))
    }

    pub fn load_unread(&self) {
        if !self.notices_on_untracked() {
            return;
        }
        let s = *self;
        spawn_local(async move {
            if let Ok(m) = api::get::<HashMap<String, i64>>("/notices/unread").await {
                if s.unread.with_untracked(|u| *u != m) {
                    s.unread.set(m);
                }
                if s.dock_seen() {
                    s.mark_read();
                }
            }
        });
    }

    pub fn load_notices(&self) {
        let Some(wid) = self.workspace_id.get_untracked() else { return };
        if !self.notices_on_untracked() {
            return;
        }
        let s = *self;
        spawn_local(async move {
            match api::get::<NoticePage>(&format!("/workspaces/{wid}/notices")).await {
                Ok(p) => {
                    if s.workspace_id.get_untracked().as_ref() != Some(&wid) {
                        return;
                    }
                    s.notices.set(p.notices);
                    s.notices_more.set(p.more);
                    if s.dock_seen() {
                        s.mark_read();
                    }
                }
                Err(e) => s.error(e.msg),
            }
        });
    }

    /// "Show earlier": the page before the oldest post on screen.
    pub fn load_earlier(&self) {
        let Some(wid) = self.workspace_id.get_untracked() else { return };
        let Some(first) = self.notices.with_untracked(|n| n.first().map(|n| n.id)) else { return };
        let s = *self;
        spawn_local(async move {
            match api::get::<NoticePage>(&format!("/workspaces/{wid}/notices?before={first}")).await {
                Ok(p) => {
                    if s.workspace_id.get_untracked().as_ref() != Some(&wid) {
                        return;
                    }
                    s.notices_more.set(p.more);
                    s.notices.update(|v| {
                        let mut all = p.notices;
                        all.retain(|n| !v.iter().any(|x| x.id == n.id));
                        all.append(v);
                        *v = all;
                    });
                }
                Err(e) => s.error(e.msg),
            }
        });
    }

    pub fn open_dock(&self) {
        if !self.dock.get_untracked() {
            self.dock.set(true);
            ls_set("af.dock", "1");
        }
        // asking for permission needs a click: this is one
        if self.settings.with_untracked(|x| x.notify) {
            api::js_call("afNotifyAsk", &[]);
        }
        self.load_notices();
    }

    pub fn close_dock(&self) {
        self.dock.set(false);
        api::ls_del("af.dock");
        self.compose_item.set(None);
    }

    /// "Notify team" on a request: open the panel with that request attached to the next post.
    pub fn notify_about(&self, item_id: String) {
        self.compose_item.set(Some(item_id));
        self.open_dock();
    }

    /// The panel is open and the person is looking at this window.
    fn dock_seen(&self) -> bool {
        self.dock.get_untracked() && document().has_focus().unwrap_or(true)
    }

    /// Everything in the open feed has been seen: clear the badge and tell the server (once).
    pub fn mark_read(&self) {
        let Some(wid) = self.workspace_id.get_untracked() else { return };
        if self.unread.with_untracked(|u| u.contains_key(&wid)) {
            self.unread.update(|u| {
                u.remove(&wid);
            });
        }
        let Some(last) = self.notices.with_untracked(|n| n.last().map(|n| n.id)) else { return };
        thread_local! { static SENT: RefCell<(String, i64)> = const { RefCell::new((String::new(), 0)) }; }
        let known = SENT.with(|x| {
            let mut x = x.borrow_mut();
            if x.0 == wid && x.1 >= last {
                return true;
            }
            *x = (wid.clone(), last);
            false
        });
        if known {
            return;
        }
        spawn_local(async move {
            let _ = api::post::<serde_json::Value>(&format!("/workspaces/{wid}/notices/read"), &serde_json::json!({ "last_id": last })).await;
        });
    }

    pub fn post_notice(&self, body: String, item_id: Option<String>, done: impl FnOnce(bool) + 'static) {
        let Some(wid) = self.workspace_id.get_untracked() else { return done(false) };
        let s = *self;
        spawn_local(async move {
            match api::post::<Notice>(&format!("/workspaces/{wid}/notices"), &serde_json::json!({ "body": body, "item_id": item_id })).await {
                Ok(n) => {
                    s.on_notice(wid, n);
                    done(true)
                }
                Err(e) => {
                    s.error(e.msg);
                    done(false)
                }
            }
        });
    }

    pub fn delete_notice(&self, id: i64) {
        let s = *self;
        let wid = self.workspace_id.get_untracked().unwrap_or_default();
        spawn_local(async move {
            match api::del(&format!("/notices/{id}")).await {
                Ok(_) => s.on_notice_deleted(&wid, id),
                Err(e) => s.error(e.msg),
            }
        });
    }

    /// A post arrived (a teammate's, or the echo of our own).
    fn on_notice(&self, workspace_id: String, n: Notice) {
        let here = self.workspace_id.get_untracked().as_ref() == Some(&workspace_id);
        if here && self.notices.with_untracked(|v| !v.iter().any(|x| x.id == n.id)) {
            self.notices.update(|v| v.push(n.clone()));
        }
        if n.user_id == self.my_id() {
            return;
        }
        let focused = document().has_focus().unwrap_or(true);
        if here && self.dock.get_untracked() && focused {
            return self.mark_read();
        }
        self.unread.update(|u| *u.entry(workspace_id.clone()).or_insert(0) += 1);
        // Tell the person: a toast in the app; a sound and a system notification if they want them.
        let place = self.me.with_untracked(|m| m.as_ref().and_then(|m| m.workspaces.iter().find(|w| w.id == workspace_id).map(|w| w.name.clone()))).unwrap_or_default();
        let text: String = notice_text(&n).chars().take(240).collect();
        let st = self.settings.get_untracked();
        if focused {
            self.toast(format!("{} in {}: {}", n.user_name, place, text.chars().take(120).collect::<String>()));
        } else if st.notify {
            let detail = serde_json::json!({ "w": workspace_id, "i": n.item_id }).to_string();
            let (title, tag) = (format!("{} · {}", n.user_name, place), format!("af-{workspace_id}"));
            api::js_call("afNotify", &[&title, &text, &tag, &detail]);
        }
        if st.sound {
            api::js_call("afBeep", &[]);
        }
    }

    fn on_notice_deleted(&self, workspace_id: &str, id: i64) {
        if self.workspace_id.get_untracked().as_deref() == Some(workspace_id) && self.notices.with_untracked(|v| v.iter().any(|x| x.id == id)) {
            self.notices.update(|v| v.retain(|x| x.id != id));
        }
        // it may have been one of the unread ones
        if self.unread.with_untracked(|u| u.contains_key(workspace_id)) {
            self.load_unread();
        }
    }

    /// The admin switched Team updates on or off.
    pub fn on_server_settings(&self, on: bool) {
        if self.notices_on_untracked() != on {
            self.me.update(|m| {
                if let Some(m) = m {
                    m.notices = on;
                }
            });
        }
        if on {
            self.load_unread();
            if self.dock.get_untracked() {
                self.load_notices();
            }
        } else {
            self.notices.set(vec![]);
            self.unread.set(HashMap::new());
            self.compose_item.set(None);
        }
    }

    /// A system notification was clicked: go to that workspace, its updates and the request.
    pub fn open_notice_target(&self, workspace_id: String, item_id: Option<String>) {
        if !self.me.with_untracked(|m| m.as_ref().is_some_and(|m| m.workspaces.iter().any(|w| w.id == workspace_id))) {
            return;
        }
        if self.workspace_id.get_untracked().as_ref() == Some(&workspace_id) {
            if let Some(i) = item_id {
                self.open_item(&i, false);
            }
        } else {
            OPEN_AFTER_LOAD.with(|o| *o.borrow_mut() = item_id);
            self.switch_workspace(workspace_id);
        }
        self.open_dock();
    }
}

#[derive(Deserialize)]
struct NoticePage {
    notices: Vec<Notice>,
    more: bool,
}

pub fn on_unauthorized() {
    api::ls_del("af.token");
    if let Some(s) = GLOBAL.with(|g| *g.borrow()) {
        if s.me.get_untracked().is_some() {
            s.reset();
            s.error("Your session ended. Please sign in again.");
        }
    }
}

thread_local! { static TOKEN_TIMER: std::cell::Cell<Option<leptos::prelude::IntervalHandle>> = const { std::cell::Cell::new(None) }; }
