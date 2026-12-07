//! App state: the team's workspace (kept in sync over WebSocket), open tabs, UI state.
use crate::api::{self, ls_get, ls_set};
use apiferry_core::resolve::{auth_chain, build_request, effective_auth, Vars};
use apiferry_core::*;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Panel {
    Collections,
    Environments,
    History,
}

#[derive(Clone, PartialEq, Debug)]
pub enum TabKind {
    Request,
    Collection(String),
    Environment(String),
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

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Settings {
    pub insecure: bool,
    pub timeout_ms: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { insecure: false, timeout_ms: 60_000 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Modal {
    NewMenu,
    Import,
    Rename { kind: &'static str, id: String, name: String },
    Confirm { title: String, body: String, action: ConfirmAction },
    SaveAs { tab: u64 },
    Team,
    NewTeam,
    Users,
    Settings,
    Shortcuts,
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
    pub team_id: RwSignal<Option<String>>,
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
}

thread_local! {
    static GLOBAL: RefCell<Option<Store>> = const { RefCell::new(None) };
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
    last_msg: f64,
    watchdog: bool,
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
                        v.sort_by(|a, b| a.0.total_cmp(&b.0));
                        (k, v.into_iter().map(|x| x.2).collect())
                    })
                    .collect()
            })
        });
        let settings: Settings = ls_get("af.settings").and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        // History is per user (loaded on sign-in): a shared PC must not show the last person's calls.
        api::ls_del("af.history");
        let history: Vec<HistoryEntry> = vec![];
        Store {
            me: RwSignal::new(None),
            booted: RwSignal::new(false),
            team_id: RwSignal::new(None),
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

    pub fn role(&self) -> Role {
        let tid = self.team_id.get();
        self.me.with(|m| m.as_ref().and_then(|m| m.teams.iter().find(|t| Some(&t.id) == tid.as_ref()).map(|t| t.role)).unwrap_or(Role::Viewer))
    }

    pub fn can_edit(&self) -> bool {
        self.role().can_edit()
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

    fn history_key(&self) -> String {
        format!("af.history.{}", self.me.with_untracked(|m| m.as_ref().map(|m| m.user.id.clone()).unwrap_or_default()))
    }

    pub fn signed_in(&self, me: Me) {
        let key = format!("af.history.{}", me.user.id);
        self.history.set(ls_get(&key).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default());
        let saved_team = ls_get("af.team");
        let team = me
            .teams
            .iter()
            .find(|t| Some(&t.id) == saved_team.as_ref())
            .or_else(|| me.teams.first())
            .map(|t| t.id.clone());
        self.me.set(Some(me));
        if let Some(t) = team {
            self.switch_team(t);
        }
        self.connect();
        self.accept_pending_invite();
    }

    /// Signed in with an invite link pending: join that team and open it.
    pub fn accept_pending_invite(&self) {
        let Some(token) = ls_get("af.invite") else { return };
        api::ls_del("af.invite");
        let s = *self;
        spawn_local(async move {
            match api::post::<serde_json::Value>(&format!("/invite/{token}"), &serde_json::json!({})).await {
                Ok(v) => {
                    let team = v.get("team").and_then(|t| t.as_str()).unwrap_or("the team").to_string();
                    let tid = v.get("team_id").and_then(|t| t.as_str()).map(|t| t.to_string());
                    if let Ok(me) = api::get::<Me>("/me").await {
                        s.me.set(Some(me));
                    }
                    if let Some(tid) = tid {
                        s.switch_team(tid);
                    }
                    s.toast(format!("You joined {team}"));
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
        self.modal.set(None);
        self.history.set(vec![]);
        self.me.set(None);
        close_socket();
        sync(|st| *st = SyncState::default());
        self.online.set(false);
        self.team_id.set(None);
        self.active.set(None);
        self.clear_tabs();
        self.collections.set(vec![]);
        self.items.set(vec![]);
        self.envs.set(vec![]);
    }

    pub fn refresh_me(&self) {
        let s = *self;
        spawn_local(async move {
            if let Ok(me) = api::get::<Me>("/me").await {
                let cur = s.team_id.get_untracked();
                let still = me.teams.iter().any(|t| Some(&t.id) == cur.as_ref());
                let first = me.teams.first().map(|t| t.id.clone());
                if s.me.with_untracked(|m| m.as_ref() != Some(&me)) {
                    s.me.set(Some(me));
                }
                if !still {
                    if let Some(f) = first {
                        s.toast("You no longer have access to that workspace.");
                        s.switch_team(f);
                    }
                }
            }
        });
    }

    pub fn switch_team(&self, id: String) {
        if self.team_id.get_untracked().as_ref() == Some(&id) {
            return;
        }
        self.persist_tabs();
        self.modal.set(None);
        ls_set("af.team", &id);
        self.team_id.set(Some(id.clone()));
        self.clear_tabs();
        self.active.set(None);
        self.collections.set(vec![]);
        self.items.set(vec![]);
        self.envs.set(vec![]);
        self.active_env.set(ls_get(&format!("af.env.{id}")));
        self.load_snapshot(true);
    }

    pub fn load_snapshot(&self, restore_tabs: bool) {
        let Some(tid) = self.team_id.get_untracked() else { return };
        let generation = sync(|st| {
            st.snap_gen += 1;
            // keep events that arrive meanwhile; they may be newer than the snapshot
            st.pending.get_or_insert_with(Vec::new);
            st.snap_gen
        });
        let s = *self;
        spawn_local(async move {
            let res = api::get::<Snapshot>(&format!("/teams/{tid}/snapshot")).await;
            if sync(|st| st.snap_gen) != generation || s.team_id.get_untracked().as_ref() != Some(&tid) {
                return; // a newer request (or another team) superseded this one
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
                    if restore_tabs {
                        s.restore_tabs();
                    } else {
                        s.after_resync();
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
        sync(|st| st.last_msg = api::now_ms());
        if !sync(|st| std::mem::replace(&mut st.watchdog, true)) {
            // heartbeat watchdog: the server pings every 25 s; silence means a dead link
            set_interval(
                move || {
                    if s.me.get_untracked().is_none() {
                        return;
                    }
                    let silent = api::now_ms() - sync(|st| st.last_msg);
                    let has_socket = SOCKET.with(|so| so.borrow().is_some());
                    if !has_socket && silent > 3000.0 {
                        s.connect();
                    } else if silent > 65_000.0 {
                        s.online.set(false);
                        close_socket();
                        s.connect();
                    }
                },
                std::time::Duration::from_secs(10),
            );
        }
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
        SOCKET.with(|so| *so.borrow_mut() = sock);
    }

    fn on_message(&self, msg: &str) {
        sync(|st| st.last_msg = api::now_ms());
        let v: serde_json::Value = serde_json::from_str(msg).unwrap_or_default();
        match v.get("type").and_then(|t| t.as_str()) {
            Some("ping") => return,
            Some("ready") => {
                self.online.set(true);
                // reconnected: anything could have changed while we were away
                if sync(|st| std::mem::replace(&mut st.connected_once, true)) {
                    self.load_snapshot(false);
                }
                return;
            }
            Some("resync") => return self.load_snapshot(false),
            Some("auth_failed") => return on_unauthorized(),
            _ => {}
        }
        let Ok(ev) = serde_json::from_value::<Event>(v) else { return };
        if let Event::TeamsChanged { .. } = ev {
            return self.refresh_me();
        }
        if ev.team_id().map(|t| t.to_string()) != self.team_id.get_untracked() {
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
        let dead = |id: &str| sync(|st| st.tombstones.contains(id));
        match ev {
            Event::CollectionUpserted { collection, .. } => {
                if dead(&collection.id) {
                    return;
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
                        cs.sort_by_key(|c| c.name.to_lowercase());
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
                self.apply(Event::CollectionUpserted { team_id: String::new(), collection });
                self.items.update(|is| {
                    is.retain(|i| i.collection_id != cid);
                    is.extend(items);
                });
            }
            Event::ItemsUpserted { items, .. } => {
                let items: Vec<Item> = items.into_iter().filter(|i| !dead(&i.id) && !dead(&i.collection_id)).collect();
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
                if dead(&item.id) || dead(&item.collection_id) {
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
            }
            Event::EnvironmentUpserted { environment, .. } => {
                if dead(&environment.id) {
                    return;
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
                        es.sort_by_key(|e| e.name.to_lowercase());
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
        });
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
        if let Some(t) = self.tab(key) {
            if t.dirty() {
                self.modal.set(Some(Modal::Confirm {
                    title: "Close tab?".into(),
                    body: format!("\"{}\" has unsaved changes. Close it anyway and lose them?", t.name.get_untracked()),
                    action: ConfirmAction::CloseDirtyTab(key),
                }));
                return;
            }
        }
        self.close_tab_now(key);
    }

    pub fn close_tab_now(&self, key: u64) {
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
        let Some(tid) = self.team_id.get_untracked() else { return };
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
                .map(|t| {
                    let kind = t.kind.with_value(|k| match k {
                        TabKind::Request => "r".to_string(),
                        TabKind::Collection(id) => format!("c:{id}"),
                        TabKind::Environment(id) => format!("e:{id}"),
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
        // Called every few seconds: skip the write when nothing changed.
        thread_local! { static LAST: RefCell<String> = const { RefCell::new(String::new()) }; }
        let key = format!("af.tabs.{tid}");
        if LAST.with(|l| *l.borrow() != format!("{key}\u{0}{json}")) {
            ls_set(&key, &json);
            LAST.with(|l| *l.borrow_mut() = format!("{key}\u{0}{json}"));
        }
    }

    fn restore_tabs(&self) {
        let Some(tid) = self.team_id.get_untracked() else { return };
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
        let list: Vec<Saved> = ls_get(&format!("af.tabs.{tid}")).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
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
        if let Some(tid) = self.team_id.get_untracked() {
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
        if !self.can_edit() {
            return self.error("You can view this workspace but not change its variables.");
        }
        if let Some(env) = self.active_env.get_untracked().and_then(|id| self.envs.with_untracked(|es| es.iter().find(|e| e.id == id).cloned())) {
            let mut vars = env.variables.clone();
            merge(&mut vars, &vals);
            spawn_local(async move {
                match api::put::<Environment>(&format!("/environments/{}", env.id), &serde_json::json!({ "variables": vars, "force": true })).await {
                    Ok(e) => {
                        let en = e.name.clone();
                        s.apply(Event::EnvironmentUpserted { team_id: String::new(), environment: e });
                        s.toast(format!("Set {names} in {en}"));
                    }
                    Err(e) => s.error(e.msg),
                }
            });
            return;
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
                    s.apply(Event::CollectionUpserted { team_id: String::new(), collection: c });
                    s.toast(format!("Set {names} in collection {cn}"));
                }
                Err(e) => s.error(e.msg),
            }
        });
    }

    pub fn vars_for(&self, tab: &Tab) -> Vars {
        let env = self.active_env.get().and_then(|id| self.envs.with(|es| es.iter().find(|e| e.id == id).map(|e| e.variables.clone())));
        let col_vars = tab
            .item_id
            .get()
            .and_then(|id| self.item(&id))
            .and_then(|it| self.collection(&it.collection_id))
            .map(|c| c.variables)
            .unwrap_or_default();
        Vars::new(env.as_deref(), &col_vars)
    }

    // ---------- send / save ----------

    pub fn send(&self, tab: Tab) {
        if tab.sending.get_untracked() {
            return;
        }
        let draft = tab.draft.get_untracked();
        if draft.url.trim().is_empty() {
            return self.error("Enter a URL first.");
        }
        resolve::set_clock(api::now_ms() as u64);
        let vars = untrack(|| self.vars_for(&tab));
        let auth = match tab.item_id.get_untracked().and_then(|id| self.item(&id)) {
            Some(it) => match self.collection(&it.collection_id) {
                Some(col) => {
                    let items = self.items.get_untracked();
                    effective_auth(auth_chain(&draft.auth, it.parent_id.as_deref(), &items, &col))
                }
                None => effective_auth([&draft.auth]),
            },
            None => effective_auth([&draft.auth]),
        };
        if let Auth::Other { kind, .. } = &auth {
            self.error(format!("\"{kind}\" auth isn't supported yet; sending without it."));
        }
        let mut req = build_request(&draft, &auth, &vars);
        let settings = self.settings.get_untracked();
        req.insecure = settings.insecure;
        req.timeout_ms = settings.timeout_ms;
        tab.sending.set(true);
        let s = *self;
        let name = tab.name.get_untracked();
        spawn_local(async move {
            let res = api::send(req).await;
            let status = match &res {
                Ok(r) => r.status,
                Err(_) => 0,
            };
            // No-code captures: response values → variables (e.g. a login token).
            // Postman habit: `pm.environment.set("token", pm.response.json().token)` in the
            // post-response script works as-is (the common set-variable lines are understood).
            let mut rules = draft.captures.clone();
            for c in apiferry_core::capture::from_script(&draft.test_script) {
                if !rules.iter().any(|r| r.var == c.var) {
                    rules.push(c);
                }
            }
            let captured: Vec<(String, String)> = match &res {
                Ok(r) => rules
                    .iter()
                    .filter(|c| c.enabled && !c.var.trim().is_empty())
                    .filter_map(|c| apiferry_core::capture::extract(r, &c.from).map(|v| (c.var.trim().to_string(), v)))
                    .collect(),
                Err(_) => vec![],
            };
            tab.response.set(Some(match res {
                Ok(r) => RespState::Done(r),
                Err(e) => RespState::Failed(e),
            }));
            tab.sending.set(false);
            if !captured.is_empty() {
                s.set_variables(tab.item_id.get_untracked(), captured);
            }
            let mut req = draft;
            // keep localStorage small: big bodies are not worth storing in history
            if let Body::Raw { text, .. } = &mut req.body {
                if text.len() > 32 * 1024 {
                    text.truncate(text.char_indices().nth(32 * 1024).map(|(i, _)| i).unwrap_or(text.len()));
                }
            }
            s.history.update(|h| {
                h.insert(0, HistoryEntry { at: api::now_ms(), name, req, status });
                h.truncate(100);
            });
            ls_set(&s.history_key(), &serde_json::to_string(&s.history.get_untracked()).unwrap_or_default());
        });
    }

    pub fn save(&self, tab: Tab, force: bool) {
        match tab.kind.get_value() {
            TabKind::Request => {}
            _ => return,
        }
        if !self.can_edit() {
            return self.error("You have view-only access in this workspace.");
        }
        let Some(id) = tab.item_id.get_untracked() else {
            self.modal.set(Some(Modal::SaveAs { tab: tab.key }));
            return;
        };
        if tab.saving.get_untracked() {
            return;
        }
        tab.saving.set(true);
        let draft = tab.draft.get_untracked();
        let body = serde_json::json!({
            "data": ItemData::Request(draft.clone()),
            "base_rev": tab.rev.get_untracked(),
            "force": force,
        });
        let s = *self;
        spawn_local(async move {
            match api::put::<Item>(&format!("/items/{id}"), &body).await {
                Ok(item) => {
                    tab.saved.set(draft);
                    tab.rev.set(item.rev);
                    tab.conflict.set(None);
                    tab.preview.set(false);
                    s.apply(Event::ItemUpserted { team_id: String::new(), item });
                    s.persist_tabs();
                }
                Err(e) if e.status == 409 => {
                    // we missed their version: take it in, then let the user choose
                    if let Some(cur) = e.body.get("current").and_then(|c| serde_json::from_value::<Item>(c.clone()).ok()) {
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
                }
                Err(e) => s.error(e.msg),
            }
            tab.saving.set(false);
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
                    s.apply(Event::ItemUpserted { team_id: String::new(), item });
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
        let Some(tid) = self.team_id.get_untracked() else { return };
        let s = *self;
        let name = name.to_string();
        spawn_local(async move {
            match api::post::<Collection>(&format!("/teams/{tid}/collections"), &serde_json::json!({ "name": name })).await {
                Ok(c) => {
                    let id = c.id.clone();
                    s.apply(Event::CollectionUpserted { team_id: tid, collection: c });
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
                    s.apply(Event::ItemUpserted { team_id: String::new(), item });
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
                    .map(|c| s.apply(Event::CollectionUpserted { team_id: String::new(), collection: c })),
                "env" => api::put::<Environment>(&format!("/environments/{id}"), &serde_json::json!({ "name": name }))
                    .await
                    .map(|e| s.apply(Event::EnvironmentUpserted { team_id: String::new(), environment: e })),
                _ => api::put::<Item>(&format!("/items/{id}"), &serde_json::json!({ "name": name }))
                    .await
                    .map(|it| s.apply(Event::ItemUpserted { team_id: String::new(), item: it })),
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
                ConfirmAction::DeleteCollection(id) => (format!("/collections/{id}"), Event::CollectionDeleted { team_id: String::new(), id: id.clone() }),
                ConfirmAction::DeleteEnv(id) => (format!("/environments/{id}"), Event::EnvironmentDeleted { team_id: String::new(), id: id.clone() }),
                ConfirmAction::DeleteItem(id) => {
                    let items = s.items.get_untracked();
                    let mut ids = vec![id.clone()];
                    let mut i = 0;
                    while i < ids.len() {
                        let cur = ids[i].clone();
                        ids.extend(items.iter().filter(|it| it.parent_id.as_deref() == Some(&cur)).map(|it| it.id.clone()));
                        i += 1;
                    }
                    (format!("/items/{id}"), Event::ItemsDeleted { team_id: String::new(), ids })
                }
                ConfirmAction::CloseDirtyTab(_) => return,
            };
            match api::del(&path).await {
                Ok(_) => {
                    // Our own delete: close its tabs instead of showing "deleted by a teammate".
                    let gone: Vec<String> = match &ev {
                        Event::ItemsDeleted { ids, .. } => ids.clone(),
                        Event::CollectionDeleted { id, .. } => s.items.with_untracked(|is| is.iter().filter(|i| &i.collection_id == id).map(|i| i.id.clone()).collect()),
                        _ => vec![],
                    };
                    let keys: Vec<u64> = s.tabs.with_untracked(|ts| ts.iter().filter(|t| t.item_id.get_untracked().is_some_and(|i| gone.contains(&i))).map(|t| t.key).collect());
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
                Ok(items) => s.apply(Event::ItemsUpserted { team_id: String::new(), items }),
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
        let Some(tid) = self.team_id.get_untracked() else { return };
        let s = *self;
        spawn_local(async move {
            match api::post::<Environment>(&format!("/teams/{tid}/environments"), &serde_json::json!({ "name": "New Environment" })).await {
                Ok(e) => {
                    let id = e.id.clone();
                    s.apply(Event::EnvironmentUpserted { team_id: tid, environment: e });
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
            v.sort_by(|a, b| a.sort.total_cmp(&b.sort));
            let p = v.iter().position(|i| i.id == id)?;
            v.get(p + 1).map(|i| i.id.clone())
        })
    }

    pub fn move_item(&self, id: String, collection_id: String, parent: Option<String>, before: Option<String>) {
        let Some(it) = self.item(&id) else { return };
        let cross = it.collection_id != collection_id;
        let siblings: Vec<Item> = self.items.with_untracked(|is| {
            let mut v: Vec<Item> = is.iter().filter(|i| i.collection_id == collection_id && i.parent_id == parent && i.id != id).cloned().collect();
            v.sort_by(|a, b| a.sort.partial_cmp(&b.sort).unwrap_or(std::cmp::Ordering::Equal));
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
                        s.apply(Event::ItemsUpserted { team_id: String::new(), items });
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
                    s.apply(Event::ItemUpserted { team_id: String::new(), item });
                }
                Err(e) => s.error(e.msg),
            }
        });
    }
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
