//! The app's data, as plain fields: what the web Store (crates/web/src/store.rs) holds, and the
//! same operations (open, save, send, apply a live change, move, rename...). UI code reads and
//! edits these fields directly; everything that talks to the server goes through `Net`.
use crate::net::{ApiErr, Live, Method, Net};
use crate::persist::{self, LocalVars, Servers, Settings, LOCAL};
use crate::ui::response::BodyView;
use apiferry_core::resolve::{auth_chain, build_request, effective_auth, Vars};
use apiferry_core::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

// ---------- small types ----------

#[derive(Clone, Debug, PartialEq)]
pub enum Screen {
    /// Starting "This computer" or checking a saved sign-in.
    Starting(String),
    SignIn,
    Main,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Conn {
    None,
    /// "This computer".
    Local,
    /// Files opened from the command line, in a temporary copy of "This computer".
    Scratch,
    /// A team server (its id in Servers).
    Server(String),
}

impl Conn {
    pub fn key(&self) -> String {
        match self {
            Conn::None => String::new(),
            Conn::Local => LOCAL.into(),
            Conn::Scratch => "scratch".into(),
            Conn::Server(id) => id.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignMode {
    Login,
    Register,
    Setup,
}

#[derive(Default)]
pub struct SignIn {
    pub url: String,
    pub mode: Option<SignMode>,
    pub name: String,
    pub email: String,
    pub password: String,
    /// The eye button: show the password as typed.
    pub show_password: bool,
    pub setup_code: String,
    pub otp: String,
    pub need_code: bool,
    /// /api/info of the server being signed in to.
    pub info: Option<Value>,
    pub busy: bool,
    pub err: String,
    /// "Forgot password?" on the sign-in screen.
    pub forgot: Forgot,
}

/// Forgot password, without email: ask the admins, then type the code they tell you.
#[derive(Default)]
pub struct Forgot {
    /// "Reset your password" replaces the sign-in form.
    pub open: bool,
    /// Step 2 (enter the code): after asking, or "I already have a code".
    pub have_code: bool,
    /// This person asked the admins just now (step 2 then says what happens next).
    pub asked: bool,
    pub code: String,
    pub new_password: String,
    pub confirm: String,
    pub show_password: bool,
    pub busy: bool,
    /// What went wrong (shown in red).
    pub msg: String,
    /// What the screen asked for this frame.
    pub act: Option<ForgotAct>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForgotAct {
    Ask,
    Reset,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Collections,
    Environments,
    History,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReqSection {
    Params,
    Auth,
    Headers,
    Body,
    Scripts,
    /// "Save values": no-code captures from the response into variables.
    Capture,
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RespSection {
    Body,
    Cookies,
    Headers,
    Tests,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyMode {
    Pretty,
    Raw,
    Preview,
    Visualize,
    /// A JSON array of objects as a grid.
    Table,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TabKind {
    Request,
    Environment(String),
    /// The workspace's global variables (kept on this device).
    Globals,
    /// The Collection Runner (its state is in `Tab::runner`).
    Runner,
    /// A collection's or folder's overview (the id of either). Its description and scripts
    /// are edited in `draft`, its auth in `draft.auth`, a collection's variables in `env_draft`.
    Overview(String),
}

pub struct Done {
    pub r: SendResponse,
    pub view: BodyView,
    /// The URL as sent (variables filled in), for file names.
    pub url: String,
}

pub enum Resp {
    Done(Box<Done>),
    Failed(String),
}

pub struct Tab {
    pub key: u64,
    pub kind: TabKind,
    /// The saved request this tab edits (None: not saved yet).
    pub item_id: Option<String>,
    pub name: String,
    pub draft: RequestData,
    pub saved: RequestData,
    pub rev: i64,
    pub dirty: bool,
    /// Someone else saved this request while it has unsaved changes here.
    pub conflict: Option<String>,
    /// A preview tab (dimmer title): the next single click in the sidebar replaces it.
    pub preview: bool,
    pub saving: bool,
    pub sending: bool,
    pub(crate) send_id: u64,
    pub section: ReqSection,
    pub resp_section: RespSection,
    pub resp_mode: BodyMode,
    /// Scripts sub-tab: false = Pre-request, true = Post-response.
    pub post_script: bool,
    pub response: Option<Resp>,
    /// Values the last response put into variables (captures).
    pub captured: Vec<(String, String)>,
    /// Test results of the last send (post-response scripts).
    pub tests: Vec<crate::script::TestResult>,
    /// pm.visualizer output of the last send, as text.
    pub visual: Option<String>,
    /// Environment tabs: the variables being edited.
    pub env_draft: Vec<KV>,
    pub env_saved: Vec<KV>,
    /// Runner tabs: the run's settings and results (freed with the tab).
    pub runner: Option<Box<crate::runner::Runner>>,
}

impl Tab {
    /// Call after editing `draft` (or `env_draft`): updates the unsaved dot. Editing pins a
    /// preview tab, as in Postman.
    pub fn edited(&mut self) {
        self.dirty = match self.kind {
            TabKind::Request => self.draft != self.saved,
            TabKind::Environment(_) | TabKind::Globals => self.env_draft != self.env_saved,
            TabKind::Runner => false,
            TabKind::Overview(_) => self.draft != self.saved || self.env_draft != self.env_saved,
        };
        if self.dirty {
            self.preview = false;
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct HistoryEntry {
    /// Unix ms.
    pub at: u64,
    pub name: String,
    pub req: RequestData,
    pub status: u16,
}

pub struct Toast {
    pub text: String,
    pub err: bool,
    pub until: Instant,
}

/// One line of the Console: a request that went out.
pub struct ConsoleLine {
    pub method: String,
    pub url: String,
    pub status: u16,
    pub time_ms: u64,
    pub size: u64,
    pub error: Option<String>,
    /// A line a script logged (`method` is its level, `url` its text).
    pub script: bool,
    /// What went out and came back (kept for the newest requests only).
    pub detail: Option<Box<crate::ui::console::Detail>>,
}

#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::enum_variant_names)] // every confirmation today is a delete
pub enum ConfirmAction {
    DeleteCollection(String),
    DeleteItem(String),
    DeleteEnv(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Modal {
    /// kind: "collection" | "item" | "env"
    Rename {
        kind: &'static str,
        id: String,
        name: String,
    },
    Confirm {
        title: String,
        body: String,
        action: ConfirmAction,
    },
    SaveAs {
        tab: u64,
        name: String,
        collection: Option<String>,
        parent: Option<String>,
    },
    NewCollection {
        name: String,
    },
    Settings,
    UnderTheHood,
    Shortcuts,
    /// The cookie manager (its state: `State::extras.cookies`).
    Cookies,
    /// The Import dialog (its state: `State::extras.import`).
    Import,
    /// "Unsaved changes": Save, Don't save or Cancel before closing this tab.
    Unsaved(u64),
    /// Create a text snippet (its draft: `State::extras.snippets.draft`).
    NewSnippet,
    /// A snippet, whole (read only, with Copy).
    ViewSnippet(String),
}

#[derive(Default)]
struct Sync {
    connected_once: bool,
    snap_gen: u64,
    /// Live changes that arrived while a snapshot was loading, applied after it.
    pending: Option<Vec<Event>>,
    /// Deleted ids: a late upsert for one of them is stale.
    tombstones: HashSet<String>,
    /// The workspace whose saved tabs were restored (until then nothing overwrites them).
    tabs_restored: Option<String>,
    /// When `autosave_tabs` last looked, and a hash of what it wrote (None after any other
    /// write, so the next look writes again).
    autosaved_at: Option<Instant>,
    autosaved: std::cell::Cell<Option<u64>>,
}

#[derive(Default)]
pub struct Bench {
    pub rounds: usize,
    pub queue: Vec<String>,
    pub sent: usize,
    pub waiting: Option<u64>,
    /// Position in `queue` and its length.
    pub next: usize,
    pub total: usize,
    /// Command line files still being imported.
    pub imports_left: usize,
    /// Select the first environment once the imported files are loaded.
    pub select_first_env: bool,
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn parent_key(it: &Item) -> String {
    it.parent_id.clone().unwrap_or_else(|| format!("c:{}", it.collection_id))
}

// ---------- the state ----------

pub struct State {
    pub net: Net,
    /// Back up to Git: what was done, what's waiting (gitbackup.rs).
    pub backup: crate::gitbackup::Backup,
    /// "Host a team on this PC" while it runs (host.rs).
    pub hosting: Option<apiferry_server::Hosted>,
    pub screen: Screen,
    pub conn: Conn,
    pub servers: Servers,
    pub settings: Settings,
    pub signin: SignIn,
    pub me: Option<Me>,
    pub online: bool,
    pub workspace_id: Option<String>,
    pub collections: Vec<Collection>,
    pub items: Vec<Item>,
    pub envs: Vec<Environment>,
    /// item id -> index in `items`
    pub item_ix: HashMap<String, usize>,
    /// parent key ("c:<collection>" or a folder id) -> children (indexes into `items`), in order
    pub children: HashMap<String, Vec<usize>>,
    pub active_env: Option<String>,
    pub local_vars: LocalVars,
    /// The vault: secrets kept only on this computer (`{{vault:name}}`, pm.vault).
    pub vault: Vec<KV>,
    pub vault_open: bool,
    pub trash: crate::ui::trash::Trash,
    pub tabs: Vec<Tab>,
    pub active: Option<u64>,
    pub expanded: HashSet<String>,
    pub selected: Option<String>,
    pub panel: Panel,
    pub filter: String,
    pub history: Vec<HistoryEntry>,
    pub console: Vec<ConsoleLine>,
    pub console_open: bool,
    pub toasts: Vec<Toast>,
    pub modal: Option<Modal>,
    pub loading: bool,
    pub bench: Bench,
    /// Files from the command line, imported once the scratch workspace is open.
    pub import_files: Vec<String>,
    /// Ask the URL bar to take the keyboard focus (Ctrl+L, a new tab).
    pub focus_url: bool,
    /// Ask the search box to take focus (Ctrl+K).
    pub focus_search: bool,
    /// A team update that just arrived (shown as a banner until dismissed).
    pub notice: Option<Notice>,
    /// The team server runs a newer Apiferry: the top bar offers it (update.rs).
    pub update: crate::update::Update,
    /// A web page to open in the browser on the next frame (code without the egui context).
    pub open_url: Option<String>,
    /// Team features (panels, dialogs, unread counts): empty until something opens.
    pub team: crate::team::Team,
    /// Team chat: unread counts, and the view once Chat is opened.
    pub chat: crate::chat::Chat,
    /// Values kept "Only on this device" (read once a request keeps something back).
    pub device: crate::localdata::DeviceValues,
    /// WebSocket, Socket.IO, MQTT, Server-Sent Events and gRPC connections, and GraphQL schemas, per tab.
    pub proto: crate::proto::Sessions,
    /// Code snippets, cookies, import, overview, console filters (see `extras.rs`).
    pub extras: crate::extras::Extras,
    sync: Sync,
    next_key: u64,
}

impl State {
    pub fn new(net: Net, files: Vec<String>) -> State {
        let settings = Settings::load();
        let rounds = std::env::var("APIFERRY_BENCH_ROUNDS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        State {
            net,
            screen: Screen::Starting("Starting".into()),
            conn: Conn::None,
            servers: Servers::load(),
            settings,
            backup: Default::default(),
            hosting: None,
            signin: SignIn::default(),
            me: None,
            online: false,
            workspace_id: None,
            collections: vec![],
            items: vec![],
            envs: vec![],
            item_ix: HashMap::new(),
            children: HashMap::new(),
            active_env: None,
            local_vars: LocalVars::load(),
            vault: persist::load::<Vec<apiferry_core::KV>>("vault.json")
                .into_iter()
                .map(|mut k| {
                    k.secret = true;
                    k
                })
                .collect(),
            vault_open: false,
            trash: Default::default(),
            tabs: vec![],
            active: None,
            expanded: HashSet::new(),
            selected: None,
            panel: Panel::Collections,
            filter: String::new(),
            history: vec![],
            console: vec![],
            console_open: false,
            toasts: vec![],
            modal: None,
            loading: false,
            bench: Bench {
                rounds,
                ..Default::default()
            },
            import_files: files,
            focus_url: false,
            focus_search: false,
            notice: None,
            update: Default::default(),
            open_url: None,
            team: Default::default(),
            chat: Default::default(),
            device: Default::default(),
            proto: Default::default(),
            extras: Default::default(),
            sync: Sync::default(),
            next_key: 1,
        }
    }

    fn key(&mut self) -> u64 {
        self.next_key += 1;
        self.next_key
    }

    // ---------- feedback ----------

    pub fn toast(&mut self, text: impl Into<String>) {
        self.toasts.push(Toast {
            text: text.into(),
            err: false,
            until: Instant::now() + Duration::from_millis(3000),
        });
    }

    pub fn error(&mut self, text: impl Into<String>) {
        self.toasts.push(Toast {
            text: text.into(),
            err: true,
            until: Instant::now() + Duration::from_millis(6000),
        });
    }

    // ---------- lookups ----------

    pub fn item(&self, id: &str) -> Option<&Item> {
        self.item_ix.get(id).and_then(|&i| self.items.get(i))
    }

    pub fn collection(&self, id: &str) -> Option<&Collection> {
        self.collections.iter().find(|c| c.id == id)
    }

    pub fn env(&self, id: &str) -> Option<&Environment> {
        self.envs.iter().find(|e| e.id == id)
    }

    pub fn workspace(&self) -> Option<&WorkspaceInfo> {
        let wid = self.workspace_id.as_ref()?;
        self.me.as_ref()?.workspaces.iter().find(|w| &w.id == wid)
    }

    pub fn can_edit(&self) -> bool {
        self.workspace().is_some_and(|w| w.role.can_edit())
    }

    pub fn tab(&self, key: u64) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.key == key)
    }

    pub fn tab_mut(&mut self, key: u64) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.key == key)
    }

    pub fn active_tab(&self) -> Option<&Tab> {
        self.active.and_then(|k| self.tab(k))
    }

    /// "Collection / Folder / ..." names above an item (breadcrumbs).
    pub fn path_of(&self, item_id: &str) -> Vec<String> {
        let mut names = vec![];
        let Some(it) = self.item(item_id) else { return names };
        let mut cur = it.parent_id.clone();
        let mut guard = 0;
        while let Some(pid) = cur {
            guard += 1;
            if guard > 64 {
                break;
            }
            match self.item(&pid) {
                Some(p) => {
                    names.push(p.name.clone());
                    cur = p.parent_id.clone();
                }
                None => break,
            }
        }
        names.push(self.collection(&it.collection_id).map(|c| c.name.clone()).unwrap_or_default());
        names.reverse();
        names
    }

    /// Rebuild the lookups after `items` changed.
    pub fn reindex(&mut self) {
        self.item_ix = self.items.iter().enumerate().map(|(i, it)| (it.id.clone(), i)).collect();
        let mut m: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, it) in self.items.iter().enumerate() {
            m.entry(parent_key(it)).or_default().push(i);
        }
        for v in m.values_mut() {
            // manual order, folders and requests mixed (like Postman)
            v.sort_by(|a, b| self.items[*a].sort.total_cmp(&self.items[*b].sort));
        }
        self.children = m;
    }

    // ---------- session ----------

    /// First thing after the window opens: files from the command line, the saved connection,
    /// or the sign-in screen.
    pub fn boot(&mut self) {
        if !self.import_files.is_empty() {
            return self.start_local(true);
        }
        if self.settings.host.auto && self.hosting.is_none() {
            return crate::host::start(self, true);
        }
        self.boot_connect();
    }

    /// Open what was open last (after hosting has started, when it starts with the app).
    pub fn boot_connect(&mut self) {
        match self.servers.active.clone().as_str() {
            LOCAL => self.start_local(false),
            "" => self.screen = Screen::SignIn,
            id => match self.servers.get(id).cloned() {
                Some(s) if s.token.is_some() => {
                    self.conn = Conn::Server(s.id.clone());
                    self.net.set_server(&s.url, s.token.clone());
                    self.net.set_lan(s.lan.clone());
                    self.screen = Screen::Starting(format!("Connecting to {}", host_of(&s.url)));
                    self.fetch_me();
                }
                Some(s) => {
                    self.signin.url = s.url.clone();
                    self.screen = Screen::SignIn;
                    self.check_server();
                }
                None => self.screen = Screen::SignIn,
            },
        }
    }

    /// Work on this computer (the built-in server). `scratch`: a temporary one, for files
    /// opened from the command line.
    pub fn start_local(&mut self, scratch: bool) {
        self.reset();
        self.conn = if scratch { Conn::Scratch } else { Conn::Local };
        if !scratch {
            self.servers.active = LOCAL.into();
            self.servers.save();
        }
        self.screen = Screen::Starting("Opening this computer's workspace".into());
        if scratch {
            crate::local::remove_stale_scratch();
        }
        let dir = if scratch {
            crate::local::scratch_dir()
        } else {
            crate::local::home_dir()
        };
        crate::local::start(&self.net.clone(), dir, move |st, res| match res {
            Ok((url, token)) => {
                st.net.set_server(&url, Some(token));
                st.fetch_me();
            }
            Err(e) => {
                st.screen = Screen::SignIn;
                st.signin.err = format!("Couldn't open this computer's workspace: {e}");
            }
        });
    }

    fn fetch_me(&mut self) {
        self.net.call::<Me>(Method::Get, "/me", None, |st, res| match res {
            Ok(me) => st.signed_in(me),
            Err(e) => {
                if e.status != 401 {
                    // offline or failing: say so on the sign-in screen
                    st.signin.err = e.msg;
                }
                st.screen = Screen::SignIn;
            }
        });
    }

    /// Ask a server what it offers (sign-in screen): version, first-run setup, sign-up.
    pub fn check_server(&mut self) {
        let url = normalize_url(&self.signin.url);
        if url.is_empty() {
            self.signin.err = "Enter the team server's address, for example 192.168.1.10:8080".into();
            return;
        }
        self.signin.url = url.clone();
        self.signin.busy = true;
        self.signin.err.clear();
        self.signin.info = None;
        self.net.set_server(&url, None);
        self.net.call::<Value>(Method::Get, "/info", None, |st, res| {
            st.signin.busy = false;
            match res {
                Ok(v) => {
                    let level = v.get("api").and_then(|x| x.as_u64()).unwrap_or(1);
                    if let Some(ver) = v.get("version").and_then(|x| x.as_str()) {
                        crate::update::seen(st, ver);
                    }
                    if level != crate::net::API_LEVEL {
                        st.signin.err = format!(
                            "This server runs Apiferry {}, and this app is {}. Both need the same release: update {}.",
                            v.get("version").and_then(|x| x.as_str()).unwrap_or("an older version"),
                            env!("CARGO_PKG_VERSION"),
                            if level < crate::net::API_LEVEL { "the server" } else { "this app" }
                        );
                        return;
                    }
                    st.signin.mode = Some(if v.get("needs_setup").and_then(|x| x.as_bool()) == Some(true) {
                        SignMode::Setup
                    } else {
                        SignMode::Login
                    });
                    st.signin.info = Some(v);
                }
                Err(e) => st.signin.err = format!("Can't reach an Apiferry server there. {}", e.msg),
            }
        });
    }

    /// Forgot password: ask the server's admins for a reset code.
    pub fn forgot_ask(&mut self) {
        let email = self.signin.email.trim().to_string();
        if !email.contains('@') {
            self.signin.forgot.msg = "Type the email you sign in with.".into();
            return;
        }
        self.signin.forgot.busy = true;
        self.signin.forgot.msg.clear();
        self.net
            .call::<Value>(Method::Post, "/auth/forgot", Some(json!({ "email": email })), |st, res| {
                let f = &mut st.signin.forgot;
                f.busy = false;
                match res {
                    Ok(_) => {
                        f.have_code = true;
                        f.asked = true;
                    }
                    Err(e) => f.msg = e.msg,
                }
            });
    }

    /// Forgot password: the email, the code from the admin and a new password, then sign in.
    pub fn forgot_reset(&mut self) {
        let f = &self.signin.forgot;
        let email = self.signin.email.trim().to_string();
        let problem = forgot_problem(&email, &f.code, &f.new_password, &f.confirm);
        if let Some(p) = problem {
            self.signin.forgot.msg = p.into();
            return;
        }
        let body = json!({ "email": email, "code": f.code.trim(), "password": f.new_password });
        self.signin.forgot.busy = true;
        self.signin.forgot.msg.clear();
        self.net.call::<Value>(Method::Post, "/auth/reset", Some(body), |st, res| {
            st.signin.forgot.busy = false;
            match res {
                Ok(_) => {
                    let pw = std::mem::take(&mut st.signin.forgot.new_password);
                    st.signin.forgot = Forgot::default();
                    st.signin.password = pw;
                    st.toast("Password changed");
                    st.submit_signin();
                }
                Err(e) => st.signin.forgot.msg = e.msg,
            }
        });
    }

    pub fn submit_signin(&mut self) {
        if self.signin.busy {
            return;
        }
        let f = &self.signin;
        let (path, body) = match f.mode {
            Some(SignMode::Login) => ("/auth/login", json!({ "email": f.email, "password": f.password, "code": f.otp })),
            Some(_) => (
                "/auth/register",
                json!({ "name": f.name, "email": f.email, "password": f.password, "setup_code": f.setup_code }),
            ),
            None => return self.check_server(),
        };
        self.signin.busy = true;
        self.signin.err.clear();
        self.net.call::<Value>(Method::Post, path, Some(body), |st, res| {
            st.signin.busy = false;
            match res {
                Ok(v) => {
                    let Some(token) = v.get("token").and_then(|t| t.as_str()).map(str::to_string) else {
                        st.signin.err = "The server didn't start a session.".into();
                        return;
                    };
                    let url = st.signin.url.clone();
                    let id = match st.servers.list.iter().find(|s| s.url == url) {
                        Some(s) => s.id.clone(),
                        None => {
                            let id = format!("s{}", now_ms());
                            st.servers.list.push(persist::Server {
                                id: id.clone(),
                                name: host_of(&url),
                                url: url.clone(),
                                token: None,
                                lan: None,
                            });
                            id
                        }
                    };
                    if let Some(s) = st.servers.list.iter_mut().find(|s| s.id == id) {
                        s.token = Some(token.clone());
                    }
                    st.servers.active = id.clone();
                    st.servers.save();
                    st.signin.password.clear();
                    st.signin.otp.clear();
                    st.signin.need_code = false;
                    st.conn = Conn::Server(id);
                    st.net.set_token(Some(token));
                    st.screen = Screen::Starting("Signing in".into());
                    st.fetch_me();
                }
                Err(e) => {
                    if e.body.get("need_code").and_then(|x| x.as_bool()) == Some(true) {
                        st.signin.need_code = true;
                    }
                    st.signin.err = e.msg;
                }
            }
        });
    }

    /// Open a saved server: with its sign-in when there is one, else its sign-in form.
    pub fn open_server(&mut self, id: &str) {
        let Some(s) = self.servers.get(id).cloned() else { return };
        self.reset();
        self.servers.active = s.id.clone();
        self.servers.save();
        self.signin = SignIn {
            url: s.url.clone(),
            ..Default::default()
        };
        match s.token {
            Some(t) => {
                self.conn = Conn::Server(s.id.clone());
                self.net.set_server(&s.url, Some(t));
                self.net.set_lan(s.lan.clone());
                self.screen = Screen::Starting(format!("Connecting to {}", host_of(&s.url)));
                self.fetch_me();
            }
            None => {
                self.screen = Screen::SignIn;
                self.check_server();
            }
        }
    }

    pub fn forget_server(&mut self, id: &str) {
        self.servers.list.retain(|s| s.id != id);
        if self.servers.active == id {
            self.servers.active.clear();
        }
        self.servers.save();
    }

    /// Back to the sign-in screen to add (or pick) another server.
    pub fn add_server(&mut self) {
        self.reset();
        self.servers.active.clear();
        self.servers.save();
        self.signin = SignIn::default();
        self.screen = Screen::SignIn;
    }

    pub fn signed_in(&mut self, me: Me) {
        self.history = persist::load(&self.history_file(&me.user.id));
        let saved = self.settings.workspace.get(&self.conn.key()).cloned();
        let first = me
            .workspaces
            .iter()
            .find(|w| Some(&w.id) == saved.as_ref())
            .or_else(|| me.workspaces.first())
            .map(|w| w.id.clone());
        self.me = Some(me);
        self.screen = Screen::Main;
        self.net.start_live();
        self.learn_lan();
        crate::team::load_reset_count(self);
        if let Some(w) = first {
            self.switch_workspace(w);
        }
    }

    /// Ask the server for its office-network address (kept with the server, so the next start
    /// tries it at once). An older server doesn't know the call: the public address only.
    fn learn_lan(&mut self) {
        let Conn::Server(id) = self.conn.clone() else { return };
        self.net.call::<persist::Lan>(Method::Get, "/lan", None, move |st, res| {
            let Ok(lan) = res else { return };
            if st.conn != Conn::Server(id.clone()) {
                return;
            }
            let lan = Some(lan).filter(|l| !l.urls.is_empty() && !l.key.is_empty());
            if let Some(s) = st.servers.list.iter_mut().find(|s| s.id == id) {
                if s.lan != lan {
                    s.lan = lan.clone();
                    st.servers.save();
                }
            }
            st.net.set_lan(lan);
        });
    }

    fn history_file(&self, user: &str) -> String {
        format!("history-{}-{}.json", persist::safe(&self.conn.key()), persist::safe(user))
    }

    pub fn sign_out(&mut self) {
        if matches!(self.conn, Conn::Server(_)) {
            self.net.call::<Value>(Method::Post, "/auth/logout", None, |_, _| {});
            let id = self.conn.key();
            if let Some(s) = self.servers.list.iter_mut().find(|s| s.id == id) {
                s.token = None;
            }
            let url = self.servers.get(&id).map(|s| s.url.clone()).unwrap_or_default();
            self.servers.save();
            self.reset();
            self.signin = SignIn { url, ..Default::default() };
            self.screen = Screen::SignIn;
            self.check_server();
        } else {
            self.add_server();
        }
    }

    /// The server says the session is over.
    pub fn on_unauthorized(&mut self) {
        if self.screen != Screen::Main {
            return;
        }
        match self.conn.clone() {
            Conn::Server(id) => {
                if let Some(s) = self.servers.list.iter_mut().find(|s| s.id == id) {
                    s.token = None;
                }
                self.servers.save();
                let url = self.servers.get(&id).map(|s| s.url.clone()).unwrap_or_default();
                self.reset();
                self.signin = SignIn {
                    url,
                    err: "Your session ended. Please sign in again.".into(),
                    ..Default::default()
                };
                self.screen = Screen::SignIn;
                self.check_server();
            }
            Conn::Local | Conn::Scratch => {
                let scratch = self.conn == Conn::Scratch;
                self.start_local(scratch);
            }
            Conn::None => {}
        }
    }

    /// Forget everything about the current connection (sign out, switch server).
    pub fn reset(&mut self) {
        self.persist_tabs();
        self.team = Default::default();
        self.net.set_server("", None);
        self.conn = Conn::None;
        self.me = None;
        self.online = false;
        self.workspace_id = None;
        self.collections.clear();
        self.items.clear();
        self.envs.clear();
        self.reindex();
        self.tabs.clear();
        self.active = None;
        self.modal = None;
        self.history.clear();
        self.notice = None;
        self.sync = Sync::default();
        self.loading = false;
    }

    pub fn refresh_me(&mut self) {
        self.net.call::<Me>(Method::Get, "/me", None, |st, res| {
            let Ok(me) = res else { return };
            let cur = st.workspace_id.clone();
            let still = me.workspaces.iter().any(|w| Some(&w.id) == cur.as_ref());
            let first = me.workspaces.first().map(|w| w.id.clone());
            st.me = Some(me);
            crate::team::load_reset_count(st);
            if !still {
                if let Some(f) = first {
                    if cur.is_some() {
                        st.toast("You no longer have access to that workspace.");
                    }
                    st.switch_workspace(f);
                }
            }
        });
    }

    pub fn switch_workspace(&mut self, id: String) {
        if self.workspace_id.as_ref() == Some(&id) {
            return;
        }
        self.persist_tabs();
        self.sync.tombstones.clear();
        self.sync.tabs_restored = None;
        self.modal = None;
        self.settings.workspace.insert(self.conn.key(), id.clone());
        if let Some(old) = self.workspace_id.clone() {
            // the one being left is the most recent of the others
            let recent = self.settings.recent_workspaces.entry(self.conn.key()).or_default();
            recent.retain(|r| r != &old && r != &id);
            recent.insert(0, old);
            recent.truncate(5);
        }
        self.settings.save();
        self.active_env = self.settings.env.get(&id).cloned();
        self.workspace_id = Some(id);
        self.notice = None;
        self.tabs.clear();
        self.active = None;
        self.collections.clear();
        self.items.clear();
        self.envs.clear();
        self.reindex();
        self.load_snapshot(true);
    }

    pub fn load_snapshot(&mut self, restore_tabs: bool) {
        let Some(wid) = self.workspace_id.clone() else { return };
        self.sync.snap_gen += 1;
        let generation = self.sync.snap_gen;
        self.sync.pending.get_or_insert_with(Vec::new);
        self.loading = true;
        self.net
            .call::<Snapshot>(Method::Get, &format!("/workspaces/{wid}/snapshot"), None, move |st, res| {
                if st.sync.snap_gen != generation || st.workspace_id.as_ref() != Some(&wid) {
                    return; // a newer load (or another workspace) took over
                }
                st.loading = false;
                let pending = st.sync.pending.take().unwrap_or_default();
                match res {
                    Ok(snap) => {
                        st.collections = snap.collections;
                        st.collections.sort_by_key(|c| c.name.to_lowercase());
                        st.items = snap.items;
                        st.device.overlay(&st.conn.key(), &mut st.items);
                        st.envs = snap.environments;
                        st.envs.sort_by_key(|e| e.name.to_lowercase());
                        st.reindex();
                        for ev in pending {
                            st.apply(ev);
                        }
                        if st.active_env.as_ref().is_some_and(|e| st.env(e).is_none()) {
                            st.set_env(None);
                        }
                        if restore_tabs || st.sync.tabs_restored.as_ref() != Some(&wid) {
                            st.restore_tabs();
                            st.sync.tabs_restored = Some(wid.clone());
                        } else {
                            st.after_resync();
                        }
                        if st.conn == Conn::Scratch && !st.import_files.is_empty() {
                            st.import_cli_files();
                        } else {
                            st.bench_prepare();
                        }
                    }
                    Err(e) => {
                        for ev in pending {
                            st.apply(ev);
                        }
                        st.error(e.msg)
                    }
                }
            });
    }

    /// After reloading the workspace: refresh clean tabs, keep edits, drop tabs of deleted things.
    fn after_resync(&mut self) {
        let items: Vec<Item> = self
            .tabs
            .iter()
            .filter_map(|t| t.item_id.as_ref())
            .filter_map(|id| self.item(id).cloned())
            .collect();
        for it in items {
            self.on_remote_item(&it);
        }
        self.orphan_tabs();
        let envs: HashSet<String> = self.envs.iter().map(|e| e.id.clone()).collect();
        self.close_tabs_where(|k| matches!(k, TabKind::Environment(id) if !envs.contains(id)));
        self.persist_tabs();
    }

    // ---------- live sync ----------

    pub fn on_live(&mut self, live: Live) {
        match live {
            Live::Ready => {
                self.online = true;
                // reconnected (or the snapshot came first): anything may have changed meanwhile
                let again = std::mem::replace(&mut self.sync.connected_once, true) || self.sync.tabs_restored.is_some();
                if again {
                    self.resync();
                    // the office address may have changed (a new IP from the router)
                    self.learn_lan();
                }
            }
            Live::Resync => self.resync(),
            Live::AuthFailed => self.on_unauthorized(),
            Live::Closed => self.online = false,
            Live::Event(ev) => {
                crate::team::on_event(self, &ev);
                crate::chat::on_event(self, &ev);
                let ev = match *ev {
                    Event::TeamsChanged { .. } => return self.refresh_me(),
                    Event::ServerSettings { notices } => {
                        if !notices {
                            self.notice = None;
                        }
                        return;
                    }
                    Event::NoticePosted { workspace_id, notice } => {
                        let mine = self.me.as_ref().is_some_and(|m| m.user.id == notice.user_id);
                        if self.workspace_id.as_deref() == Some(workspace_id.as_str()) && !mine {
                            self.notice = Some(notice);
                        }
                        return;
                    }
                    Event::NoticeDeleted { id, .. } => {
                        if self.notice.as_ref().is_some_and(|n| n.id == id) {
                            self.notice = None;
                        }
                        return;
                    }
                    other => other,
                };
                if ev.workspace_id() != self.workspace_id.as_deref() {
                    return;
                }
                match self.sync.pending.as_mut() {
                    Some(p) => p.push(ev),
                    None => self.apply(ev),
                }
            }
        }
    }

    fn resync(&mut self) {
        self.refresh_me();
        self.load_snapshot(false);
    }

    /// The top bar's Refresh (F5): reload the account list and the open workspace, and bring the
    /// live connection back if it dropped. Open tabs and unsaved edits stay.
    pub fn refresh(&mut self) {
        if self.screen != Screen::Main || self.workspace_id.is_none() {
            return;
        }
        if !self.online {
            self.net.start_live();
        }
        self.resync();
        self.toast("Refreshing…");
    }

    /// Apply a change (our own reply, or a teammate's, over the live connection).
    pub fn apply(&mut self, ev: Event) {
        let here = |st: &State, wid: &str| wid.is_empty() || st.workspace_id.as_deref() == Some(wid);
        match ev {
            Event::CollectionUpserted { collection, workspace_id } => {
                if self.sync.tombstones.contains(&collection.id) || !here(self, &workspace_id) || !here(self, &collection.workspace_id) {
                    return;
                }
                match self.collections.iter_mut().find(|c| c.id == collection.id) {
                    Some(c) => {
                        if collection.rev > c.rev {
                            *c = collection;
                        }
                    }
                    None => {
                        self.collections.push(collection);
                        self.collections.sort_by_key(|c| c.name.to_lowercase());
                    }
                }
            }
            Event::CollectionDeleted { id, .. } => {
                self.sync.tombstones.insert(id.clone());
                self.collections.retain(|c| c.id != id);
                self.items.retain(|i| i.collection_id != id);
                self.reindex();
                self.orphan_tabs();
            }
            Event::CollectionImported { collection, items, .. } => {
                if self.sync.tombstones.contains(&collection.id) {
                    return;
                }
                let cid = collection.id.clone();
                self.apply(Event::CollectionUpserted {
                    workspace_id: String::new(),
                    collection,
                });
                self.items.retain(|i| i.collection_id != cid);
                self.items.extend(items);
                self.reindex();
            }
            Event::ItemsUpserted { items, .. } => self.upsert_items(items),
            Event::ItemUpserted { item, .. } => self.upsert_items(vec![item]),
            Event::ItemsDeleted { ids, .. } => {
                self.sync.tombstones.extend(ids.iter().cloned());
                let set: HashSet<String> = ids.into_iter().collect();
                self.items.retain(|i| !set.contains(&i.id));
                self.reindex();
                self.orphan_tabs();
            }
            Event::EnvironmentUpserted { environment, workspace_id } => {
                if self.sync.tombstones.contains(&environment.id) || !here(self, &workspace_id) || !here(self, &environment.workspace_id) {
                    return;
                }
                let e2 = environment.clone();
                match self.envs.iter_mut().find(|e| e.id == environment.id) {
                    Some(e) => {
                        if environment.rev > e.rev {
                            *e = environment;
                        } else {
                            return;
                        }
                    }
                    None => {
                        self.envs.push(environment);
                        self.envs.sort_by_key(|e| e.name.to_lowercase());
                    }
                }
                // an open environment tab without edits follows
                for t in self.tabs.iter_mut() {
                    if t.kind == TabKind::Environment(e2.id.clone()) {
                        t.name = e2.name.clone();
                        if !t.dirty {
                            t.env_draft = e2.variables.clone();
                            t.env_saved = e2.variables.clone();
                            t.rev = e2.rev;
                        } else {
                            // someone else's change under our edits: keep the version they
                            // started from, so saving says so instead of overwriting theirs
                            let theirs = e2.variables != t.env_saved && e2.variables != t.env_draft;
                            t.env_saved = e2.variables.clone();
                            if !theirs {
                                t.rev = e2.rev;
                            }
                            t.edited();
                        }
                    }
                }
            }
            Event::EnvironmentDeleted { id, .. } => {
                self.sync.tombstones.insert(id.clone());
                self.envs.retain(|e| e.id != id);
                if self.active_env.as_ref() == Some(&id) {
                    self.set_env(None);
                }
                self.close_tabs_where(|k| *k == TabKind::Environment(id.clone()));
            }
            Event::Restored { ids, .. } => {
                for id in &ids {
                    self.sync.tombstones.remove(id);
                }
            }
            Event::TeamsChanged { .. } => self.refresh_me(),
            _ => {}
        }
    }

    /// New or newer items: store them and refresh the tabs that show them.
    fn upsert_items(&mut self, mut items: Vec<Item>) {
        self.device.overlay(&self.conn.key(), &mut items);
        let mut fresh = vec![];
        for item in items {
            if self.sync.tombstones.contains(&item.id)
                || self.sync.tombstones.contains(&item.collection_id)
                || self.collection(&item.collection_id).is_none()
            {
                continue;
            }
            match self.item_ix.get(&item.id).copied() {
                Some(i) => {
                    if item.rev > self.items[i].rev {
                        self.items[i] = item.clone();
                        fresh.push(item);
                    }
                }
                None => {
                    self.item_ix.insert(item.id.clone(), self.items.len());
                    self.items.push(item.clone());
                    fresh.push(item);
                }
            }
        }
        self.reindex();
        for it in fresh {
            self.on_remote_item(&it);
        }
    }

    /// A newer version of an item arrived: refresh clean tabs, flag edited ones.
    fn on_remote_item(&mut self, item: &Item) {
        let ItemData::Request(req) = &item.data else { return };
        for t in self.tabs.iter_mut() {
            if t.item_id.as_ref() != Some(&item.id) {
                continue;
            }
            t.name = item.name.clone();
            if t.rev >= item.rev {
                continue;
            }
            if t.dirty {
                if &t.draft != req && &t.saved != req && !t.saving {
                    t.conflict = Some(item.updated_by.clone());
                }
                t.saved = req.clone();
                t.rev = item.rev;
                t.edited();
            } else {
                t.draft = req.clone();
                t.saved = req.clone();
                t.rev = item.rev;
            }
        }
    }

    /// Tabs whose request was deleted become unsaved requests (nothing typed is lost).
    fn orphan_tabs(&mut self) {
        let gone: Vec<u64> = self
            .tabs
            .iter()
            .filter(|t| t.item_id.as_ref().is_some_and(|id| !self.item_ix.contains_key(id)))
            .map(|t| t.key)
            .collect();
        for k in gone {
            if let Some(t) = self.tab_mut(k) {
                t.item_id = None;
                t.saved = RequestData {
                    url: "\u{0}deleted".into(),
                    ..Default::default()
                };
                t.dirty = true;
                t.preview = false;
            }
        }
    }

    fn close_tabs_where(&mut self, f: impl Fn(&TabKind) -> bool) {
        let keys: Vec<u64> = self.tabs.iter().filter(|t| f(&t.kind)).map(|t| t.key).collect();
        for k in keys {
            self.close_tab_now(k);
        }
    }

    // ---------- tabs ----------

    pub(crate) fn new_tab(&mut self, kind: TabKind, item_id: Option<String>, name: String, mut req: RequestData, rev: i64) -> Tab {
        // Like Postman, the URL is the source of truth: a saved request whose Params table disagrees
        // with its query string (e.g. edited elsewhere) opens with the table rebuilt from the URL.
        if req.url.contains('?') {
            req.params = apiferry_core::resolve::params_from_url(&req.url, &req.params);
        }
        let section = if req.body != Body::None && req.params.is_empty() {
            ReqSection::Body
        } else {
            ReqSection::Params
        };
        Tab {
            key: self.key(),
            kind,
            item_id,
            name,
            draft: req.clone(),
            saved: req,
            rev,
            dirty: false,
            conflict: None,
            preview: false,
            saving: false,
            sending: false,
            send_id: 0,
            section,
            resp_section: RespSection::Body,
            resp_mode: BodyMode::Pretty,
            post_script: false,
            response: None,
            captured: vec![],
            tests: vec![],
            visual: None,
            env_draft: vec![],
            env_saved: vec![],
            runner: None,
        }
    }

    /// Single click opens a preview tab that the next single click replaces (like Postman);
    /// double click (`preview` false) opens it for good.
    pub fn open_item(&mut self, id: &str, preview: bool) {
        self.selected = Some(id.to_string());
        if let Some(t) = self.tabs.iter_mut().find(|t| t.item_id.as_deref() == Some(id)) {
            if !preview {
                t.preview = false;
            }
            self.active = Some(t.key);
            return;
        }
        let Some(it) = self.item(id).cloned() else { return };
        let ItemData::Request(req) = it.data else { return };
        let mut tab = self.new_tab(TabKind::Request, Some(it.id), it.name, req, it.rev);
        tab.preview = preview;
        self.insert_tab(tab, preview);
    }

    pub(crate) fn insert_tab(&mut self, tab: Tab, replace_preview: bool) {
        let key = tab.key;
        let pos = if replace_preview {
            self.tabs.iter().position(|t| t.preview && !t.dirty && !t.sending)
        } else {
            None
        };
        match pos {
            Some(p) => self.tabs[p] = tab,
            None => {
                let at = self
                    .active
                    .and_then(|a| self.tabs.iter().position(|t| t.key == a))
                    .map(|p| p + 1)
                    .unwrap_or(self.tabs.len());
                self.tabs.insert(at, tab);
            }
        }
        self.active = Some(key);
        self.persist_tabs();
    }

    pub fn new_request_tab(&mut self) {
        let tab = self.new_tab(TabKind::Request, None, "Untitled Request".into(), RequestData::default(), 0);
        self.insert_tab(tab, false);
        self.focus_url = true;
    }

    /// A request from History: not "unsaved" until edited.
    pub fn open_history(&mut self, i: usize) {
        let Some(h) = self.history.get(i).cloned() else { return };
        let tab = self.new_tab(TabKind::Request, None, h.name, h.req, 0);
        self.insert_tab(tab, false);
    }

    pub fn open_env_tab(&mut self, id: &str) {
        let kind = TabKind::Environment(id.to_string());
        if let Some(t) = self.tabs.iter().find(|t| t.kind == kind) {
            self.active = Some(t.key);
            return;
        }
        let Some(e) = self.env(id).cloned() else { return };
        let mut tab = self.new_tab(kind, None, e.name, RequestData::default(), e.rev);
        tab.env_draft = e.variables.clone();
        tab.env_saved = e.variables;
        self.insert_tab(tab, false);
    }

    pub fn close_tab(&mut self, key: u64) {
        let Some(t) = self.tab(key) else { return };
        if t.dirty {
            self.modal = Some(Modal::Unsaved(key));
            return;
        }
        self.close_tab_now(key);
    }

    /// Close at once. The tab's response (and its body) is freed with it.
    pub fn close_tab_now(&mut self, key: u64) {
        let Some(p) = self.tabs.iter().position(|t| t.key == key) else {
            return;
        };
        self.tabs.remove(p);
        if self.active == Some(key) {
            self.active = self.tabs.get(p).or_else(|| self.tabs.last()).map(|t| t.key);
        }
        self.persist_tabs();
    }

    pub fn close_other_tabs(&mut self, key: u64) {
        let keys: Vec<u64> = self.tabs.iter().filter(|t| t.key != key && !t.dirty).map(|t| t.key).collect();
        for k in keys {
            self.close_tab_now(k);
        }
        self.active = Some(key);
    }

    /// Move a tab (drag in the tab strip) to position `to`.
    pub fn move_tab(&mut self, key: u64, to: usize) {
        let Some(from) = self.tabs.iter().position(|t| t.key == key) else {
            return;
        };
        let t = self.tabs.remove(from);
        let to = if to > from { to - 1 } else { to }.min(self.tabs.len());
        self.tabs.insert(to, t);
        self.persist_tabs();
    }

    pub fn cycle_tab(&mut self, step: isize) {
        if self.tabs.is_empty() {
            return;
        }
        let n = self.tabs.len() as isize;
        let cur = self.active.and_then(|a| self.tabs.iter().position(|t| t.key == a)).unwrap_or(0) as isize;
        self.active = Some(self.tabs[((cur + step) % n + n) as usize % n as usize].key);
    }

    fn tabs_file(&self) -> Option<String> {
        let w = self.workspace_id.as_ref()?;
        Some(format!("tabs-{}-{}.json", persist::safe(&self.conn.key()), persist::safe(w)))
    }

    /// Every few seconds while the app is in use: keep unsaved edits on disk too, so a crash
    /// or a killed app doesn't lose them. Writes only when something changed. Returns how long
    /// until the next look is due (None: it just looked).
    pub fn autosave_tabs(&mut self) -> Option<Duration> {
        const EVERY: Duration = Duration::from_secs(3);
        if let Some(at) = self.sync.autosaved_at {
            let since = at.elapsed();
            if since < EVERY {
                return Some(EVERY - since);
            }
        }
        self.sync.autosaved_at = Some(Instant::now());
        let (file, list) = self.saved_tabs()?;
        let text = serde_json::to_string(&list).unwrap_or_default();
        let hash = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            text.hash(&mut h);
            h.finish()
        };
        if self.sync.autosaved.get() != Some(hash) {
            persist::save(&file, &list);
            self.sync.autosaved.set(Some(hash));
        }
        None
    }

    /// Keep the open tabs (and unsaved edits) on this device, per workspace.
    pub fn persist_tabs(&self) {
        if let Some((file, list)) = self.saved_tabs() {
            persist::save(&file, &list);
            self.sync.autosaved.set(None);
        }
    }

    /// The open tabs as kept on this device, and the file (None: not kept now).
    fn saved_tabs(&self) -> Option<(String, Vec<SavedTab>)> {
        let file = self.tabs_file()?;
        if self.sync.tabs_restored != self.workspace_id || self.conn == Conn::Scratch {
            return None;
        }
        let list: Vec<SavedTab> = self
            .tabs
            .iter()
            .map(|t| SavedTab {
                item: t.item_id.clone(),
                env: match &t.kind {
                    TabKind::Environment(id) => Some(id.clone()),
                    _ => None,
                },
                name: t.name.clone(),
                draft: (t.kind == TabKind::Request && (t.dirty || t.item_id.is_none())).then(|| t.draft.clone()),
                env_draft: (matches!(t.kind, TabKind::Environment(_)) && t.dirty).then(|| t.env_draft.clone()),
                rev: t.rev,
                active: self.active == Some(t.key),
                preview: t.preview,
            })
            .collect();
        Some((file, list))
    }

    fn restore_tabs(&mut self) {
        let Some(file) = self.tabs_file() else { return };
        let list: Vec<SavedTab> = persist::load(&file);
        self.tabs.clear();
        self.active = None;
        let mut active = None;
        for s in list {
            let tab = if let Some(env) = &s.env {
                let Some(e) = self.env(env).cloned() else { continue };
                let mut t = self.new_tab(TabKind::Environment(e.id.clone()), None, e.name, RequestData::default(), e.rev);
                t.env_draft = s.env_draft.clone().unwrap_or_else(|| e.variables.clone());
                t.env_saved = e.variables;
                t.edited();
                t
            } else {
                let found = s.item.as_ref().and_then(|id| self.item(id).cloned());
                match (found, s.draft) {
                    (Some(it), draft) => {
                        let ItemData::Request(req) = it.data else { continue };
                        let mut t = self.new_tab(TabKind::Request, Some(it.id), it.name, req, it.rev);
                        if let Some(d) = draft {
                            t.draft = d;
                            t.edited();
                            // someone saved a newer version since these edits began
                            if t.dirty && s.rev > 0 && it.rev > s.rev {
                                t.conflict = Some(it.updated_by);
                            }
                        }
                        t.preview = s.preview && !t.dirty;
                        t
                    }
                    (None, Some(d)) => {
                        let mut t = self.new_tab(TabKind::Request, None, s.name, RequestData::default(), 0);
                        t.draft = d;
                        t.edited();
                        t
                    }
                    (None, None) => continue,
                }
            };
            if s.active {
                active = Some(tab.key);
            }
            self.tabs.push(tab);
        }
        self.active = active.or_else(|| self.tabs.first().map(|t| t.key));
    }

    // ---------- variables ----------

    pub fn set_env(&mut self, id: Option<String>) {
        if let Some(w) = &self.workspace_id {
            match &id {
                Some(i) => self.settings.env.insert(w.clone(), i.clone()),
                None => self.settings.env.remove(w),
            };
            self.settings.save();
        }
        self.active_env = id;
    }

    /// An environment's variables as requests use them: this device's current values on top
    /// of the shared initial values.
    pub fn effective_env(&self, e: &Environment) -> Vec<KV> {
        let mut v = e.variables.clone();
        if let Some(cur) = self.local_vars.current.get(&e.id) {
            for x in v.iter_mut() {
                if let Some(c) = cur.get(&x.key) {
                    x.value = c.clone();
                }
            }
            for (k, c) in cur {
                if !v.iter().any(|x| &x.key == k) {
                    v.push(KV::new(k.clone(), c.clone()));
                }
            }
        }
        v
    }

    pub fn globals(&self) -> &[KV] {
        self.workspace_id
            .as_ref()
            .and_then(|w| self.local_vars.globals.get(w))
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }

    /// Every variable a request sees: environment, then collection, then globals.
    pub fn vars_for(&self, item_id: Option<&str>) -> Vars {
        let env = self.active_env.as_ref().and_then(|id| self.env(id)).map(|e| self.effective_env(e));
        let col_vars: &[KV] = item_id
            .and_then(|id| self.item(id))
            .and_then(|it| self.collection(&it.collection_id))
            .map(|c| c.variables.as_slice())
            .unwrap_or(&[]);
        let mut v = Vars::new(env.as_deref(), col_vars);
        if let Some(e) = self.active_env.as_ref().and_then(|id| self.env(id)) {
            v.set_initial(&e.variables);
        }
        for g in self.globals().iter().filter(|g| g.enabled && !g.key.is_empty()) {
            v.set_default(&g.key, &g.value);
        }
        v.set_vault(&self.vault);
        v
    }

    /// The auth a request is sent with: its own, or inherited from its folders and collection.
    pub fn auth_for(&self, item_id: Option<&str>, draft: &RequestData) -> Auth {
        match item_id.and_then(|id| self.item(id)) {
            Some(it) => match self.collection(&it.collection_id) {
                Some(col) => effective_auth(auth_chain(&draft.auth, it.parent_id.as_deref(), &self.items, col)),
                None => effective_auth([&draft.auth]),
            },
            None => effective_auth([&draft.auth]),
        }
    }

    /// What a collection's or folder's "Inherit auth from parent" means (its overview tab).
    pub fn inherited_auth(&self, id: &str) -> Auth {
        if self.collection(id).is_some() {
            return Auth::None;
        }
        // the folder itself with its own auth left out: its parents, then the collection
        self.auth_for(Some(id), &RequestData::default())
    }

    /// Store captured values: as current values of the active environment (this device only),
    /// else in the request's collection (saved for the team).
    fn set_variables(&mut self, item_id: Option<String>, vals: Vec<(String, String)>) {
        if let Some(env) = self.active_env.clone().filter(|e| self.env(e).is_some()) {
            let cur = self.local_vars.current.entry(env).or_default();
            for (k, v) in vals {
                cur.insert(k, v);
            }
            self.local_vars.save();
            return;
        }
        let Some(col) = item_id
            .as_deref()
            .and_then(|id| self.item(id))
            .and_then(|it| self.collection(&it.collection_id))
            .cloned()
        else {
            return self.error("Select an environment (top right) to keep values from responses.");
        };
        if !self.can_edit() {
            return;
        }
        let mut vars = col.variables.clone();
        for (k, v) in vals {
            match vars.iter_mut().find(|x| x.key == k) {
                Some(x) => {
                    x.value = v;
                    x.enabled = true;
                }
                None => vars.push(KV::new(k, v)),
            }
        }
        self.net.call::<Collection>(
            Method::Put,
            &format!("/collections/{}", col.id),
            Some(json!({ "variables": vars, "force": true })),
            |st, res| match res {
                Ok(c) => st.apply(Event::CollectionUpserted {
                    workspace_id: String::new(),
                    collection: c,
                }),
                Err(e) => st.error(e.msg),
            },
        );
    }

    // ---------- send ----------

    pub fn build(&self, key: u64) -> Option<SendRequest> {
        let t = self.tab(key)?;
        let vars = self.vars_for(t.item_id.as_deref());
        let mut req = build_request(&t.draft, &self.auth_for(t.item_id.as_deref(), &t.draft), &vars);
        let s = &t.draft.settings;
        req.insecure = !s.ssl_verify.unwrap_or(!self.settings.insecure);
        req.follow_redirects = s.follow_redirects.unwrap_or(self.settings.follow_redirects);
        req.timeout_ms = s.timeout_ms.unwrap_or(self.settings.timeout_ms);
        Some(req)
    }

    /// Send a tab's request: pre-request scripts, the request (from this PC), then the
    /// post-response scripts, all on a worker thread. `download`: save the body as a file.
    pub fn send(&mut self, key: u64, download: bool) {
        let Some(t) = self.tab(key) else { return };
        if crate::proto::Kind::of(&t.draft.method).is_some() {
            return crate::proto::primary(self, key); // connect / send a message / invoke
        }
        if t.kind != TabKind::Request || t.sending {
            return;
        }
        if t.draft.url.trim().is_empty() {
            return self.error("Enter a URL first.");
        }
        let Some(input) = self.exec_input(key) else { return };
        let method = input.req.method.clone();
        let Some(t) = self.tab_mut(key) else { return };
        t.sending = true;
        t.send_id += 1;
        let my_send = t.send_id;
        let draft = t.draft.clone();
        self.net.exec(
            move |rt| execute(rt, input),
            move |st, out| st.on_sent(key, my_send, draft, method, out, download),
        );
    }

    /// Everything a send needs, copied off the state so the worker thread owns it.
    fn exec_input(&self, key: u64) -> Option<ExecIn> {
        let t = self.tab(key)?;
        let item_id = t.item_id.as_deref();
        let auth = self.auth_for(item_id, &t.draft);
        let req = self.build(key)?;
        let env = self.active_env.as_ref().and_then(|id| self.env(id)).map(|e| self.effective_env(e));
        let col = item_id
            .and_then(|id| self.item(id))
            .and_then(|it| self.collection(&it.collection_id))
            .map(|c| c.variables.clone())
            .unwrap_or_default();
        let jar = (!t.draft.settings.no_cookie_jar).then(|| self.extras.jar());
        let hook = crate::prefs::SendHook::new(&self.settings.prefs, jar);
        Some(ExecIn {
            hook,
            pre: self.script_chain(item_id, &t.draft.pre_request_script, true),
            post: self.script_chain(item_id, &t.draft.test_script, false),
            draft: t.draft.clone(),
            auth,
            has_env: env.is_some(),
            env: env.unwrap_or_default(),
            col,
            globals: self.globals().to_vec(),
            vault: self.vault.clone(),
            name: t.name.clone(),
            id: t.item_id.clone().unwrap_or_default(),
            req,
        })
    }

    /// Scripts in Postman's order: collection, folders (outermost first), then the request.
    pub fn script_chain(&self, item_id: Option<&str>, own: &str, pre: bool) -> Vec<(String, String)> {
        let mut out = vec![];
        if let Some(it) = item_id.and_then(|id| self.item(id)) {
            if let Some(c) = self.collection(&it.collection_id) {
                let code = if pre { &c.pre_request_script } else { &c.test_script };
                if !code.trim().is_empty() {
                    out.push((format!("Collection \"{}\"", c.name), code.clone()));
                }
            }
            let mut folders = vec![];
            let mut cur = it.parent_id.clone();
            while let Some(p) = cur {
                match self.item(&p) {
                    Some(f) => {
                        if let ItemData::Folder(fd) = &f.data {
                            let code = if pre { &fd.pre_request_script } else { &fd.test_script };
                            if !code.trim().is_empty() {
                                folders.push((format!("Folder \"{}\"", f.name), code.clone()));
                            }
                        }
                        cur = f.parent_id.clone();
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

    /// Stop waiting for a response (the reply is dropped when it comes).
    pub fn cancel(&mut self, key: u64) {
        if let Some(t) = self.tab_mut(key) {
            t.send_id += 1;
            t.sending = false;
        }
    }

    fn on_sent(&mut self, key: u64, my_send: u64, mut draft: RequestData, method: String, out: ExecOut, download: bool) {
        if self.bench.waiting == Some(key) {
            self.bench.waiting = None;
        }
        let item_id = match self.tab(key) {
            Some(t) if t.send_id == my_send => t.item_id.clone(),
            _ => return, // closed, cancelled or sent again
        };
        self.log_send(&method, &out);
        self.apply_script_changes(item_id.as_deref(), &out.changes);
        if out.skipped {
            if let Some(t) = self.tab_mut(key) {
                t.sending = false;
            }
            return self.toast("A pre-request script skipped this request.");
        }
        if let Some(e) = &out.script_error {
            self.error(format!("Script error: {e}"));
        }
        let name = self.tab(key).map(|t| t.name.clone()).unwrap_or_default();
        let status = out.result.as_ref().map(|r| r.0.status).unwrap_or(0);
        let captured = match &out.result {
            Ok((r, _)) => captures(&draft, r),
            Err(_) => vec![],
        };
        if download {
            if let Ok((r, _)) = &out.result {
                match save_download(&out.url, r) {
                    Ok(p) => self.toast(format!("Saved to {p}")),
                    Err(e) => self.error(format!("Couldn't save the file: {e}")),
                }
            }
        }
        if let Some(t) = self.tab_mut(key) {
            t.sending = false;
            t.captured = captured.clone();
            t.tests = out.tests;
            t.visual = out.visual;
            t.response = Some(match out.result {
                Ok((r, view)) => {
                    t.resp_mode = view.default_mode(t.resp_mode);
                    Resp::Done(Box::new(Done { r, view, url: out.url }))
                }
                Err(e) => Resp::Failed(e),
            });
        }
        if !captured.is_empty() {
            self.set_variables(item_id, captured);
        }
        cut_body(&mut draft);
        self.history.insert(
            0,
            HistoryEntry {
                at: now_ms(),
                name,
                req: draft,
                status,
            },
        );
        self.history.truncate(100);
        if self.bench.rounds == 0 {
            self.save_history();
        }
    }

    /// One Console line per request, and what the scripts logged.
    fn log_send(&mut self, method: &str, out: &ExecOut) {
        for l in &out.logs {
            self.console.push(ConsoleLine {
                method: l.level.clone(),
                url: l.text.clone(),
                status: 0,
                time_ms: 0,
                size: 0,
                error: None,
                script: true,
                detail: None,
            });
        }
        let (status, time_ms, size, error) = match &out.result {
            Ok((r, _)) => (r.status, r.time_ms, r.size, None),
            Err(e) => (0, 0, 0, Some(e.clone())),
        };
        if !out.skipped {
            self.console.push(ConsoleLine {
                method: method.to_string(),
                url: out.url.clone(),
                status,
                time_ms,
                size,
                error,
                script: false,
                detail: Some(Box::new(crate::ui::console::Detail::new(
                    &out.sent,
                    out.result.as_ref().ok().map(|r| &r.0),
                ))),
            });
        }
        crate::ui::console::trim(&mut self.console);
    }

    /// Keep what scripts set: environment values on this device (current values), collection
    /// variables saved for the team, globals on this device.
    pub(crate) fn apply_script_changes(&mut self, item_id: Option<&str>, ch: &crate::script::VarChanges) {
        if !ch.environment.is_empty() {
            if let Some(env) = self.active_env.clone() {
                let cur = self.local_vars.current.entry(env).or_default();
                for (k, v) in &ch.environment {
                    match v {
                        Some(v) => cur.insert(k.clone(), v.clone()),
                        None => cur.remove(k),
                    };
                }
            }
        }
        if !ch.globals.is_empty() {
            if let Some(w) = self.workspace_id.clone() {
                crate::script::merge_into(self.local_vars.globals.entry(w).or_default(), &ch.globals);
            }
        }
        if !ch.environment.is_empty() || !ch.globals.is_empty() {
            self.local_vars.save();
        }
        if !ch.vault.is_empty() {
            crate::script::merge_into(&mut self.vault, &ch.vault);
            self.vault.iter_mut().for_each(|k| k.secret = true);
            persist::save("vault.json", &self.vault);
        }
        if ch.collection.is_empty() || !self.can_edit() {
            return;
        }
        let Some(col) = item_id
            .and_then(|id| self.item(id))
            .and_then(|it| self.collection(&it.collection_id))
            .cloned()
        else {
            return;
        };
        let mut vars = col.variables.clone();
        crate::script::merge_into(&mut vars, &ch.collection);
        self.net.call::<Collection>(
            Method::Put,
            &format!("/collections/{}", col.id),
            Some(json!({ "variables": vars, "force": true })),
            |st, res| match res {
                Ok(c) => st.apply(Event::CollectionUpserted {
                    workspace_id: String::new(),
                    collection: c,
                }),
                Err(e) => st.error(e.msg),
            },
        );
    }

    pub fn save_history(&self) {
        if let Some(me) = &self.me {
            if self.conn != Conn::Scratch {
                persist::save(&self.history_file(&me.user.id), &self.history);
            }
        }
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
        self.save_history();
    }

    // ---------- save ----------

    pub fn save(&mut self, key: u64, force: bool) {
        let Some(t) = self.tab(key) else { return };
        if let TabKind::Environment(id) = t.kind.clone() {
            return self.save_env(key, id);
        }
        if t.kind == TabKind::Globals {
            return crate::ui::envtab::save_globals(self, key);
        }
        if let TabKind::Overview(_) = t.kind {
            return crate::ui::collection::save(self, key);
        }
        if !self.can_edit() {
            return self.error("You can view this workspace but not change it.");
        }
        let Some(id) = t.item_id.clone() else {
            return self.ask_save_as(key);
        };
        if t.saving {
            return;
        }
        let (rev, draft) = (t.rev, t.draft.clone());
        // values kept "Only on this device" stay here; the server gets them empty
        let shared = self.device.keep(&self.conn.key(), &id, &draft);
        let body = json!({ "data": ItemData::Request(shared), "base_rev": rev, "force": force });
        if let Some(t) = self.tab_mut(key) {
            t.saving = true;
        }
        self.net
            .call::<Item>(Method::Put, &format!("/items/{id}"), Some(body), move |st, res| {
                match res {
                    Ok(item) => {
                        if let Some(t) = st.tab_mut(key) {
                            t.saved = draft;
                            t.rev = item.rev;
                            t.conflict = None;
                            t.preview = false;
                            t.saving = false;
                            t.edited();
                        }
                        st.apply(Event::ItemUpserted {
                            workspace_id: String::new(),
                            item,
                        });
                        st.persist_tabs();
                    }
                    Err(e) if e.status == 409 => {
                        // we missed their version: take it in, then let the person choose
                        let mut cur = e
                            .body
                            .get("current")
                            .and_then(|c| apiferry_core::de::from_json::<Item>(&c.to_string()).ok());
                        st.device
                            .overlay(&st.conn.key(), cur.as_mut().map(std::slice::from_mut).unwrap_or_default());
                        if let Some(cur) = &cur {
                            if let Some(&i) = st.item_ix.get(&cur.id) {
                                st.items[i] = cur.clone();
                            }
                        }
                        if let Some(t) = st.tab_mut(key) {
                            t.saving = false;
                            match cur {
                                Some(cur) => {
                                    if let ItemData::Request(r) = &cur.data {
                                        t.saved = r.clone();
                                    }
                                    t.rev = cur.rev;
                                    t.conflict = Some(cur.updated_by.clone());
                                }
                                None => t.conflict = Some("someone".into()),
                            }
                            t.edited();
                        }
                    }
                    Err(e) => {
                        if let Some(t) = st.tab_mut(key) {
                            t.saving = false;
                        }
                        st.error(e.msg)
                    }
                }
            });
    }

    pub fn ask_save_as(&mut self, key: u64) {
        let Some(t) = self.tab(key) else { return };
        if t.kind != TabKind::Request {
            return;
        }
        let collection = t
            .item_id
            .as_ref()
            .and_then(|i| self.item(i))
            .map(|i| i.collection_id.clone())
            .or_else(|| self.collections.first().map(|c| c.id.clone()));
        let parent = t.item_id.as_ref().and_then(|i| self.item(i)).and_then(|i| i.parent_id.clone());
        self.modal = Some(Modal::SaveAs {
            tab: key,
            name: t.name.clone(),
            collection,
            parent,
        });
    }

    /// Use the other person's version (drop this tab's edits).
    pub fn take_theirs(&mut self, key: u64) {
        let it = self.tab(key).and_then(|t| t.item_id.clone()).and_then(|id| self.item(&id).cloned());
        if let Some(t) = self.tab_mut(key) {
            if let Some(Item {
                data: ItemData::Request(r),
                rev,
                ..
            }) = it
            {
                t.draft = r.clone();
                t.saved = r;
                t.rev = rev;
            }
            t.conflict = None;
            t.edited();
        }
    }

    pub fn save_as(&mut self, key: u64, collection_id: String, parent: Option<String>, name: String) {
        let Some(t) = self.tab(key) else { return };
        if t.saving {
            return;
        }
        let draft = t.draft.clone();
        let (shared, _) = draft.split_private();
        let body = json!({ "parent_id": parent, "name": name, "data": ItemData::Request(shared) });
        if let Some(t) = self.tab_mut(key) {
            t.saving = true;
        }
        self.net.call::<Item>(
            Method::Post,
            &format!("/collections/{collection_id}/items"),
            Some(body),
            move |st, res| {
                if let Some(t) = st.tab_mut(key) {
                    t.saving = false;
                }
                match res {
                    Ok(item) => {
                        st.device.keep(&st.conn.key(), &item.id, &draft);
                        if let Some(t) = st.tab_mut(key) {
                            t.item_id = Some(item.id.clone());
                            t.name = item.name.clone();
                            t.saved = draft;
                            t.rev = item.rev;
                            t.preview = false;
                            t.edited();
                        }
                        st.expand_to(&item);
                        st.selected = Some(item.id.clone());
                        st.apply(Event::ItemUpserted {
                            workspace_id: String::new(),
                            item,
                        });
                        st.modal = None;
                        st.toast("Saved");
                        st.persist_tabs();
                    }
                    Err(e) => st.error(e.msg),
                }
            },
        );
    }

    fn save_env(&mut self, key: u64, id: String) {
        if !self.can_edit() {
            return self.error("You can view this workspace but not change it.");
        }
        let Some(t) = self.tab(key) else { return };
        let vars = t.env_draft.clone();
        let body = json!({ "variables": vars, "base_rev": t.rev });
        self.net
            .call::<Environment>(Method::Put, &format!("/environments/{id}"), Some(body), move |st, res| match res {
                Ok(e) => {
                    if let Some(t) = st.tab_mut(key) {
                        t.env_draft.retain(|v| !v.is_blank());
                        t.env_saved = e.variables.clone();
                        t.rev = e.rev;
                        t.edited();
                    }
                    st.apply(Event::EnvironmentUpserted {
                        workspace_id: String::new(),
                        environment: e,
                    });
                    st.toast("Saved");
                }
                Err(e) if e.status == 409 => {
                    st.error("Someone else changed this environment. Close the tab and open it again to see their version.")
                }
                Err(e) => st.error(e.msg),
            });
    }

    pub fn expand_to(&mut self, item: &Item) {
        self.expanded.insert(item.collection_id.clone());
        let mut cur = item.parent_id.clone();
        while let Some(p) = cur {
            self.expanded.insert(p.clone());
            cur = self.item(&p).and_then(|i| i.parent_id.clone());
        }
    }

    // ---------- create / change ----------

    pub fn create_collection(&mut self, name: String) {
        let Some(wid) = self.workspace_id.clone() else { return };
        self.net.call::<Collection>(
            Method::Post,
            &format!("/workspaces/{wid}/collections"),
            Some(json!({ "name": name })),
            |st, res| match res {
                Ok(c) => {
                    st.expanded.insert(c.id.clone());
                    st.apply(Event::CollectionUpserted {
                        workspace_id: String::new(),
                        collection: c,
                    });
                    st.modal = None;
                }
                Err(e) => st.error(e.msg),
            },
        );
    }

    pub fn add_item(&mut self, collection_id: &str, parent: Option<String>, folder: bool) {
        let (name, data) = if folder {
            ("New Folder", ItemData::Folder(FolderData::default()))
        } else {
            ("New Request", ItemData::Request(RequestData::default()))
        };
        let body = json!({ "parent_id": parent, "name": name, "data": data });
        self.net.call::<Item>(
            Method::Post,
            &format!("/collections/{collection_id}/items"),
            Some(body),
            move |st, res| match res {
                Ok(item) => {
                    st.expand_to(&item);
                    let id = item.id.clone();
                    st.apply(Event::ItemUpserted {
                        workspace_id: String::new(),
                        item,
                    });
                    if folder {
                        st.expanded.insert(id.clone());
                        st.modal = Some(Modal::Rename {
                            kind: "item",
                            id,
                            name: name.into(),
                        });
                    } else {
                        st.open_item(&id, false);
                        st.focus_url = true;
                    }
                }
                Err(e) => st.error(e.msg),
            },
        );
    }

    pub fn rename(&mut self, kind: &str, id: String, name: String) {
        let name = name.trim().to_string();
        if name.is_empty() {
            return self.error("Enter a name.");
        }
        let body = Some(json!({ "name": name }));
        let done = |st: &mut State, r: Result<(), ApiErr>| match r {
            Ok(()) => st.modal = None,
            Err(e) => st.error(e.msg),
        };
        match kind {
            "collection" => self
                .net
                .call::<Collection>(Method::Put, &format!("/collections/{id}"), body, move |st, r| {
                    let r = r.map(|c| {
                        st.apply(Event::CollectionUpserted {
                            workspace_id: String::new(),
                            collection: c,
                        })
                    });
                    done(st, r)
                }),
            "env" => self
                .net
                .call::<Environment>(Method::Put, &format!("/environments/{id}"), body, move |st, r| {
                    let r = r.map(|e| {
                        st.apply(Event::EnvironmentUpserted {
                            workspace_id: String::new(),
                            environment: e,
                        })
                    });
                    done(st, r)
                }),
            _ => self.net.call::<Item>(Method::Put, &format!("/items/{id}"), body, move |st, r| {
                let r = r.map(|it| {
                    st.apply(Event::ItemUpserted {
                        workspace_id: String::new(),
                        item: it,
                    })
                });
                done(st, r)
            }),
        }
    }

    pub fn confirm(&mut self, what: ConfirmAction) {
        self.modal = None;
        let (path, ev) = match &what {
            ConfirmAction::DeleteCollection(id) => (
                format!("/collections/{id}"),
                Event::CollectionDeleted {
                    workspace_id: String::new(),
                    id: id.clone(),
                },
            ),
            ConfirmAction::DeleteEnv(id) => (
                format!("/environments/{id}"),
                Event::EnvironmentDeleted {
                    workspace_id: String::new(),
                    id: id.clone(),
                },
            ),
            ConfirmAction::DeleteItem(id) => {
                let mut ids = vec![id.clone()];
                let mut i = 0;
                while i < ids.len() {
                    let cur = ids[i].clone();
                    ids.extend(
                        self.items
                            .iter()
                            .filter(|it| it.parent_id.as_deref() == Some(&cur))
                            .map(|it| it.id.clone()),
                    );
                    i += 1;
                }
                (
                    format!("/items/{id}"),
                    Event::ItemsDeleted {
                        workspace_id: String::new(),
                        ids,
                    },
                )
            }
        };
        // our own delete: its tabs close (instead of turning into unsaved requests)
        let gone: Vec<String> = match &ev {
            Event::ItemsDeleted { ids, .. } => ids.clone(),
            Event::CollectionDeleted { id, .. } => self.items.iter().filter(|i| &i.collection_id == id).map(|i| i.id.clone()).collect(),
            _ => vec![],
        };
        let keys: Vec<u64> = self
            .tabs
            .iter()
            .filter(|t| t.item_id.as_ref().is_some_and(|i| gone.contains(i)) && !t.dirty)
            .map(|t| t.key)
            .collect();
        self.net.call::<Value>(Method::Delete, &path, None, move |st, res| match res {
            Ok(_) => {
                for k in keys {
                    st.close_tab_now(k);
                }
                st.apply(ev);
            }
            Err(e) => st.error(e.msg),
        });
    }

    pub fn duplicate_item(&mut self, id: &str) {
        self.net
            .call::<Vec<Item>>(Method::Post, &format!("/items/{id}/duplicate"), None, |st, res| match res {
                Ok(items) => st.apply(Event::ItemsUpserted {
                    workspace_id: String::new(),
                    items,
                }),
                Err(e) => st.error(e.msg),
            });
    }

    pub fn duplicate_collection(&mut self, id: &str) {
        // the copy arrives over the live connection (CollectionImported)
        self.net
            .call::<Value>(Method::Post, &format!("/collections/{id}/duplicate"), None, |st, res| {
                if let Err(e) = res {
                    st.error(e.msg)
                }
            });
    }

    /// Export a collection or environment (Postman v2.1 JSON) to the Downloads folder.
    pub fn export(&mut self, kind: &str, id: &str, name: &str) {
        let path = format!("/{}/{id}/export", if kind == "env" { "environments" } else { "collections" });
        let file = format!(
            "{}.{}.json",
            name.replace(|c: char| !c.is_alphanumeric() && c != '-' && c != '_', "_"),
            if kind == "env" {
                "postman_environment"
            } else {
                "postman_collection"
            }
        );
        self.net.call::<Value>(Method::Get, &path, None, move |st, res| match res {
            Ok(v) => match write_download(&file, serde_json::to_string_pretty(&v).unwrap_or_default().as_bytes()) {
                Ok(p) => st.toast(format!("Exported to {p}")),
                Err(e) => st.error(format!("Couldn't save the file: {e}")),
            },
            Err(e) => st.error(e.msg),
        });
    }

    pub fn create_env(&mut self) {
        let Some(wid) = self.workspace_id.clone() else { return };
        self.net.call::<Environment>(
            Method::Post,
            &format!("/workspaces/{wid}/environments"),
            Some(json!({ "name": "New Environment", "variables": [] })),
            |st, res| match res {
                Ok(e) => {
                    let id = e.id.clone();
                    st.apply(Event::EnvironmentUpserted {
                        workspace_id: String::new(),
                        environment: e,
                    });
                    st.panel = Panel::Environments;
                    st.open_env_tab(&id);
                }
                Err(e) => st.error(e.msg),
            },
        );
    }

    /// The item after `id` among its siblings ("drop below").
    pub fn next_sibling(&self, id: &str) -> Option<String> {
        let it = self.item(id)?;
        let sibs = self.children.get(&parent_key(it))?;
        let p = sibs.iter().position(|&i| self.items[i].id == id)?;
        sibs.get(p + 1).map(|&i| self.items[i].id.clone())
    }

    /// Move an item (drag and drop) before `before`, or to the end of a folder / collection.
    pub fn move_item(&mut self, id: String, collection_id: String, parent: Option<String>, before: Option<String>) {
        let Some(it) = self.item(&id) else { return };
        if before.as_ref() == Some(&id) {
            return;
        }
        // never into itself
        let mut cur = parent.clone();
        while let Some(p) = cur {
            if p == id {
                return;
            }
            cur = self.item(&p).and_then(|i| i.parent_id.clone());
        }
        let cross = it.collection_id != collection_id;
        let mut sibs: Vec<&Item> = self
            .items
            .iter()
            .filter(|i| i.collection_id == collection_id && i.parent_id == parent && i.id != id)
            .collect();
        sibs.sort_by(|a, b| a.sort.total_cmp(&b.sort));
        let sort = match before.and_then(|b| sibs.iter().position(|s| s.id == b)) {
            Some(0) => sibs[0].sort - 1024.0,
            Some(p) => (sibs[p - 1].sort + sibs[p].sort) / 2.0,
            None => sibs.last().map(|s| s.sort + 1024.0).unwrap_or(1024.0),
        };
        if cross {
            let body = json!({ "collection_id": collection_id, "parent_id": parent, "sort": sort });
            self.net
                .call::<Vec<Item>>(Method::Post, &format!("/items/{id}/move"), Some(body), move |st, res| match res {
                    Ok(items) => {
                        if let Some(top) = items.iter().find(|i| i.id == id) {
                            st.expand_to(top);
                        }
                        st.apply(Event::ItemsUpserted {
                            workspace_id: String::new(),
                            items,
                        });
                        st.toast("Moved");
                    }
                    Err(e) => st.error(e.msg),
                });
            return;
        }
        let body = json!({ "parent_id": parent, "sort": sort });
        self.net
            .call::<Item>(Method::Put, &format!("/items/{id}"), Some(body), |st, res| match res {
                Ok(item) => {
                    st.expand_to(&item);
                    st.apply(Event::ItemUpserted {
                        workspace_id: String::new(),
                        item,
                    });
                }
                Err(e) => st.error(e.msg),
            });
    }

    // ---------- command line files and the benchmark ----------

    fn import_cli_files(&mut self) {
        let Some(wid) = self.workspace_id.clone() else { return };
        let files = std::mem::take(&mut self.import_files);
        let mut left = files.len();
        for f in files {
            let text = match std::fs::read_to_string(&f) {
                Ok(t) => t,
                Err(e) => {
                    self.error(format!("{f}: {e}"));
                    left -= 1;
                    continue;
                }
            };
            self.net.call::<Value>(
                Method::Post,
                &format!("/workspaces/{wid}/import"),
                Some(json!({ "text": text })),
                move |st, res| {
                    match res {
                        Ok(v) => st.toast(format!(
                            "Opened {f} ({})",
                            v.get("format").and_then(|x| x.as_str()).unwrap_or("file")
                        )),
                        Err(e) => st.error(format!("{f}: {}", e.msg)),
                    }
                    st.pending_imports_done();
                },
            );
        }
        self.bench.imports_left = left;
        if left == 0 {
            self.load_snapshot(false);
        }
    }
}

impl State {
    fn pending_imports_done(&mut self) {
        self.bench.imports_left = self.bench.imports_left.saturating_sub(1);
        if self.bench.imports_left == 0 {
            // reload, then pick the first environment, as the prototype did
            self.load_snapshot(false);
            self.bench.select_first_env = true;
        }
    }

    /// Benchmark mode (APIFERRY_BENCH_ROUNDS=n): every request in the workspace, n times.
    fn bench_prepare(&mut self) {
        if self.bench.select_first_env {
            self.bench.select_first_env = false;
            if self.active_env.is_none() {
                let first = self.envs.first().map(|e| e.id.clone());
                self.set_env(first);
            }
        }
        if self.bench.rounds == 0 || !self.bench.queue.is_empty() || self.bench.sent > 0 {
            return;
        }
        let mut order = vec![];
        let mut stack: Vec<String> = self.collections.iter().rev().map(|c| format!("c:{}", c.id)).collect();
        while let Some(k) = stack.pop() {
            if let Some(ch) = self.children.get(&k) {
                for &i in ch.iter().rev() {
                    let it = &self.items[i];
                    match it.data {
                        ItemData::Folder(_) => stack.push(it.id.clone()),
                        ItemData::Request(_) => order.push(it.id.clone()),
                    }
                }
            }
        }
        // the stack walk visits children last-first within the order pushed; keep tree order
        order.reverse();
        self.bench.queue = order;
        self.bench.total = self.bench.queue.len();
        self.bench.next = 0;
    }

    /// One step of the benchmark, called each frame: send the next request once the last is back.
    pub fn bench_step(&mut self) {
        if self.bench.rounds == 0 || self.bench.waiting.is_some() || self.bench.total == 0 || self.screen != Screen::Main {
            return;
        }
        if self.bench.next >= self.bench.total {
            self.bench.next = 0;
            self.bench.rounds -= 1;
            if self.bench.rounds == 0 {
                if let Ok(out) = std::env::var("APIFERRY_BENCH_OUT") {
                    let _ = std::fs::write(out, format!("{} sent", self.bench.sent));
                }
                return;
            }
        }
        let id = self.bench.queue[self.bench.next].clone();
        self.bench.next += 1;
        self.open_item(&id, true);
        if let Some(k) = self.active {
            if self.tab(k).is_some_and(|t| t.item_id.as_deref() == Some(id.as_str())) {
                self.bench.sent += 1;
                self.bench.waiting = Some(k);
                self.send(k, false);
                if !self.tab(k).is_some_and(|t| t.sending) {
                    self.bench.waiting = None;
                }
            }
        }
    }
}

#[derive(Serialize, Deserialize, Default)]
struct SavedTab {
    item: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    env: Option<String>,
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    draft: Option<RequestData>,
    /// An environment tab's unsaved variables.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    env_draft: Option<Vec<KV>>,
    /// The saved version `draft` started from (0: not known).
    #[serde(default)]
    rev: i64,
    #[serde(default)]
    active: bool,
    #[serde(default)]
    preview: bool,
}

/// "192.168.1.10:8080" -> "http://192.168.1.10:8080"
pub fn normalize_url(u: &str) -> String {
    let u = u.trim().trim_end_matches('/');
    if u.is_empty() {
        String::new()
    } else if u.contains("://") {
        u.to_string()
    } else {
        format!("http://{u}")
    }
}

pub fn host_of(url: &str) -> String {
    url.split("://").nth(1).unwrap_or(url).split('/').next().unwrap_or(url).to_string()
}

/// The Downloads folder (else home).
fn downloads_dir() -> std::path::PathBuf {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    if let Some(d) = std::env::var_os("XDG_DOWNLOAD_DIR") {
        return d.into();
    }
    let d = home.join("Downloads");
    if d.is_dir() {
        d
    } else {
        home
    }
}

/// Write a file into Downloads without overwriting one already there ("name (2).json").
pub fn write_download(name: &str, bytes: &[u8]) -> Result<String, String> {
    let dir = downloads_dir();
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (name.to_string(), String::new()),
    };
    let mut path = dir.join(name);
    let mut n = 2;
    while path.exists() && n < 1000 {
        path = dir.join(format!("{stem} ({n}){ext}"));
        n += 1;
    }
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    Ok(path.display().to_string())
}

/// "Send and Download" / "Save response to a file": the body as it came (binary stays binary).
pub fn save_download(url: &str, r: &SendResponse) -> Result<String, String> {
    use base64::Engine;
    let name = response_file_name(url, r);
    if r.body_is_base64 {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(&r.body)
            .map_err(|e| e.to_string())?;
        write_download(&name, &bytes)
    } else {
        write_download(&name, r.body.as_bytes())
    }
}

/// A file name for a response: Content-Disposition, else the URL's last part, else "response.<ext>".
pub fn response_file_name(url: &str, r: &SendResponse) -> String {
    let header = |n: &str| {
        r.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(n))
            .map(|(_, v)| v.as_str())
            .unwrap_or("")
    };
    let from_cd = header("content-disposition")
        .split(';')
        .map(str::trim)
        .find_map(|p| p.strip_prefix("filename="))
        .map(|f| f.trim_matches('"').to_string());
    let from_url = url
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .rsplit('/')
        .next()
        .filter(|s| s.contains('.') && s.len() < 120)
        .map(String::from);
    // a name every system accepts: no folders, no characters Windows refuses (':' would even
    // write to a hidden stream), no trailing dots or spaces, never empty
    let clean = |n: String| {
        let n: String = n
            .chars()
            .map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '_' } else { c })
            .collect();
        let n = n.trim_start().trim_end_matches(['.', ' ']);
        (!n.is_empty()).then(|| n.to_string())
    };
    from_cd.and_then(clean).or_else(|| from_url.and_then(clean)).unwrap_or_else(|| {
        let ct = header("content-type").to_lowercase();
        let ext = if ct.contains("json") {
            "json"
        } else if ct.contains("html") {
            "html"
        } else if ct.contains("xml") {
            "xml"
        } else if ct.contains("text") {
            "txt"
        } else {
            "bin"
        };
        format!("response.{ext}")
    })
}

// ---------- one send, on a worker thread ----------

/// What a send needs, owned (it runs on another thread).
pub struct ExecIn {
    /// Settings, proxy, certificates and the cookie jar the send uses.
    pub hook: crate::prefs::SendHook,
    pub req: SendRequest,
    pub draft: RequestData,
    pub auth: Auth,
    pub pre: Vec<(String, String)>,
    pub post: Vec<(String, String)>,
    pub env: Vec<KV>,
    pub has_env: bool,
    pub col: Vec<KV>,
    pub globals: Vec<KV>,
    pub vault: Vec<KV>,
    pub name: String,
    pub id: String,
}

/// What came back: the response (with its prepared view), test results, script output.
pub struct ExecOut {
    pub result: Result<(SendResponse, BodyView), String>,
    pub url: String,
    pub skipped: bool,
    pub tests: Vec<crate::script::TestResult>,
    pub visual: Option<String>,
    pub logs: Vec<crate::script::ConsoleLine>,
    pub script_error: Option<String>,
    pub changes: crate::script::VarChanges,
    /// The request as it went on the wire (for the Console).
    pub sent: SendRequest,
}

/// Run pre-request scripts, send, run post-response scripts. Blocking: call on a worker thread.
pub fn execute(rt: &tokio::runtime::Handle, x: ExecIn) -> ExecOut {
    use crate::script::{self, Phase, ScriptInfo, ScriptInput};
    let hook = x.hook;
    let send = |r: SendRequest| hook.send(rt, r);
    let info = ScriptInfo {
        request_name: x.name.clone(),
        request_id: x.id.clone(),
        iteration: 0,
        iteration_count: 1,
    };
    let mut out = ExecOut {
        result: Err(String::new()),
        url: String::new(),
        skipped: false,
        tests: vec![],
        visual: None,
        logs: vec![],
        script_error: None,
        changes: Default::default(),
        sent: SendRequest::default(),
    };
    let mut req = x.req;
    let (mut env, mut col, mut globals, mut local, mut vault) = (x.env, x.col, x.globals, vec![], x.vault);
    if !x.pre.is_empty() {
        let input = ScriptInput {
            phase: Phase::PreRequest,
            scripts: x.pre,
            request: req.clone(),
            environment: env.clone(),
            collection_vars: col.clone(),
            globals: globals.clone(),
            vault: vault.clone(),
            info: info.clone(),
            cookies: hook.script_jar(),
            ..Default::default()
        };
        let o = script::run(input, &send);
        hook.apply_jar_ops(&o.jar_ops);
        out.logs.extend(o.console);
        out.script_error = o.error;
        merge_changes(&mut out.changes, o.changes);
        (env, col, globals, local, vault) = (o.environment, o.collection_vars, o.globals, o.local, o.vault);
        if o.skip_request {
            out.skipped = true;
            return out;
        }
        req = if o.request_changed {
            o.request
        } else {
            // variables the scripts set apply to this send
            let mut vars = Vars::new(x.has_env.then_some(env.as_slice()), &col);
            for g in globals.iter().filter(|g| g.enabled && !g.key.is_empty()) {
                vars.set_default(&g.key, &g.value);
            }
            vars.set_vault(&vault);
            for l in local.iter().filter(|l| !l.key.is_empty()) {
                vars.set(&l.key, &l.value);
            }
            let mut fresh = build_request(&x.draft, &x.auth, &vars);
            (fresh.insecure, fresh.follow_redirects, fresh.timeout_ms) = (req.insecure, req.follow_redirects, req.timeout_ms);
            fresh
        };
    }
    out.url = req.url.clone();
    out.sent = req.clone();
    hook.prepare(&mut out.sent);
    let res = hook.finish(&req.url, rt.block_on(apiferry_core::engine::send(out.sent.clone())));
    if let (Ok(resp), false) = (&res, x.post.is_empty()) {
        let input = ScriptInput {
            phase: Phase::Test,
            scripts: x.post,
            request: req,
            response: Some(resp.clone()),
            environment: env,
            collection_vars: col,
            globals,
            local,
            vault,
            info,
            cookies: hook.script_jar(),
            ..Default::default()
        };
        let o = script::run(input, &send);
        hook.apply_jar_ops(&o.jar_ops);
        out.logs.extend(o.console);
        out.tests = o.tests;
        out.visual = o.visualizer.map(|v| crate::ui::response::html_to_text(&v.html));
        if o.error.is_some() {
            out.script_error = o.error;
        }
        merge_changes(&mut out.changes, o.changes);
    }
    out.result = res.map(|r| {
        let v = BodyView::build(&r);
        (r, v)
    });
    out
}

fn merge_changes(into: &mut crate::script::VarChanges, from: crate::script::VarChanges) {
    into.environment.extend(from.environment);
    into.collection.extend(from.collection);
    into.globals.extend(from.globals);
    into.local.extend(from.local);
    into.vault.extend(from.vault);
}

/// Values the no-code captures take (scripts set their own variables when they run).
fn captures(draft: &RequestData, r: &SendResponse) -> Vec<(String, String)> {
    draft
        .captures
        .iter()
        .filter(|c| c.enabled && !c.var.trim().is_empty())
        .filter_map(|c| capture::extract(r, &c.from).map(|v| (c.var.trim().to_string(), v)))
        .collect()
}

/// History keeps the request, never the response; big bodies are cut to 4 KB.
fn cut_body(draft: &mut RequestData) {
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
}

#[cfg(test)]
mod tests {
    #[test]
    fn vault_entries_resolve_in_requests() {
        let mut st = State::new(Net::default(), vec![]);
        st.vault = vec![KV::new("token", "s3cret")];
        let v = st.vars_for(None);
        assert_eq!(v.apply("Bearer {{vault:token}}"), "Bearer s3cret");
        assert!(v.lookup("vault:token").is_some_and(|i| i.secret));
    }

    #[test]
    fn opening_a_tab_takes_params_from_the_url() {
        let mut st = State::new(Net::default(), vec![]);
        let mut req = RequestData {
            url: "https://x.test/pets?limit=20".into(),
            ..Default::default()
        };
        req.params = vec![KV {
            key: "limit".into(),
            value: "10".into(),
            enabled: true,
            ..Default::default()
        }];
        let t = st.new_tab(TabKind::Request, None, "List".into(), req, 0);
        assert_eq!(t.draft.params[0].value, "20");
        assert!(!t.dirty);
    }

    use super::*;

    fn state() -> State {
        // never touch the real config folder from tests
        std::env::set_var(
            "APIFERRY_NATIVE_CONFIG",
            std::env::temp_dir().join(format!("apiferry-native-test-{}", std::process::id())),
        );
        let mut st = State::new(Net::default(), vec![]);
        st.workspace_id = Some("w".into());
        st.collections.push(Collection {
            id: "c".into(),
            workspace_id: "w".into(),
            name: "C".into(),
            description: String::new(),
            auth: Auth::None,
            variables: vec![],
            pre_request_script: String::new(),
            test_script: String::new(),
            rev: 1,
            updated_by: String::new(),
            updated_at: 0,
        });
        st
    }

    fn req_item(id: &str, parent: Option<&str>, rev: i64, url: &str) -> Item {
        Item {
            id: id.into(),
            collection_id: "c".into(),
            parent_id: parent.map(Into::into),
            name: id.into(),
            sort: 1.0,
            data: ItemData::Request(RequestData {
                url: url.into(),
                ..Default::default()
            }),
            rev,
            updated_by: "Ana".into(),
            updated_at: 0,
        }
    }

    fn upsert(st: &mut State, item: Item) {
        st.apply(Event::ItemUpserted {
            workspace_id: "w".into(),
            item,
        });
    }

    #[test]
    fn newer_items_win_and_deleted_ids_stay_deleted() {
        let mut st = state();
        upsert(&mut st, req_item("a", None, 2, "/new"));
        upsert(&mut st, req_item("a", None, 1, "/old"));
        assert!(matches!(&st.item("a").unwrap().data, ItemData::Request(r) if r.url == "/new"));
        st.apply(Event::ItemsDeleted {
            workspace_id: "w".into(),
            ids: vec!["a".into()],
        });
        upsert(&mut st, req_item("a", None, 3, "/late"));
        assert!(st.item("a").is_none());
        assert!(st.children.get("c:c").is_none_or(|v| v.is_empty()));
    }

    #[test]
    fn other_workspaces_are_ignored() {
        let mut st = state();
        st.on_live(Live::Event(Box::new(Event::ItemUpserted {
            workspace_id: "other".into(),
            item: req_item("x", None, 1, ""),
        })));
        assert!(st.item("x").is_none());
    }

    #[test]
    fn a_single_click_replaces_the_preview_tab() {
        let mut st = state();
        upsert(&mut st, req_item("a", None, 1, ""));
        upsert(&mut st, req_item("b", None, 1, ""));
        st.open_item("a", true);
        st.open_item("b", true);
        assert_eq!(st.tabs.len(), 1);
        assert_eq!(st.tabs[0].item_id.as_deref(), Some("b"));
        // editing pins it: the next click opens a second tab
        let k = st.tabs[0].key;
        let t = st.tab_mut(k).unwrap();
        t.draft.url = "/edited".into();
        t.edited();
        assert!(t.dirty && !t.preview);
        st.open_item("a", true);
        assert_eq!(st.tabs.len(), 2);
    }

    #[test]
    fn remote_changes_refresh_clean_tabs_and_flag_edited_ones() {
        let mut st = state();
        upsert(&mut st, req_item("a", None, 1, "/one"));
        upsert(&mut st, req_item("b", None, 1, "/one"));
        st.open_item("a", false);
        st.open_item("b", false);
        let kb = st.active.unwrap();
        let t = st.tab_mut(kb).unwrap();
        t.draft.url = "/mine".into();
        t.edited();
        upsert(&mut st, req_item("a", None, 2, "/theirs"));
        upsert(&mut st, req_item("b", None, 2, "/theirs"));
        let ta = st.tabs.iter().find(|t| t.item_id.as_deref() == Some("a")).unwrap();
        assert_eq!(ta.draft.url, "/theirs");
        assert!(!ta.dirty);
        let tb = st.tab(kb).unwrap();
        assert_eq!(tb.draft.url, "/mine");
        assert_eq!(tb.conflict.as_deref(), Some("Ana"));
    }

    #[test]
    fn a_deleted_request_leaves_an_unsaved_tab() {
        let mut st = state();
        upsert(&mut st, req_item("a", None, 1, "/x"));
        st.open_item("a", false);
        st.apply(Event::ItemsDeleted {
            workspace_id: "w".into(),
            ids: vec!["a".into()],
        });
        assert_eq!(st.tabs.len(), 1);
        assert!(st.tabs[0].item_id.is_none() && st.tabs[0].dirty);
    }

    #[test]
    fn auth_is_inherited_from_the_nearest_folder() {
        let mut st = state();
        st.apply(Event::ItemUpserted {
            workspace_id: "w".into(),
            item: Item {
                data: ItemData::Folder(FolderData {
                    auth: Auth::Bearer { token: "t".into() },
                    ..Default::default()
                }),
                ..req_item("f", None, 1, "")
            },
        });
        upsert(&mut st, req_item("a", Some("f"), 1, ""));
        let draft = RequestData::default();
        assert_eq!(st.auth_for(Some("a"), &draft), Auth::Bearer { token: "t".into() });
        let own = RequestData {
            auth: Auth::None,
            ..Default::default()
        };
        assert_eq!(st.auth_for(Some("a"), &own), Auth::None);
    }

    #[test]
    fn a_folder_overview_shows_the_auth_it_inherits() {
        let mut st = state();
        st.collections[0].auth = Auth::Bearer { token: "col".into() };
        let folder = |id: &str, parent: Option<&str>, auth: Auth| Item {
            data: ItemData::Folder(FolderData {
                auth,
                ..Default::default()
            }),
            ..req_item(id, parent, 1, "")
        };
        st.apply(Event::ItemUpserted {
            workspace_id: "w".into(),
            item: folder("top", None, Auth::Inherit),
        });
        st.apply(Event::ItemUpserted {
            workspace_id: "w".into(),
            item: folder(
                "mid",
                Some("top"),
                Auth::Basic {
                    username: "u".into(),
                    password: "p".into(),
                },
            ),
        });
        st.apply(Event::ItemUpserted {
            workspace_id: "w".into(),
            item: folder("low", Some("mid"), Auth::Inherit),
        });
        // a top-level folder inherits the collection's auth, a nested one its parent folder's
        assert_eq!(st.inherited_auth("top"), Auth::Bearer { token: "col".into() });
        assert!(matches!(st.inherited_auth("low"), Auth::Basic { .. }));
        // the folder's own auth doesn't count
        assert_eq!(st.inherited_auth("mid"), Auth::Bearer { token: "col".into() });
        assert_eq!(st.inherited_auth("c"), Auth::None);
    }

    #[test]
    fn unsaved_edits_reach_the_disk_without_closing_anything() {
        // a crash or a killed app (no on_exit) must not lose what was typed
        let setup = || {
            let mut st = state();
            upsert(&mut st, req_item("a", None, 1, "http://h.test/a"));
            st.envs.push(Environment {
                id: "e".into(),
                workspace_id: "w".into(),
                name: "Dev".into(),
                variables: vec![KV::new("host", "h.test")],
                rev: 1,
                updated_by: String::new(),
                updated_at: 0,
            });
            st.workspace_id = Some("w-autosave".into());
            st.sync.tabs_restored = st.workspace_id.clone();
            st
        };
        let mut st = setup();
        st.open_item("a", false);
        st.open_env_tab("e");
        for t in st.tabs.iter_mut() {
            match t.kind {
                TabKind::Request => t.draft.url.push_str("/typed"),
                _ => t.env_draft[0].value = "typed.test".into(),
            }
            t.edited();
        }
        assert!(st.autosave_tabs().is_none(), "the first look is due at once");
        assert!(st.autosave_tabs().is_some(), "then it waits a while");
        let mut again = setup();
        again.restore_tabs();
        let req = again
            .tabs
            .iter()
            .find(|t| t.kind == TabKind::Request)
            .map(|t| (t.draft.url.clone(), t.dirty));
        assert_eq!(req, Some(("http://h.test/a/typed".to_string(), true)));
        let env = again
            .tabs
            .iter()
            .find(|t| matches!(t.kind, TabKind::Environment(_)))
            .map(|t| (t.env_draft[0].value.clone(), t.dirty));
        assert_eq!(env, Some(("typed.test".to_string(), true)));
    }

    #[test]
    fn a_restored_draft_of_a_request_changed_meanwhile_is_a_conflict() {
        // saving it as is would quietly overwrite the teammate's newer version
        let setup = |rev: i64| {
            let mut st = state();
            upsert(&mut st, req_item("a", None, rev, &format!("http://h.test/v{rev}")));
            st.workspace_id = Some("w-restore-conflict".into());
            st.sync.tabs_restored = st.workspace_id.clone();
            st
        };
        let mut st = setup(1);
        st.open_item("a", false);
        if let Some(t) = st.tabs.first_mut() {
            t.draft.url = "http://h.test/mine".into();
            t.edited();
        }
        st.persist_tabs();
        let mut later = setup(2);
        later.restore_tabs();
        let t = later.tabs.first().map(|t| (t.draft.url.clone(), t.conflict.clone(), t.rev));
        assert_eq!(t, Some(("http://h.test/mine".into(), Some("Ana".into()), 2)));
        // unchanged on the server: no conflict
        let mut same = setup(1);
        same.restore_tabs();
        assert_eq!(same.tabs.first().map(|t| t.conflict.clone()), Some(None));
    }

    #[test]
    fn a_teammates_change_under_unsaved_environment_edits_isnt_overwritten() {
        let mut st = state();
        let env = |rev: i64, value: &str| Environment {
            id: "e".into(),
            workspace_id: "w".into(),
            name: "Dev".into(),
            variables: vec![KV::new("host", value)],
            rev,
            updated_by: "Ana".into(),
            updated_at: 0,
        };
        st.envs.push(env(1, "a.test"));
        st.open_env_tab("e");
        let key = st.active.unwrap_or_default();
        if let Some(t) = st.tab_mut(key) {
            t.env_draft[0].value = "mine.test".into();
            t.edited();
        }
        st.apply(Event::EnvironmentUpserted {
            workspace_id: "w".into(),
            environment: env(2, "theirs.test"),
        });
        // the save still names version 1, so the server refuses it instead of losing theirs
        let t = st.tab(key).map(|t| (t.rev, t.dirty, t.env_draft[0].value.clone()));
        assert_eq!(t, Some((1, true, "mine.test".to_string())));
        // the echo of our own save (same values) moves the version on
        if let Some(t) = st.tab_mut(key) {
            t.env_draft[0].value = "theirs.test".into();
            t.env_draft.push(KV::new("more", "1"));
            t.edited();
        }
        st.apply(Event::EnvironmentUpserted {
            workspace_id: "w".into(),
            environment: Environment {
                variables: vec![KV::new("host", "theirs.test"), KV::new("more", "1")],
                ..env(3, "")
            },
        });
        assert_eq!(st.tab(key).map(|t| (t.rev, t.dirty)), Some((3, false)));
    }

    #[test]
    fn tabs_move_and_cycle() {
        let mut st = state();
        for id in ["a", "b", "c"] {
            upsert(&mut st, req_item(id, None, 1, ""));
            st.open_item(id, false);
        }
        let keys: Vec<u64> = st.tabs.iter().map(|t| t.key).collect();
        st.move_tab(keys[2], 0);
        assert_eq!(st.tabs[0].key, keys[2]);
        st.active = Some(st.tabs[2].key);
        st.cycle_tab(1);
        assert_eq!(st.active, Some(st.tabs[0].key));
    }

    #[test]
    fn script_chain_runs_collection_then_folders_then_request() {
        let mut st = state();
        st.collections[0].pre_request_script = "col".into();
        st.apply(Event::ItemUpserted {
            workspace_id: "w".into(),
            item: Item {
                data: ItemData::Folder(FolderData {
                    pre_request_script: "folder".into(),
                    ..Default::default()
                }),
                ..req_item("f", None, 1, "")
            },
        });
        upsert(&mut st, req_item("a", Some("f"), 1, ""));
        let chain: Vec<String> = st.script_chain(Some("a"), "own", true).into_iter().map(|x| x.1).collect();
        assert_eq!(chain, ["col", "folder", "own"]);
    }

    #[test]
    fn server_addresses_get_a_scheme() {
        assert_eq!(normalize_url(" 10.0.0.2:8080/ "), "http://10.0.0.2:8080");
        assert_eq!(host_of("https://api.x.dev/a"), "api.x.dev");
    }

    #[test]
    fn response_file_names_are_safe_on_every_system() {
        let named = |cd: &str| {
            let r = SendResponse {
                headers: vec![
                    ("Content-Disposition".into(), format!("attachment; filename={cd}")),
                    ("Content-Type".into(), "application/json".into()),
                ],
                ..Default::default()
            };
            response_file_name("http://h.test/x", &r)
        };
        assert_eq!(named("\"report.json\""), "report.json");
        // empty, dots only, or characters Windows refuses (a ':' even writes a hidden stream)
        assert_eq!(named("\"\""), "response.json");
        assert_eq!(named("\"..\""), "response.json");
        assert_eq!(named("\"a:b?*.json\""), "a_b__.json");
        assert_eq!(named("\"../../evil.sh\""), ".._.._evil.sh");
        assert_eq!(named("\"name. \""), "name");
    }
}

/// What is missing before a reset code can be sent (None: ready). Shown under the form.
pub fn forgot_problem(email: &str, code: &str, password: &str, confirm: &str) -> Option<&'static str> {
    let code_len = code.chars().filter(|c| c.is_ascii_alphanumeric()).count();
    if !email.trim().contains('@') {
        Some("Type the email you sign in with.")
    } else if code_len != 6 {
        Some("The reset code has 6 letters and numbers, like K7M-P2X.")
    } else if password.chars().count() < 8 {
        Some("The new password needs 8 characters or more.")
    } else if password != confirm {
        Some("The two passwords don't match.")
    } else {
        None
    }
}

#[cfg(test)]
mod forgot_tests {
    use super::forgot_problem;

    #[test]
    fn a_reset_needs_the_email_too() {
        assert!(forgot_problem("", "FFR-9GT", "password1", "password1").unwrap().contains("email"));
        assert!(forgot_problem("a@b.c", "FFR9G", "password1", "password1")
            .unwrap()
            .contains("6 letters"));
        assert!(forgot_problem("a@b.c", "ffr 9gt", "short", "short")
            .unwrap()
            .contains("8 characters"));
        assert!(forgot_problem("a@b.c", "FFR-9GT", "password1", "password2")
            .unwrap()
            .contains("match"));
        assert_eq!(forgot_problem("a@b.c", "ffr-9gt", "password1", "password1"), None);
    }
}
