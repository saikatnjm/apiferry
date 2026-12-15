//! Team features: workspaces and teams, members and roles, invite links, API tokens, comments,
//! version history, fork and merge, share links, mock servers, monitors and team updates.
//!
//! This file holds what the team panels and dialogs keep while they are open, the calls to the
//! server they make, and the small pieces of logic they share (who may do what, the line diff,
//! live events). The drawing is in `ui/team/`. Nothing here loads until a panel or dialog opens,
//! and closing one drops what it held. Nothing polls: open panels follow the live connection.
use crate::net::{ApiErr, Method};
use crate::state::State;
use crate::widgets::Confirm;
use apiferry_core::{Collection, Comment, Environment, Event, Item, Member, Notice, Role, Version};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;

// ---------------------------------------------------------------------------------------------
// loading

/// Something that comes from the server.
#[derive(Default)]
pub enum Load<T> {
    #[default]
    Loading,
    Ready(T),
    Failed(String),
}

impl<T> Load<T> {
    /// The reply of a call, as something to show.
    pub fn from(res: Result<T, ApiErr>) -> Self {
        match res {
            Ok(v) => Load::Ready(v),
            Err(e) => Load::Failed(e.msg),
        }
    }

    /// The value, once it is there.
    pub fn ready(&self) -> Option<&T> {
        match self {
            Load::Ready(v) => Some(v),
            _ => None,
        }
    }

    /// The value to change in place, once it is there.
    pub fn ready_mut(&mut self) -> Option<&mut T> {
        match self {
            Load::Ready(v) => Some(v),
            _ => None,
        }
    }
}

/// A list that is fetched again when something changes. Changes come in bursts (a teammate
/// typing with autosave on), so while one fetch is on its way the next one only waits for it:
/// a burst costs at most two calls, without any timer.
#[derive(Default)]
pub struct Fetch<T> {
    pub load: Load<T>,
    inflight: bool,
    again: bool,
}

impl<T> Fetch<T> {
    /// Whether to send a fetch now (false: one is on its way and will be followed by another).
    pub fn begin(&mut self) -> bool {
        if self.inflight {
            self.again = true;
            return false;
        }
        self.inflight = true;
        true
    }

    /// Keep a reply. True when changes came in meanwhile and it should be fetched once more.
    pub fn finish(&mut self, res: Result<T, ApiErr>) -> bool {
        self.inflight = false;
        // a failed refresh keeps what is already shown
        if res.is_ok() || self.load.ready().is_none() {
            self.load = Load::from(res);
        }
        std::mem::take(&mut self.again)
    }
}

// ---------------------------------------------------------------------------------------------
// what the server sends

/// An invite link (the link itself is shown only once, when it is made).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Invite {
    pub id: String,
    pub role: String,
    pub created_by: String,
    pub created_at: i64,
    pub expires_at: i64,
    pub max_uses: i64,
    pub uses: i64,
}

/// A personal API token (its secret is shown only once).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Token {
    pub id: String,
    pub name: String,
    pub created_at: i64,
    pub last_used: i64,
    /// The AI tools that used it, most recent first (older servers don't send this).
    pub clients: Vec<Client>,
}

/// An AI tool seen using a token.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Client {
    pub name: String,
    pub version: String,
    pub seen_ago: i64,
}

impl Client {
    /// Seen in the last 5 minutes.
    pub fn active(&self) -> bool {
        self.seen_ago < 300
    }
    /// "Claude Code 2.1".
    pub fn label(&self) -> String {
        format!("{} {}", self.name, self.version).trim().to_string()
    }
}

/// An age in short words: "now", "2 min", "3 h", "4 d".
pub fn age_short(secs: i64) -> String {
    match secs.max(0) {
        0..=59 => "now".into(),
        s @ 60..=3599 => format!("{} min", s / 60),
        s @ 3600..=86_399 => format!("{} h", s / 3600),
        s => format!("{} d", s / 86_400),
    }
}

/// One AI tool in use somewhere on the server (admins' list).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct AiRow {
    pub user_name: String,
    pub token_id: String,
    pub token_name: String,
    pub name: String,
    pub version: String,
    pub seen_ago: i64,
}

/// Whether a collection is a fork, and of what.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ForkInfo {
    pub fork: bool,
    pub forks: i64,
    pub source_id: Option<String>,
    pub source_gone: bool,
    pub source_name: Option<String>,
    pub source_workspace: Option<String>,
}

/// What a merge or pull would change.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Plan {
    pub changed: Vec<String>,
    pub added: Vec<String>,
    pub removed: Vec<String>,
    /// The collection's description, auth, variables or scripts differ.
    pub settings: bool,
}

impl Plan {
    /// Nothing would change.
    pub fn is_empty(&self) -> bool {
        self.changed.is_empty() && self.added.is_empty() && self.removed.is_empty() && !self.settings
    }
}

/// A collection's monitor: the server runs it on a schedule and keeps the last result.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Monitor {
    pub collection_id: String,
    pub environment_id: String,
    pub every_min: i64,
    pub enabled: bool,
    pub next_run: i64,
    pub last_run: i64,
    pub last_ok: bool,
    pub report: Value,
    pub created_by: String,
}

impl Monitor {
    /// The last run's output, as the command line prints it.
    pub fn report_text(&self) -> &str {
        self.report.get("text").and_then(|t| t.as_str()).unwrap_or("")
    }
}

/// How often a monitor can run, in minutes, with its label.
pub const EVERY: [(i64, &str); 6] = [
    (5, "Every 5 minutes"),
    (15, "Every 15 minutes"),
    (30, "Every 30 minutes"),
    (60, "Every hour"),
    (360, "Every 6 hours"),
    (1440, "Every day"),
];

/// The label of a monitor interval.
pub fn every_label(min: i64) -> &'static str {
    EVERY.iter().find(|(m, _)| *m == min).map(|(_, l)| *l).unwrap_or("Custom")
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct NoticePage {
    more: bool,
    notices: Vec<Notice>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Token1 {
    token: Option<String>,
}

// ---------------------------------------------------------------------------------------------
// panels and dialogs

/// The right side panel's content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideKind {
    Info,
    Comments,
    Changelog,
    Updates,
}

impl SideKind {
    /// The panel's heading.
    pub fn title(self) -> &'static str {
        match self {
            SideKind::Info => "Info",
            SideKind::Comments => "Comments",
            SideKind::Changelog => "Changelog",
            SideKind::Updates => "Notifications",
        }
    }
}

/// The two lists in the notifications panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeedTab {
    Updates,
    Activity,
}

/// The notifications panel: the workspace's team updates and its activity.
pub struct Feed {
    pub tab: FeedTab,
    /// The workspace the lists belong to.
    pub ws: String,
    pub notices: Load<Vec<Notice>>,
    pub more: bool,
    pub draft: String,
    /// A request attached to the next post.
    pub attach: Option<String>,
    pub busy: bool,
    pub activity: Fetch<Vec<Version>>,
    pub activity_more: bool,
}

impl Feed {
    fn new(ws: String) -> Feed {
        Feed {
            tab: FeedTab::Updates,
            ws,
            notices: Load::Loading,
            more: false,
            draft: String::new(),
            attach: None,
            busy: false,
            activity: Fetch::default(),
            activity_more: false,
        }
    }
}

/// The right side panel: info, comments or the changelog of one request or collection, or
/// the workspace's notifications.
pub struct Side {
    pub kind: SideKind,
    /// A collection the panel is about; None follows the request in the open tab.
    pub pinned: Option<String>,
    /// The request or collection the lists below belong to.
    pub doc: Option<String>,
    pub comments: Fetch<Vec<Comment>>,
    pub draft: String,
    pub editing: Option<(i64, String)>,
    pub busy: bool,
    pub history: Fetch<Vec<Version>>,
    pub fork: Load<ForkInfo>,
    pub feed: Option<Feed>,
}

impl Side {
    /// A panel of this kind, about `pinned` (or the open request).
    pub fn new(kind: SideKind, pinned: Option<String>) -> Side {
        Side {
            kind,
            pinned,
            doc: None,
            comments: Fetch::default(),
            draft: String::new(),
            editing: None,
            busy: false,
            history: Fetch::default(),
            fork: Load::Loading,
            feed: None,
        }
    }
}

/// A list in the left sidebar next to Collections, Environments and History.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeftKind {
    Mocks,
    Monitors,
}

/// The mock servers or monitors of every collection in the workspace.
pub struct Left {
    pub kind: LeftKind,
    pub ws: String,
    /// collection id -> its mock server's address part
    pub mocks: HashMap<String, Load<Option<String>>>,
    /// collection id -> its monitor
    pub monitors: HashMap<String, Load<Option<Monitor>>>,
}

/// "Create workspace".
#[derive(Default)]
pub struct NewWorkspaceDlg {
    pub name: String,
    /// None: personal.
    pub team: Option<String>,
    pub private: bool,
}

/// A workspace's settings: name, who can see it, its people, moving it, deleting it.
pub struct WorkspaceDlg {
    pub id: String,
    pub name: String,
    pub members: Load<Vec<Member>>,
    /// The team's people (to give one a role here).
    pub teammates: Vec<Member>,
    pub add_user: Option<String>,
    pub add_role: Role,
    /// Some(None): personal; Some(Some(team)): into that team.
    pub move_to: Option<Option<String>>,
    pub tab: WsTab,
}

/// The workspace settings tabs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WsTab {
    #[default]
    General,
    People,
    /// Move to another team, or delete.
    Manage,
}

/// A team: add people, invite links, members and roles, its workspaces, rename, delete.
pub struct TeamDlg {
    pub id: String,
    pub name: String,
    pub members: Load<Vec<Member>>,
    pub email: String,
    pub role: Role,
    /// (email, temporary password) of an account just made by adding someone by email.
    pub temp: Option<(String, String)>,
    pub invites: Vec<Invite>,
    pub invite_role: Role,
    /// The link just made (shown once).
    pub new_link: Option<String>,
    pub tab: TeamTab,
    /// Filter for the members list.
    pub search: String,
    /// Filter for the workspaces list.
    pub ws_search: String,
}

/// The team page's tabs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TeamTab {
    #[default]
    Members,
    Invite,
    Workspaces,
    Settings,
}

/// Your account: name, password, two-step sign-in, API tokens.
#[derive(Default)]
pub struct AccountDlg {
    pub name: String,
    pub current: String,
    pub new: String,
    pub busy: bool,
    /// Two-step sign-in is on (None: this server can't tell, e.g. this computer).
    pub totp: Load<Option<bool>>,
    /// (secret, otpauth link) while turning it on.
    pub setup: Option<(String, String)>,
    pub code: String,
    pub tokens: Load<Vec<Token>>,
    pub token_name: String,
    /// The token just made (shown once).
    pub new_token: Option<String>,
    /// "Connect an AI tool": the tool picked (index into the account screen's list), and the
    /// token made for it with the time it was made (watched until the tool connects).
    pub pick: Option<usize>,
    pub watch: Option<(String, std::time::Instant)>,
    /// The plain "token for a script" form is open.
    pub script: bool,
    /// Scroll to the connect panel on the next frame.
    pub focus: bool,
}

impl AccountDlg {
    /// None: no token being watched. Some(None): waiting for its tool. Some(Some(label)): connected.
    pub fn watching(&self, list: &[Token]) -> Option<Option<String>> {
        let (name, _) = self.watch.as_ref()?;
        let c = list.iter().find(|t| &t.name == name).and_then(|t| t.clients.first());
        Some(c.map(Client::label))
    }
}

/// One version of a request, folder, collection or environment, compared with now.
pub struct VersionDlg {
    pub id: i64,
    pub ver: Load<Version>,
    pub busy: bool,
    /// The diff against now, and the current text it was made from (made again when that
    /// changes, never on every frame).
    pub diff: Option<(String, Vec<(Line, String)>)>,
}

impl VersionDlg {
    /// The dialog for version `id`, loading.
    pub fn new(id: i64) -> VersionDlg {
        VersionDlg {
            id,
            ver: Load::Loading,
            busy: false,
            diff: None,
        }
    }
}

/// "Create a fork".
pub struct ForkDlg {
    pub collection: String,
    pub name: String,
    pub workspace: Option<String>,
    pub busy: bool,
}

/// Where a fork came from, and Pull / Merge.
pub struct ForkStatusDlg {
    pub collection: String,
    pub info: Load<ForkInfo>,
}

/// The summary of a merge or pull, then the write.
pub struct MergeDlg {
    pub collection: String,
    pub pull: bool,
    pub plan: Load<Plan>,
    pub busy: bool,
}

/// A share link or a mock server of a collection.
pub struct LinkDlg {
    pub collection: String,
    pub token: Load<Option<String>>,
    pub busy: bool,
}

/// A collection's monitor.
pub struct MonitorDlg {
    pub collection: String,
    pub mon: Load<Option<Monitor>>,
    pub every: i64,
    pub env: String,
    pub busy: bool,
}

/// Roles of people on one collection.
pub struct RolesDlg {
    pub collection: String,
    pub members: Load<Vec<Member>>,
    /// user id -> "editor" | "viewer"
    pub own: HashMap<String, String>,
}

/// The open team dialog.
pub enum Dialog {
    NewWorkspace(NewWorkspaceDlg),
    NewTeam(String),
    Workspace(WorkspaceDlg),
    Team(TeamDlg),
    Account(AccountDlg),
    Version(VersionDlg),
    Fork(ForkDlg),
    ForkStatus(ForkStatusDlg),
    Merge(MergeDlg),
    Share(LinkDlg),
    Mock(LinkDlg),
    Monitor(MonitorDlg),
    Roles(RolesDlg),
    Admin(Box<AdminDlg>),
}

/// What a confirmed question does.
#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    DeleteWorkspace(String),
    DeleteTeam(String),
    RemoveMember {
        team: String,
        user: String,
        leaving: bool,
    },
    RemoveWorkspaceMember {
        ws: String,
        user: String,
    },
    MakePersonal(String),
    MoveToTeam(String, String),
    RevokeInvite {
        team: String,
        id: String,
    },
    RevokeToken(String),
    /// An admin revokes someone's token.
    AdminRevokeToken(String),
    DeleteUser(String),
    DeleteComment(i64),
    DeleteNotice(i64),
    RevokeShare(String),
    DeleteMock(String),
    DeleteMonitor(String),
    /// Windows: add Start menu and desktop shortcuts.
    #[cfg(windows)]
    Shortcuts,
}

/// A question before something that can't be undone.
pub struct Ask {
    pub confirm: Confirm,
    pub then: Then,
}

/// Everything the team features keep. Empty until something opens.
#[derive(Default)]
pub struct Team {
    pub side: Option<Side>,
    pub left: Option<Left>,
    pub dialog: Option<Dialog>,
    pub ask: Option<Ask>,
    /// Unread team updates per workspace.
    pub unread: HashMap<String, i64>,
    /// Whose unread counts these are (connection and user).
    pub unread_for: Option<String>,
    /// How many comments each request and collection of `counts_for` has.
    pub comment_counts: HashMap<String, i64>,
    pub counts_for: Option<String>,
    /// The address teammates use for this server, when the app talks to it as localhost.
    pub team_url: Option<String>,
    /// Text to put on the clipboard on the next frame (a link just made).
    pub copy: Option<String>,
    /// "Forgot password?" requests waiting for an admin (the badge on Server admin).
    pub reset_pending: u32,
    /// The "not in a team yet" banner was shown this session (it isn't shown again once closed).
    pub waiting_told: bool,
    /// The open workspace's team and its people (the avatars in the top bar).
    pub crew: Option<(String, Load<Vec<Member>>)>,
    /// When loading the crew failed (it is tried again after a while).
    crew_failed: Option<std::time::Instant>,
    /// Your API tokens with their AI tools (the bottom bar chip), and when they were last asked for.
    pub tokens: Vec<Token>,
    tokens_at: Option<(String, std::time::Instant)>,
}

/// What to fetch again after a live change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refresh {
    Comments,
    Changelog,
    Activity,
    /// Mark a workspace's updates read up to this post.
    MarkRead(String, i64),
    Members,
    Roles,
}

impl Team {
    /// Offer to do `then` (a plain button: nothing is lost either way).
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn offer(&mut self, title: &str, message: impl Into<String>, button: &str, then: Then) {
        self.ask = Some(Ask {
            confirm: Confirm::new(title, message).confirm_label(button),
            then,
        });
    }

    /// Ask before doing `then`.
    pub fn ask(&mut self, title: &str, message: impl Into<String>, button: &str, then: Then) {
        self.ask = Some(Ask {
            confirm: Confirm::new(title, message).confirm_label(button).danger(true),
            then,
        });
    }

    /// Apply a live change to what is open; returns what to fetch again. `ws` is the open
    /// workspace and `me` the signed-in user's id.
    pub fn apply(&mut self, ev: &Event, ws: Option<&str>, me: &str) -> Vec<Refresh> {
        let mut out = vec![];
        let side_doc = self.side.as_ref().and_then(|s| s.doc.clone().map(|d| (s.kind, d)));
        let feed = self.side.as_mut().and_then(|s| s.feed.as_mut());
        match ev {
            Event::NoticePosted { workspace_id, notice } => {
                let shown = feed.filter(|f| &f.ws == workspace_id).and_then(|f| f.notices.ready_mut());
                match shown {
                    Some(list) => {
                        if !list.iter().any(|n| n.id == notice.id) {
                            list.push(notice.clone());
                        }
                        out.push(Refresh::MarkRead(workspace_id.clone(), notice.id));
                    }
                    None if notice.user_id != me => *self.unread.entry(workspace_id.clone()).or_default() += 1,
                    None => {}
                }
            }
            Event::NoticeDeleted { workspace_id, id } => {
                if let Some(list) = feed.filter(|f| &f.ws == workspace_id).and_then(|f| f.notices.ready_mut()) {
                    list.retain(|n| n.id != *id);
                }
            }
            Event::CommentsChanged {
                workspace_id,
                doc_id,
                count,
            } => {
                if Some(workspace_id.as_str()) == ws {
                    self.comment_counts.insert(doc_id.clone(), *count);
                }
                if side_doc == Some((SideKind::Comments, doc_id.clone())) {
                    out.push(Refresh::Comments);
                }
            }
            Event::TeamsChanged { user_ids } => {
                // someone joined or left a team of yours: the top bar fetches its people again
                self.crew = None;
                if user_ids.iter().any(|u| u == me) && matches!(self.dialog, Some(Dialog::Team(_) | Dialog::Workspace(_))) {
                    out.push(Refresh::Members);
                }
            }
            Event::CollectionRolesChanged { workspace_id, .. } => {
                if Some(workspace_id.as_str()) == ws && matches!(self.dialog, Some(Dialog::Roles(_))) {
                    out.push(Refresh::Roles);
                }
            }
            other => {
                if other.workspace_id().is_none_or(|w| Some(w) != ws) {
                    return out;
                }
                let touched = touched_ids(other);
                if let Some((SideKind::Changelog, d)) = &side_doc {
                    if touched.contains(&d.as_str()) {
                        out.push(Refresh::Changelog);
                    }
                }
                if feed.is_some_and(|f| f.tab == FeedTab::Activity && f.activity.load.ready().is_some()) {
                    out.push(Refresh::Activity);
                }
            }
        }
        out
    }
}

/// The documents a change is about.
fn touched_ids(ev: &Event) -> Vec<&str> {
    match ev {
        Event::CollectionUpserted { collection, .. } => vec![collection.id.as_str()],
        Event::CollectionDeleted { id, .. } | Event::EnvironmentDeleted { id, .. } => vec![id.as_str()],
        Event::ItemUpserted { item, .. } => vec![item.id.as_str()],
        Event::ItemsUpserted { items, .. } => items.iter().map(|i| i.id.as_str()).collect(),
        Event::ItemsDeleted { ids, .. } | Event::Restored { ids, .. } => ids.iter().map(String::as_str).collect(),
        Event::EnvironmentUpserted { environment, .. } => vec![environment.id.as_str()],
        Event::CollectionImported { collection, items, .. } => std::iter::once(collection.id.as_str())
            .chain(items.iter().map(|i| i.id.as_str()))
            .collect(),
        _ => vec![],
    }
}

// ---------------------------------------------------------------------------------------------
// who may do what

/// A role as people read it.
pub fn role_label(r: Role) -> &'static str {
    match r {
        Role::Viewer => "Viewer",
        Role::Editor => "Editor",
        Role::Admin => "Admin",
        Role::Owner => "Owner",
    }
}

/// What a role can do, in a few words.
pub fn role_hint(r: Role) -> &'static str {
    match r {
        Role::Viewer => "Open and send requests",
        Role::Editor => "Change requests, collections and environments",
        Role::Admin => "Add and remove people, change roles",
        Role::Owner => "Everything, including deleting",
    }
}

/// All roles, lowest first.
pub const ROLES: [Role; 4] = [Role::Viewer, Role::Editor, Role::Admin, Role::Owner];

/// The roles someone with role `my` can give (nobody gives more than they have).
pub fn assignable(my: Role) -> Vec<Role> {
    ROLES.into_iter().filter(|r| *r <= my).collect()
}

/// The roles an invite link made by `my` can give: at most Admin, and not above `my`.
pub fn invite_roles(my: Role) -> Vec<Role> {
    ROLES.into_iter().filter(|r| *r <= my && *r != Role::Owner).collect()
}

/// Whether `my` may change the role of someone who has `theirs`.
pub fn can_change_role(my: Role, theirs: Role) -> bool {
    my.can_manage() && theirs <= my
}

/// Whether `my` may take someone with `theirs` out (anyone may leave).
pub fn can_remove(my: Role, theirs: Role, is_me: bool) -> bool {
    is_me || can_change_role(my, theirs)
}

/// Whether a comment can be edited by `me` (only its author).
pub fn can_edit_comment(c: &Comment, me: &str) -> bool {
    c.user_id == me
}

/// Whether a comment can be deleted by `me` with workspace role `role` (author or admins).
pub fn can_delete_comment(c: &Comment, me: &str, role: Option<Role>) -> bool {
    c.user_id == me || role.is_some_and(|r| r.can_manage())
}

// ---------------------------------------------------------------------------------------------
// words and times

/// "edited", "deleted"... for a version's action.
pub fn verb(action: &str) -> &'static str {
    match action {
        "create" => "created",
        "delete" => "deleted",
        "restore" => "restored",
        _ => "edited",
    }
}

/// Now, in unix seconds.
pub fn now_s() -> i64 {
    (crate::state::now_ms() / 1000) as i64
}

/// A past moment (unix seconds) in everyday words: "just now", "5 min ago", "2025-03-04".
pub fn ago(at: i64, now: i64) -> String {
    let d = (now - at).max(0);
    match d {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", d / 60),
        3600..=7199 => "1 hour ago".into(),
        7200..=86_399 => format!("{} hours ago", d / 3600),
        86_400..=172_799 => "yesterday".into(),
        172_800..=604_799 => format!("{} days ago", d / 86_400),
        _ => date(at),
    }
}

/// A unix time (seconds) as YYYY-MM-DD (UTC).
pub fn date(at: i64) -> String {
    // days to civil date (Howard Hinnant's algorithm)
    let z = at.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Whole days until a moment, never below zero.
pub fn days_left(until: i64, now: i64) -> i64 {
    ((until - now).max(0) + 86_399) / 86_400
}

// ---------------------------------------------------------------------------------------------
// versions and the diff

/// What a version holds, as comparable text: the parts a person edits, keys in one order.
pub fn version_text(kind: &str, data: &Value) -> String {
    let pick = match kind {
        "request" | "folder" => data.get("data").cloned().unwrap_or_default(),
        "collection" => json!({
            "name": data["name"], "description": data["description"], "auth": data["auth"],
            "variables": data["variables"], "pre_request_script": data["pre_request_script"],
            "test_script": data["test_script"]
        }),
        _ => json!({ "name": data["name"], "variables": data["variables"] }),
    };
    serde_json::to_string_pretty(&sorted(pick)).unwrap_or_default()
}

/// Keys sorted and empty values left out, so only real changes show (an older copy may simply
/// not have a field that is empty now).
fn sorted(v: Value) -> Value {
    match v {
        Value::Object(m) => {
            let mut kv: Vec<(String, Value)> = m
                .into_iter()
                .filter(|(_, v)| !is_empty_value(v))
                .map(|(k, v)| (k, sorted(v)))
                .collect();
            kv.sort_by(|a, b| a.0.cmp(&b.0));
            Value::Object(kv.into_iter().collect())
        }
        Value::Array(a) => Value::Array(a.into_iter().map(sorted).collect()),
        x => x,
    }
}

fn is_empty_value(v: &Value) -> bool {
    v.is_null() || v.as_str() == Some("") || v.as_array().is_some_and(|a| a.is_empty()) || v.as_object().is_some_and(|o| o.is_empty())
}

/// The current state of a document in the open workspace, as `version_text` makes it.
pub fn current_text(st: &State, kind: &str, id: &str) -> Option<String> {
    let v = match kind {
        "request" | "folder" => serde_json::to_value(st.item(id)?).ok()?,
        "collection" => serde_json::to_value(st.collection(id)?).ok()?,
        _ => serde_json::to_value(st.env(id)?).ok()?,
    };
    Some(version_text(kind, &v))
}

/// One line of a diff.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    Same,
    /// Only in the old text.
    Gone,
    /// Only in the new text.
    Added,
}

/// A line diff (longest common subsequence) from `old` to `new`. Very long texts fall back to
/// listing the lines only one side has.
pub fn diff(old: &str, new: &str) -> Vec<(Line, String)> {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    if a.len().saturating_mul(b.len()) > 400_000 {
        // too big to line up: the lines only one side has (sets, so this stays quick too)
        let (sa, sb): (std::collections::HashSet<&str>, std::collections::HashSet<&str>) =
            (a.iter().copied().collect(), b.iter().copied().collect());
        let mut out: Vec<(Line, String)> = a.iter().filter(|l| !sb.contains(*l)).map(|l| (Line::Gone, l.to_string())).collect();
        out.extend(b.iter().filter(|l| !sa.contains(*l)).map(|l| (Line::Added, l.to_string())));
        return out;
    }
    let (n, m) = (a.len(), b.len());
    // t[i][j]: the common lines of a[i..] and b[j..]
    let mut t = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            t[i][j] = if a[i] == b[j] {
                t[i + 1][j + 1] + 1
            } else {
                t[i + 1][j].max(t[i][j + 1])
            };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, Vec::with_capacity(n.max(m)));
    while i < n || j < m {
        if i < n && j < m && a[i] == b[j] {
            out.push((Line::Same, a[i].to_string()));
            i += 1;
            j += 1;
        } else if j < m && (i == n || t[i][j + 1] >= t[i + 1][j]) {
            out.push((Line::Added, b[j].to_string()));
            j += 1;
        } else {
            out.push((Line::Gone, a[i].to_string()));
            i += 1;
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// links

/// The address links point at: the server's own, or the one teammates use when the app
/// reaches the server as localhost.
pub fn link_base(base: &str, team_url: Option<&str>) -> String {
    let host = base.split("://").nth(1).unwrap_or(base).split([':', '/']).next().unwrap_or("");
    let local = host == "localhost" || host.starts_with("127.") || host.is_empty();
    match team_url.map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) if local => t.trim_end_matches('/').to_string(),
        _ => base.trim_end_matches('/').to_string(),
    }
}

/// The full address of a share link, mock server or invite: `/{what}/{token}`.
pub fn link(st: &State, what: &str, token: &str) -> String {
    format!("{}/{what}/{token}", link_base(&st.net.base(), st.team.team_url.as_deref()))
}

// ---------------------------------------------------------------------------------------------
// live changes

/// A live change from the server: update what is open, fetch what changed.
pub fn on_event(st: &mut State, ev: &Event) {
    if let Event::ServerSettings { notices } = ev {
        if let Some(me) = st.me.as_mut() {
            me.notices = *notices;
        }
    }
    if let Event::ResetRequests { pending } = ev {
        st.team.reset_pending = *pending;
        if matches!(st.team.dialog, Some(Dialog::Admin(_))) {
            load_requests(st);
        }
        return;
    }
    let me = my_id(st);
    let ws = st.workspace_id.clone();
    for r in st.team.apply(ev, ws.as_deref(), &me) {
        refresh(st, r);
    }
}

fn refresh(st: &mut State, r: Refresh) {
    match r {
        Refresh::Comments => load_comments(st),
        Refresh::Changelog => load_history(st),
        Refresh::Activity => load_activity(st, None),
        Refresh::MarkRead(ws, id) => mark_read(st, &ws, id),
        Refresh::Members => match &st.team.dialog {
            Some(Dialog::Team(d)) => {
                let id = d.id.clone();
                load_team(st, &id)
            }
            Some(Dialog::Workspace(d)) => {
                let id = d.id.clone();
                load_workspace_members(st, &id)
            }
            _ => {}
        },
        Refresh::Roles => {
            if let Some(Dialog::Roles(d)) = &st.team.dialog {
                let id = d.collection.clone();
                load_roles(st, &id);
            }
        }
    }
}

/// The signed-in user's id.
pub fn my_id(st: &State) -> String {
    st.me.as_ref().map(|m| m.user.id.clone()).unwrap_or_default()
}

/// The signed-in user's role in the open workspace.
pub fn my_ws_role(st: &State) -> Option<Role> {
    st.workspace().map(|w| w.role)
}

/// The signed-in user's role in a team.
pub fn my_team_role(st: &State, team: &str) -> Option<Role> {
    st.me.as_ref()?.teams.iter().find(|t| t.id == team).map(|t| t.role)
}

/// Whether the app works on this computer (no other people, no sign-in).
pub fn is_local(st: &State) -> bool {
    !matches!(st.conn, crate::state::Conn::Server(_))
}

// ---------------------------------------------------------------------------------------------
// calls: counts and the notifications panel

/// Fetch unread counts and comment counts once per connection and workspace.
pub fn ensure_counts(st: &mut State) {
    let Some(me) = st.me.as_ref() else { return };
    let key = format!("{}|{}", st.conn.key(), me.user.id);
    if me.notices && st.team.unread_for.as_deref() != Some(key.as_str()) {
        st.team.unread_for = Some(key.clone());
        st.team.unread.clear();
        st.net
            .call::<HashMap<String, i64>>(Method::Get, "/notices/unread", None, move |st, res| {
                if st.team.unread_for.as_deref() == Some(key.as_str()) {
                    st.team.unread = res.unwrap_or_default();
                }
            });
    }
    let Some(ws) = st.workspace_id.clone() else { return };
    if st.team.counts_for.as_deref() != Some(ws.as_str()) {
        st.team.counts_for = Some(ws.clone());
        st.team.comment_counts.clear();
        st.net
            .call::<HashMap<String, i64>>(Method::Get, &format!("/workspaces/{ws}/comment-counts"), None, move |st, res| {
                if st.team.counts_for.as_deref() == Some(ws.as_str()) {
                    st.team.comment_counts = res.unwrap_or_default();
                }
            });
    }
}

/// Open or close a side panel kind (pinned to a collection, or following the open request).
pub fn toggle_side(st: &mut State, kind: SideKind, pinned: Option<String>) {
    let same = st.team.side.as_ref().is_some_and(|s| s.kind == kind && s.pinned == pinned);
    st.team.side = if same { None } else { Some(Side::new(kind, pinned)) };
}

/// The document the side panel is about now: its pinned collection or the open request.
pub fn side_target(st: &State) -> Option<String> {
    let side = st.team.side.as_ref()?;
    side.pinned.clone().or_else(|| st.active_tab().and_then(|t| t.item_id.clone()))
}

/// Make the side panel's data match what it is about (on open, tab change, workspace change).
pub fn sync_side(st: &mut State) {
    let Some(kind) = st.team.side.as_ref().map(|s| s.kind) else {
        return;
    };
    if kind == SideKind::Updates {
        let Some(ws) = st.workspace_id.clone() else { return };
        let stale = st.team.side.as_ref().is_some_and(|s| s.feed.as_ref().is_none_or(|f| f.ws != ws));
        if let (true, Some(side)) = (stale, st.team.side.as_mut()) {
            side.feed = Some(Feed::new(ws));
            load_notices(st, None);
        }
        return;
    }
    let target = side_target(st);
    let Some(side) = st.team.side.as_mut() else { return };
    if side.doc == target {
        return;
    }
    let pinned = side.pinned.clone();
    *side = Side::new(kind, pinned);
    side.doc = target.clone();
    if target.is_none() {
        return;
    }
    match kind {
        SideKind::Comments => load_comments(st),
        SideKind::Changelog => load_history(st),
        SideKind::Info => {
            if target.as_ref().is_some_and(|t| st.collection(t).is_some()) {
                load_fork_info(st);
            }
        }
        SideKind::Updates => {}
    }
}

fn side_doc(st: &State, kind: SideKind) -> Option<String> {
    st.team.side.as_ref().filter(|s| s.kind == kind).and_then(|s| s.doc.clone())
}

fn side_for<'a>(st: &'a mut State, kind: SideKind, doc: &str) -> Option<&'a mut Side> {
    st.team.side.as_mut().filter(|s| s.kind == kind && s.doc.as_deref() == Some(doc))
}

/// (Re)load the comments of the side panel's document.
pub fn load_comments(st: &mut State) {
    let Some(doc) = side_doc(st, SideKind::Comments) else { return };
    let Some(side) = side_for(st, SideKind::Comments, &doc) else {
        return;
    };
    if !side.comments.begin() {
        return;
    }
    let path = format!("/comments/{doc}");
    st.net.call::<Vec<Comment>>(Method::Get, &path, None, move |st, res| {
        if let Some(side) = side_for(st, SideKind::Comments, &doc) {
            if side.comments.finish(res) {
                load_comments(st);
            }
        }
    });
}

/// Post the drafted comment.
pub fn post_comment(st: &mut State) {
    let Some(doc) = side_doc(st, SideKind::Comments) else { return };
    let Some(side) = side_for(st, SideKind::Comments, &doc) else {
        return;
    };
    let body = side.draft.trim().to_string();
    if body.is_empty() || side.busy {
        return;
    }
    side.busy = true;
    let path = format!("/comments/{doc}");
    st.net
        .call::<Comment>(Method::Post, &path, Some(json!({ "body": body })), move |st, res| {
            if let Some(side) = side_for(st, SideKind::Comments, &doc) {
                side.busy = false;
                if res.is_ok() {
                    side.draft.clear();
                }
            }
            match res {
                Ok(_) => load_comments(st),
                Err(e) => st.error(e.msg),
            }
        });
}

/// Save the comment being edited.
pub fn save_comment_edit(st: &mut State) {
    let Some(side) = st.team.side.as_mut() else { return };
    let Some((id, body)) = side.editing.clone() else { return };
    st.net.call::<Value>(
        Method::Put,
        &format!("/comment/{id}"),
        Some(json!({ "body": body })),
        move |st, res| match res {
            Ok(_) => {
                if let Some(side) = st.team.side.as_mut() {
                    if side.editing.as_ref().is_some_and(|e| e.0 == id) {
                        side.editing = None;
                    }
                }
                load_comments(st);
            }
            Err(e) => st.error(e.msg),
        },
    );
}

/// (Re)load the version history of the side panel's document.
pub fn load_history(st: &mut State) {
    let Some(doc) = side_doc(st, SideKind::Changelog) else { return };
    let Some(side) = side_for(st, SideKind::Changelog, &doc) else {
        return;
    };
    if !side.history.begin() {
        return;
    }
    let path = format!("/history/{doc}");
    st.net.call::<Vec<Version>>(Method::Get, &path, None, move |st, res| {
        if let Some(side) = side_for(st, SideKind::Changelog, &doc) {
            if side.history.finish(res) {
                load_history(st);
            }
        }
    });
}

fn load_fork_info(st: &mut State) {
    let Some(doc) = side_doc(st, SideKind::Info) else { return };
    let path = format!("/collections/{doc}/fork");
    st.net.call::<ForkInfo>(Method::Get, &path, None, move |st, res| {
        if let Some(side) = side_for(st, SideKind::Info, &doc) {
            side.fork = Load::from(res);
        }
    });
}

fn feed_mut<'a>(st: &'a mut State, ws: &str) -> Option<&'a mut Feed> {
    st.team.side.as_mut()?.feed.as_mut().filter(|f| f.ws == ws)
}

/// Load the open workspace's team updates (`before`: older posts, "Show earlier").
pub fn load_notices(st: &mut State, before: Option<i64>) {
    let Some(ws) = st.team.side.as_ref().and_then(|s| s.feed.as_ref()).map(|f| f.ws.clone()) else {
        return;
    };
    if !st.me.as_ref().is_some_and(|m| m.notices) {
        if let Some(f) = feed_mut(st, &ws) {
            f.notices = Load::Ready(vec![]);
        }
        return;
    }
    let q = before.map(|b| format!("?before={b}")).unwrap_or_default();
    st.net
        .call::<NoticePage>(Method::Get, &format!("/workspaces/{ws}/notices{q}"), None, move |st, res| {
            let Some(f) = feed_mut(st, &ws) else { return };
            match res {
                Ok(mut page) => {
                    // (oldest first, as the panel reads top to bottom)
                    f.more = page.more;
                    match (before, f.notices.ready_mut()) {
                        (Some(_), Some(list)) => {
                            page.notices.append(list);
                            *list = page.notices;
                        }
                        _ => f.notices = Load::Ready(page.notices),
                    }
                    let last = f.notices.ready().and_then(|l| l.iter().map(|n| n.id).max());
                    if let (None, Some(last)) = (before, last) {
                        mark_read(st, &ws, last);
                    } else if before.is_none() {
                        st.team.unread.insert(ws, 0);
                    }
                }
                Err(e) => f.notices = Load::Failed(e.msg),
            }
        });
}

fn mark_read(st: &mut State, ws: &str, last_id: i64) {
    st.team.unread.insert(ws.to_string(), 0);
    st.net.call::<Value>(
        Method::Post,
        &format!("/workspaces/{ws}/notices/read"),
        Some(json!({ "last_id": last_id })),
        |_, _| {},
    );
}

/// Post the drafted team update (with the attached request, if any).
pub fn post_notice(st: &mut State) {
    let Some(side) = st.team.side.as_mut() else { return };
    let Some(f) = side.feed.as_mut() else { return };
    let body = f.draft.trim().to_string();
    if f.busy || (body.is_empty() && f.attach.is_none()) {
        return;
    }
    f.busy = true;
    let ws = f.ws.clone();
    let body = json!({ "body": body, "item_id": f.attach });
    st.net
        .call::<Notice>(Method::Post, &format!("/workspaces/{ws}/notices"), Some(body), move |st, res| {
            if let Some(f) = feed_mut(st, &ws) {
                f.busy = false;
                if let Ok(n) = &res {
                    f.draft.clear();
                    f.attach = None;
                    if let Some(list) = f.notices.ready_mut() {
                        if !list.iter().any(|x| x.id == n.id) {
                            list.push(n.clone());
                        }
                    }
                }
            }
            if let Err(e) = res {
                st.error(e.msg);
            }
        });
}

/// Load the workspace's activity (`before`: older entries, "Load more").
pub fn load_activity(st: &mut State, before: Option<i64>) {
    let Some(ws) = st.team.side.as_ref().and_then(|s| s.feed.as_ref()).map(|f| f.ws.clone()) else {
        return;
    };
    let Some(f) = feed_mut(st, &ws) else { return };
    if before.is_none() && !f.activity.begin() {
        return;
    }
    let q = before.map(|b| format!("?before={b}")).unwrap_or_default();
    st.net
        .call::<Vec<Version>>(Method::Get, &format!("/workspaces/{ws}/activity{q}"), None, move |st, res| {
            let Some(f) = feed_mut(st, &ws) else { return };
            if let Ok(v) = &res {
                f.activity_more = v.len() == 50;
            }
            match (before, res) {
                (Some(_), Ok(more)) => {
                    if let Some(list) = f.activity.load.ready_mut() {
                        list.extend(more);
                    }
                }
                (Some(_), Err(e)) => st.error(e.msg),
                (None, res) => {
                    if f.activity.finish(res) {
                        load_activity(st, None);
                    }
                }
            }
        });
}

// ---------------------------------------------------------------------------------------------
// calls: left lists (mock servers, monitors)

/// Open (or close) a left list.
pub fn toggle_left(st: &mut State, kind: LeftKind) {
    if st.team.left.as_ref().is_some_and(|l| l.kind == kind) && !st.settings.sidebar_hidden {
        st.settings.sidebar_hidden = true;
        st.settings.save();
        return;
    }
    st.team.left = Some(Left {
        kind,
        ws: String::new(),
        mocks: HashMap::new(),
        monitors: HashMap::new(),
    });
    if st.settings.sidebar_hidden {
        st.settings.sidebar_hidden = false;
        st.settings.save();
    }
}

/// Load what the left list shows, for every collection not asked yet.
pub fn sync_left(st: &mut State) {
    let Some(ws) = st.workspace_id.clone() else { return };
    let Some(left) = st.team.left.as_mut() else { return };
    if left.ws != ws {
        left.ws = ws.clone();
        left.mocks.clear();
        left.monitors.clear();
    }
    let kind = left.kind;
    let missing: Vec<String> = st
        .collections
        .iter()
        .map(|c| c.id.clone())
        .filter(|id| match kind {
            LeftKind::Mocks => !left.mocks.contains_key(id),
            LeftKind::Monitors => !left.monitors.contains_key(id),
        })
        .collect();
    for id in missing {
        load_left_row(st, kind, &ws, id);
    }
}

fn left_mut<'a>(st: &'a mut State, kind: LeftKind, ws: &str) -> Option<&'a mut Left> {
    st.team.left.as_mut().filter(|l| l.kind == kind && l.ws == ws)
}

fn load_left_row(st: &mut State, kind: LeftKind, ws: &str, id: String) {
    let ws = ws.to_string();
    match kind {
        LeftKind::Mocks => {
            if let Some(l) = left_mut(st, kind, &ws) {
                l.mocks.insert(id.clone(), Load::Loading);
            }
            st.net
                .call::<Token1>(Method::Get, &format!("/collections/{id}/mock"), None, move |st, res| {
                    if let Some(l) = left_mut(st, kind, &ws) {
                        l.mocks.insert(id, Load::from(res.map(|t| t.token)));
                    }
                });
        }
        LeftKind::Monitors => {
            if let Some(l) = left_mut(st, kind, &ws) {
                l.monitors.insert(id.clone(), Load::Loading);
            }
            st.net
                .call::<Option<Monitor>>(Method::Get, &format!("/collections/{id}/monitor"), None, move |st, res| {
                    if let Some(l) = left_mut(st, kind, &ws) {
                        l.monitors.insert(id, Load::from(res));
                    }
                });
        }
    }
}

/// Forget a collection's row in the left list, so it is asked again (after a dialog changed it).
fn stale_left(st: &mut State, collection: &str) {
    if let Some(l) = st.team.left.as_mut() {
        l.mocks.remove(collection);
        l.monitors.remove(collection);
    }
}

// ---------------------------------------------------------------------------------------------
// calls: workspaces and teams

/// Open a dialog and load what it needs.
pub fn open(st: &mut State, d: Dialog) {
    st.team.dialog = Some(d);
    match &st.team.dialog {
        Some(Dialog::Workspace(w)) => {
            let id = w.id.clone();
            load_workspace_members(st, &id);
        }
        Some(Dialog::Team(t)) => {
            let id = t.id.clone();
            ensure_team_url(st);
            load_team(st, &id);
        }
        Some(Dialog::Account(_)) => load_account(st),
        Some(Dialog::Version(v)) => {
            let id = v.id;
            st.net
                .call::<Version>(Method::Get, &format!("/versions/{id}"), None, move |st, res| {
                    if let Some(Dialog::Version(v)) = st.team.dialog.as_mut() {
                        if v.id == id {
                            v.ver = Load::from(res);
                        }
                    }
                });
        }
        Some(Dialog::ForkStatus(f)) => {
            let id = f.collection.clone();
            st.net
                .call::<ForkInfo>(Method::Get, &format!("/collections/{id}/fork"), None, move |st, res| {
                    if let Some(Dialog::ForkStatus(f)) = st.team.dialog.as_mut() {
                        if f.collection == id {
                            f.info = Load::from(res);
                        }
                    }
                });
        }
        Some(Dialog::Merge(m)) => {
            let (id, dir) = (m.collection.clone(), if m.pull { "pull" } else { "merge" });
            st.net
                .call::<Plan>(Method::Get, &format!("/collections/{id}/merge?dir={dir}"), None, move |st, res| {
                    if let Some(Dialog::Merge(m)) = st.team.dialog.as_mut() {
                        if m.collection == id {
                            m.plan = Load::from(res);
                        }
                    }
                });
        }
        Some(Dialog::Share(l)) | Some(Dialog::Mock(l)) => {
            let share = matches!(st.team.dialog, Some(Dialog::Share(_)));
            let id = l.collection.clone();
            let what = if share { "share" } else { "mock" };
            ensure_team_url(st);
            st.net
                .call::<Token1>(Method::Get, &format!("/collections/{id}/{what}"), None, move |st, res| {
                    if let Some(Dialog::Share(l) | Dialog::Mock(l)) = st.team.dialog.as_mut() {
                        if l.collection == id {
                            l.token = Load::from(res.map(|t| t.token));
                        }
                    }
                });
        }
        Some(Dialog::Monitor(m)) => {
            let id = m.collection.clone();
            st.net
                .call::<Option<Monitor>>(Method::Get, &format!("/collections/{id}/monitor"), None, move |st, res| {
                    show_monitor(st, &id, res)
                });
        }
        Some(Dialog::Roles(r)) => {
            let id = r.collection.clone();
            load_roles(st, &id);
        }
        _ => {}
    }
}

/// The address teammates use for this server (asked once, for links made on localhost).
fn ensure_team_url(st: &mut State) {
    if st.team.team_url.is_some() {
        return;
    }
    st.team.team_url = Some(String::new());
    st.net.call::<Value>(Method::Get, "/info", None, |st, res| {
        if let Ok(v) = res {
            st.team.team_url = Some(v["team_url"].as_str().unwrap_or("").to_string());
        }
    });
}

/// Create a workspace and open it.
pub fn create_workspace(st: &mut State, name: String, team: Option<String>, private: bool) {
    let body = json!({ "name": name.trim(), "team_id": team, "private": private && team.is_some() });
    st.net
        .call::<apiferry_core::WorkspaceInfo>(Method::Post, "/workspaces", Some(body), |st, res| match res {
            Ok(w) => {
                let (id, private) = (w.id.clone(), w.private);
                if let Some(me) = st.me.as_mut() {
                    if !me.workspaces.iter().any(|x| x.id == w.id) {
                        me.workspaces.push(w);
                    }
                }
                st.team.dialog = None;
                st.switch_workspace(id.clone());
                if private {
                    // next step for a private workspace: choose who is in it
                    open(st, workspace_dialog(st, &id));
                }
            }
            Err(e) => st.error(e.msg),
        });
}

/// Create a team (with a first workspace) and open its settings.
pub fn create_team(st: &mut State, name: String) {
    #[derive(Deserialize)]
    struct Made {
        team: apiferry_core::TeamInfo,
        workspace: apiferry_core::WorkspaceInfo,
    }
    st.net
        .call::<Made>(Method::Post, "/teams", Some(json!({ "name": name.trim() })), |st, res| match res {
            Ok(m) => {
                let (tid, wid) = (m.team.id.clone(), m.workspace.id.clone());
                if let Some(me) = st.me.as_mut() {
                    if !me.teams.iter().any(|x| x.id == m.team.id) {
                        me.teams.push(m.team);
                    }
                    if !me.workspaces.iter().any(|x| x.id == m.workspace.id) {
                        me.workspaces.push(m.workspace);
                    }
                }
                st.switch_workspace(wid);
                open(st, team_dialog(st, &tid));
            }
            Err(e) => st.error(e.msg),
        });
}

/// A fresh workspace settings dialog.
pub fn workspace_dialog(st: &State, id: &str) -> Dialog {
    let name = st
        .me
        .as_ref()
        .and_then(|m| m.workspaces.iter().find(|w| w.id == id))
        .map(|w| w.name.clone())
        .unwrap_or_default();
    Dialog::Workspace(WorkspaceDlg {
        id: id.into(),
        name,
        members: Load::Loading,
        teammates: vec![],
        add_user: None,
        add_role: Role::Editor,
        move_to: None,
        tab: WsTab::General,
    })
}

/// A fresh team dialog.
pub fn team_dialog(st: &State, id: &str) -> Dialog {
    let name = st
        .me
        .as_ref()
        .and_then(|m| m.teams.iter().find(|t| t.id == id))
        .map(|t| t.name.clone())
        .unwrap_or_default();
    Dialog::Team(TeamDlg {
        id: id.into(),
        name,
        members: Load::Loading,
        email: String::new(),
        role: Role::Editor,
        temp: None,
        invites: vec![],
        invite_role: Role::Editor,
        new_link: None,
        tab: TeamTab::Members,
        search: String::new(),
        ws_search: String::new(),
    })
}

fn ws_dlg<'a>(st: &'a mut State, id: &str) -> Option<&'a mut WorkspaceDlg> {
    match st.team.dialog.as_mut() {
        Some(Dialog::Workspace(w)) if w.id == id => Some(w),
        _ => None,
    }
}

fn team_dlg<'a>(st: &'a mut State, id: &str) -> Option<&'a mut TeamDlg> {
    match st.team.dialog.as_mut() {
        Some(Dialog::Team(t)) if t.id == id => Some(t),
        _ => None,
    }
}

/// Load a workspace's people (and its team's, to add one).
pub fn load_workspace_members(st: &mut State, id: &str) {
    let wid = id.to_string();
    st.net
        .call::<Vec<Member>>(Method::Get, &format!("/workspaces/{wid}/members"), None, move |st, res| {
            if let Some(w) = ws_dlg(st, &wid) {
                w.members = Load::from(res);
            }
        });
    let team = st
        .me
        .as_ref()
        .and_then(|m| m.workspaces.iter().find(|w| w.id == id))
        .and_then(|w| w.team_id.clone());
    if let Some(t) = team {
        let wid = id.to_string();
        st.net
            .call::<Vec<Member>>(Method::Get, &format!("/teams/{t}/members"), None, move |st, res| {
                if let Some(w) = ws_dlg(st, &wid) {
                    w.teammates = res.unwrap_or_default();
                }
            });
    }
}

/// Change a workspace (name, private, team) and say so.
pub fn update_workspace(st: &mut State, id: &str, body: Value, done: &'static str) {
    st.net
        .call::<Value>(Method::Put, &format!("/workspaces/{id}"), Some(body), move |st, res| match res {
            Ok(_) => {
                st.toast(done);
                st.refresh_me();
            }
            Err(e) => st.error(e.msg),
        });
}

/// Give a teammate their own role in a workspace.
pub fn set_workspace_member(st: &mut State, ws: &str, user: &str, role: Role, add: bool) {
    let wid = ws.to_string();
    let (method, path, body) = if add {
        (
            Method::Post,
            format!("/workspaces/{ws}/members"),
            json!({ "user_id": user, "role": role }),
        )
    } else {
        (Method::Put, format!("/workspaces/{ws}/members/{user}"), json!({ "role": role }))
    };
    st.net.call::<Value>(method, &path, Some(body), move |st, res| {
        match res {
            Ok(_) if add => st.toast("Added to the workspace"),
            Ok(_) => {}
            Err(e) => st.error(e.msg),
        }
        load_workspace_members(st, &wid);
    });
}

/// Load a team's people and its invite links (links only for its admins).
pub fn load_team(st: &mut State, id: &str) {
    let tid = id.to_string();
    st.net
        .call::<Vec<Member>>(Method::Get, &format!("/teams/{tid}/members"), None, move |st, res| {
            if let (Ok(list), Some((id, crew))) = (&res, st.team.crew.as_mut()) {
                if *id == tid {
                    *crew = Load::Ready(list.clone());
                }
            }
            if let Some(t) = team_dlg(st, &tid) {
                t.members = Load::from(res);
            }
        });
    if my_team_role(st, id).is_some_and(|r| r.can_manage()) {
        let tid = id.to_string();
        st.net
            .call::<Vec<Invite>>(Method::Get, &format!("/teams/{tid}/invites"), None, move |st, res| {
                if let Some(t) = team_dlg(st, &tid) {
                    t.invites = res.unwrap_or_default();
                }
            });
    }
}

/// The open workspace's team people, for the top bar: fetched once per team (and again after a
/// change to its members). Personal workspaces and "This computer" have none.
pub fn ensure_crew(st: &mut State) {
    let tid = st.workspace().and_then(|w| w.team_id.clone());
    let Some(tid) = tid else {
        st.team.crew = None;
        return;
    };
    if let Some((id, load)) = st.team.crew.as_ref() {
        let retry = matches!(load, Load::Failed(_))
            && st
                .team
                .crew_failed
                .is_some_and(|t| t.elapsed() >= std::time::Duration::from_secs(30));
        if *id == tid && !retry {
            return;
        }
    }
    st.team.crew = Some((tid.clone(), Load::Loading));
    st.net
        .call::<Vec<Member>>(Method::Get, &format!("/teams/{tid}/members"), None, move |st, res| {
            if let Some((id, crew)) = st.team.crew.as_mut() {
                if *id == tid {
                    *crew = Load::from(res);
                    st.team.crew_failed = matches!(crew, Load::Failed(_)).then(std::time::Instant::now);
                }
            }
        });
}

/// Add someone to a team by email.
pub fn add_member(st: &mut State, team: &str) {
    let Some(t) = team_dlg(st, team) else { return };
    let body = json!({ "email": t.email.trim(), "role": t.role });
    let tid = team.to_string();
    st.net.call::<Value>(
        Method::Post,
        &format!("/teams/{tid}/members"),
        Some(body),
        move |st, res| match res {
            Ok(v) => {
                let temp = v["temp_password"].as_str().map(String::from);
                let who = v.pointer("/user/email").and_then(|e| e.as_str()).unwrap_or("").to_string();
                if let Some(t) = team_dlg(st, &tid) {
                    t.email.clear();
                    t.temp = temp.clone().map(|p| (who, p));
                }
                if temp.is_none() {
                    st.toast("Added to the team");
                }
                load_team(st, &tid);
            }
            Err(e) => st.error(e.msg),
        },
    );
}

/// Change someone's role in a team.
pub fn set_member_role(st: &mut State, team: &str, user: &str, role: Role) {
    let tid = team.to_string();
    st.net.call::<Value>(
        Method::Put,
        &format!("/teams/{team}/members/{user}"),
        Some(json!({ "role": role })),
        move |st, res| {
            if let Err(e) = res {
                st.error(e.msg);
            }
            load_team(st, &tid);
        },
    );
}

/// Make an invite link and copy it.
pub fn create_invite(st: &mut State, team: &str) {
    let Some(t) = team_dlg(st, team) else { return };
    let body = json!({ "role": t.invite_role, "days": 7 });
    let tid = team.to_string();
    st.net.call::<Value>(
        Method::Post,
        &format!("/teams/{tid}/invites"),
        Some(body),
        move |st, res| match res {
            Ok(v) => {
                let l = link(st, "invite", v["token"].as_str().unwrap_or(""));
                st.team.copy = Some(l.clone());
                st.toast("Invite link copied");
                if let Some(t) = team_dlg(st, &tid) {
                    t.new_link = Some(l);
                }
                load_team(st, &tid);
            }
            Err(e) => st.error(e.msg),
        },
    );
}

/// Rename a team.
pub fn rename_team(st: &mut State, team: &str, name: String) {
    st.net.call::<Value>(
        Method::Put,
        &format!("/teams/{team}"),
        Some(json!({ "name": name.trim() })),
        |st, res| match res {
            Ok(_) => st.toast("Team renamed"),
            Err(e) => st.error(e.msg),
        },
    );
}

// ---------------------------------------------------------------------------------------------
// calls: account

fn account(st: &mut State) -> Option<&mut AccountDlg> {
    match st.team.dialog.as_mut() {
        Some(Dialog::Account(a)) => Some(a),
        _ => None,
    }
}

pub(crate) fn load_account(st: &mut State) {
    if is_local(st) {
        if let Some(a) = account(st) {
            a.totp = Load::Ready(None);
        }
    } else {
        st.net.call::<Value>(Method::Get, "/me/2fa", None, |st, res| {
            if let Some(a) = account(st) {
                a.totp = Load::from(res.map(|v| v["enabled"].as_bool()));
            }
        });
    }
    load_tokens(st);
}

fn load_tokens(st: &mut State) {
    st.net.call::<Vec<Token>>(Method::Get, "/tokens", None, |st, res| {
        if let Ok(l) = &res {
            st.team.tokens = l.clone();
        }
        if let Some(a) = account(st) {
            a.tokens = Load::from(res);
        }
    });
}

/// Keep the tokens (and their AI tools) fresh while connected to a server: asked once, then at
/// most every minute. Called every frame; returns when to look again.
pub fn tick_tokens(st: &mut State) -> Option<std::time::Duration> {
    // every 5 s (for 10 minutes) while a tool being connected hasn't shown up yet
    let fast = matches!(&st.team.dialog, Some(Dialog::Account(a)) if {
        a.watch.as_ref().is_some_and(|w| w.1.elapsed().as_secs() < 600) && a.watching(&st.team.tokens) == Some(None)
    });
    let every = std::time::Duration::from_secs(if fast { 5 } else { 60 });
    let (crate::state::Conn::Server(_), Some(me)) = (&st.conn, st.me.as_ref()) else {
        return None;
    };
    let key = format!("{}|{}", st.conn.key(), me.user.id);
    match &st.team.tokens_at {
        Some((k, t)) if *k == key => {
            if t.elapsed() < every {
                return Some(every - t.elapsed());
            }
        }
        _ => st.team.tokens.clear(),
    }
    st.team.tokens_at = Some((key, std::time::Instant::now()));
    load_tokens(st);
    Some(every)
}

/// Save your own name.
pub fn save_name(st: &mut State) {
    let Some(a) = account(st) else { return };
    let body = json!({ "name": a.name.trim() });
    st.net
        .call::<apiferry_core::User>(Method::Put, "/me", Some(body), |st, res| match res {
            Ok(u) => {
                if let Some(me) = st.me.as_mut() {
                    me.user.name = u.name;
                }
                st.toast("Name changed");
            }
            Err(e) => st.error(e.msg),
        });
}

/// Change your password (also the first one after a temporary password).
pub fn change_password(st: &mut State) {
    let Some(a) = account(st) else { return };
    if a.busy {
        return;
    }
    a.busy = true;
    let body = json!({ "current": a.current, "new": a.new });
    st.net.call::<Value>(Method::Post, "/auth/password", Some(body), |st, res| {
        let forced = st.me.as_ref().is_some_and(|m| m.must_change);
        if let Some(a) = account(st) {
            a.busy = false;
            if res.is_ok() {
                a.current.clear();
                a.new.clear();
            }
        }
        match res {
            Ok(_) => {
                if let Some(me) = st.me.as_mut() {
                    me.must_change = false;
                }
                // first sign-in: the name typed beside the new password, if it changed
                let named = account(st).map(|a| a.name.trim().to_string()).unwrap_or_default();
                if forced && !named.is_empty() && st.me.as_ref().is_some_and(|m| m.user.name != named) {
                    save_name(st);
                }
                st.toast("Password changed");
                if forced {
                    st.team.dialog = None;
                }
            }
            Err(e) => st.error(e.msg),
        }
    });
}

/// Two-step sign-in: start (a new secret), turn on (first code) or turn off (a current code).
pub fn totp(st: &mut State, step: &'static str) {
    let Some(a) = account(st) else { return };
    let body = (step != "setup").then(|| json!({ "code": a.code.trim() }));
    st.net
        .call::<Value>(Method::Post, &format!("/me/2fa/{step}"), body, move |st, res| {
            let Some(a) = account(st) else { return };
            match res {
                Ok(v) if step == "setup" => {
                    a.setup = Some((v["secret"].as_str().unwrap_or("").into(), v["uri"].as_str().unwrap_or("").into()));
                }
                Ok(v) => {
                    a.setup = None;
                    a.code.clear();
                    a.totp = Load::Ready(v["enabled"].as_bool());
                    st.toast(if step == "enable" {
                        "Two-step sign-in is on"
                    } else {
                        "Two-step sign-in is off"
                    });
                }
                Err(e) => st.error(e.msg),
            }
        });
}

/// Make a token named after the AI tool (" 2", " 3" if taken) and watch for the tool to use it.
pub fn create_connect(st: &mut State, tool: &str) {
    let Some(a) = account(st) else { return };
    let taken = |n: &str| a.tokens.ready().is_some_and(|l| l.iter().any(|t| t.name == n));
    let mut name = tool.to_string();
    let mut i = 2;
    while taken(&name) {
        name = format!("{tool} {i}");
        i += 1;
    }
    let body = json!({ "name": name });
    st.net.call::<Value>(Method::Post, "/tokens", Some(body), move |st, res| match res {
        Ok(v) => {
            if let Some(a) = account(st) {
                a.new_token = v["token"].as_str().map(String::from);
                a.watch = Some((name, std::time::Instant::now()));
            }
            load_tokens(st);
        }
        Err(e) => st.error(e.msg),
    });
}

/// Make an API token (its secret is shown once).
pub fn create_token(st: &mut State) {
    let Some(a) = account(st) else { return };
    let body = json!({ "name": a.token_name.trim() });
    st.net.call::<Value>(Method::Post, "/tokens", Some(body), |st, res| match res {
        Ok(v) => {
            if let Some(a) = account(st) {
                a.token_name.clear();
                a.new_token = v["token"].as_str().map(String::from);
            }
            load_tokens(st);
        }
        Err(e) => st.error(e.msg),
    });
}

// ---------------------------------------------------------------------------------------------
// calls: collections (versions, fork, merge, share, mock, monitor, roles)

/// Put a version back.
pub fn restore(st: &mut State, id: i64) {
    if let Some(Dialog::Version(v)) = st.team.dialog.as_mut() {
        v.busy = true;
    }
    st.net
        .call::<Value>(Method::Post, &format!("/versions/{id}/restore"), None, move |st, res| {
            if let Some(Dialog::Version(v)) = st.team.dialog.as_mut() {
                v.busy = false;
            }
            match res {
                Ok(_) => {
                    st.toast("Restored");
                    if matches!(&st.team.dialog, Some(Dialog::Version(v)) if v.id == id) {
                        st.team.dialog = None;
                    }
                }
                Err(e) => st.error(e.msg),
            }
        });
}

/// Fork a collection into a workspace.
pub fn fork(st: &mut State) {
    let Some(Dialog::Fork(f)) = st.team.dialog.as_mut() else { return };
    let Some(ws) = f.workspace.clone() else { return };
    f.busy = true;
    let body = json!({ "workspace_id": ws, "name": f.name.trim() });
    st.net.call::<Collection>(
        Method::Post,
        &format!("/collections/{}/fork", f.collection),
        Some(body),
        |st, res| {
            if let Some(Dialog::Fork(f)) = st.team.dialog.as_mut() {
                f.busy = false;
            }
            match res {
                Ok(c) => {
                    st.team.dialog = None;
                    if st.workspace_id.as_deref() == Some(c.workspace_id.as_str()) {
                        st.toast("Fork created");
                    } else {
                        st.toast("Fork created in the other workspace: open it from the workspace menu");
                    }
                }
                Err(e) => st.error(e.msg),
            }
        },
    );
}

/// Write a merge (fork to source) or pull (source to fork).
pub fn merge(st: &mut State) {
    let Some(Dialog::Merge(m)) = st.team.dialog.as_mut() else { return };
    m.busy = true;
    let pull = m.pull;
    let body = json!({ "dir": if pull { "pull" } else { "merge" } });
    st.net.call::<Value>(
        Method::Post,
        &format!("/collections/{}/merge", m.collection),
        Some(body),
        move |st, res| {
            if let Some(Dialog::Merge(m)) = st.team.dialog.as_mut() {
                m.busy = false;
            }
            match res {
                Ok(_) => {
                    st.team.dialog = None;
                    st.toast(if pull {
                        "Pulled the source's changes into this fork"
                    } else {
                        "Merged into the source"
                    });
                }
                Err(e) => st.error(e.msg),
            }
        },
    );
}

/// Make a share link or mock server (`share`: which), or revoke / delete it.
pub fn link_call(st: &mut State, collection: &str, share: bool, make: bool) {
    let what = if share { "share" } else { "mock" };
    if let Some(Dialog::Share(l) | Dialog::Mock(l)) = st.team.dialog.as_mut() {
        l.busy = true;
    }
    let id = collection.to_string();
    let path = format!("/collections/{id}/{what}");
    let (method, body) = if make {
        (Method::Post, Some(json!({})))
    } else {
        (Method::Delete, None)
    };
    st.net.call::<Token1>(method, &path, body, move |st, res| {
        stale_left(st, &id);
        let ok = res.is_ok();
        let token = match res {
            Ok(t) => t.token,
            Err(e) => {
                st.error(e.msg);
                None
            }
        };
        if ok {
            match (make, share, &token) {
                (true, true, Some(t)) => {
                    st.team.copy = Some(link(st, "share", t));
                    st.toast("Link copied");
                }
                (false, true, _) => st.toast("The link no longer works"),
                (false, false, _) => st.toast("Mock server deleted"),
                _ => {}
            }
        }
        if let Some(Dialog::Share(l) | Dialog::Mock(l)) = st.team.dialog.as_mut() {
            if l.collection == id {
                l.busy = false;
                if ok {
                    l.token = Load::Ready(token);
                }
            }
        }
    });
}

/// Revoke a share link or delete a mock server (from a confirm, with no dialog open).
fn drop_link(st: &mut State, collection: &str, share: bool) {
    let what = if share { "share" } else { "mock" };
    let id = collection.to_string();
    st.net
        .call::<Value>(Method::Delete, &format!("/collections/{id}/{what}"), None, move |st, res| {
            stale_left(st, &id);
            match res {
                Ok(_) => {
                    st.toast(if share { "The link no longer works" } else { "Mock server deleted" });
                    if let Some(Dialog::Share(l) | Dialog::Mock(l)) = st.team.dialog.as_mut() {
                        if l.collection == id {
                            l.token = Load::Ready(None);
                        }
                    }
                }
                Err(e) => st.error(e.msg),
            }
        });
}

/// Create an environment with `baseUrl` set to a mock server's address.
pub fn mock_env(st: &mut State, name: String, url: String) {
    let Some(ws) = st.workspace_id.clone() else { return };
    let body = json!({ "name": name, "variables": [{ "key": "baseUrl", "value": url, "enabled": true }] });
    st.net.call::<Environment>(
        Method::Post,
        &format!("/workspaces/{ws}/environments"),
        Some(body),
        |st, res| match res {
            Ok(e) => {
                st.toast(format!("Created the environment \"{}\"", e.name));
                st.apply(Event::EnvironmentUpserted {
                    workspace_id: String::new(),
                    environment: e,
                });
            }
            Err(e) => st.error(e.msg),
        },
    );
}

fn show_monitor(st: &mut State, id: &str, res: Result<Option<Monitor>, ApiErr>) {
    stale_left(st, id);
    let Some(Dialog::Monitor(m)) = st.team.dialog.as_mut() else {
        if let Err(e) = res {
            st.error(e.msg);
        }
        return;
    };
    if m.collection != id {
        return;
    }
    m.busy = false;
    match res {
        Ok(v) => {
            if let Some(v) = &v {
                m.every = v.every_min;
                m.env = v.environment_id.clone();
            }
            m.mon = Load::Ready(v);
        }
        Err(e) => {
            if m.mon.ready().is_none() {
                m.mon = Load::Failed(e.msg.clone());
            }
            st.error(e.msg);
        }
    }
}

/// Save the monitor ("put", with `enabled`), run it now ("run") or delete it ("delete").
pub fn monitor_call(st: &mut State, what: &'static str, enabled: bool) {
    let Some(Dialog::Monitor(m)) = st.team.dialog.as_mut() else {
        return;
    };
    m.busy = true;
    let id = m.collection.clone();
    let body = json!({ "every_min": m.every, "environment_id": m.env, "enabled": enabled });
    let base = format!("/collections/{id}/monitor");
    let (method, path, body) = match what {
        "run" => (Method::Post, format!("{base}/run"), None),
        "delete" => (Method::Delete, base, None),
        _ => (Method::Put, base, Some(body)),
    };
    st.net.call::<Value>(method, &path, body, move |st, res| {
        let res = res.map(|v| {
            if what == "delete" {
                None
            } else {
                serde_json::from_value::<Option<Monitor>>(v).ok().flatten()
            }
        });
        if what == "delete" && res.is_ok() {
            st.toast("Monitor deleted");
        }
        show_monitor(st, &id, res);
    });
}

fn delete_monitor(st: &mut State, id: &str) {
    let id = id.to_string();
    st.net.call::<Value>(
        Method::Delete,
        &format!("/collections/{id}/monitor"),
        None,
        move |st, res| match res {
            Ok(_) => {
                st.toast("Monitor deleted");
                show_monitor(st, &id, Ok(None));
            }
            Err(e) => st.error(e.msg),
        },
    );
}

/// Load the people of the workspace and their own roles on a collection.
pub fn load_roles(st: &mut State, collection: &str) {
    let Some(ws) = st.workspace_id.clone() else { return };
    let id = collection.to_string();
    st.net
        .call::<Vec<Value>>(Method::Get, &format!("/collections/{id}/roles"), None, move |st, res| {
            if let Some(Dialog::Roles(r)) = st.team.dialog.as_mut() {
                if r.collection == id {
                    r.own = res
                        .unwrap_or_default()
                        .iter()
                        .filter_map(|v| Some((v["user_id"].as_str()?.to_string(), v["role"].as_str()?.to_string())))
                        .collect();
                }
            }
        });
    let id = collection.to_string();
    st.net
        .call::<Vec<Member>>(Method::Get, &format!("/workspaces/{ws}/members"), None, move |st, res| {
            if let Some(Dialog::Roles(r)) = st.team.dialog.as_mut() {
                if r.collection == id {
                    r.members = Load::from(res);
                }
            }
        });
}

/// Give someone Editor or Viewer on a collection ("" = their workspace role).
pub fn set_collection_role(st: &mut State, collection: &str, user: &str, role: &str) {
    let id = collection.to_string();
    let body = json!({ "role": if role.is_empty() { Value::Null } else { role.into() } });
    st.net.call::<Value>(
        Method::Put,
        &format!("/collections/{collection}/roles/{user}"),
        Some(body),
        move |st, res| {
            match res {
                Ok(_) => st.toast("Role saved"),
                Err(e) => st.error(e.msg),
            }
            load_roles(st, &id);
        },
    );
}

// ---------------------------------------------------------------------------------------------
// confirmed actions

/// Do what a confirmed question asked.
pub fn confirmed(st: &mut State, then: Then) {
    let del = |st: &mut State, path: String, done: Box<dyn FnOnce(&mut State) + Send>| {
        st.net.call::<Value>(Method::Delete, &path, None, move |st, res| match res {
            Ok(_) => done(st),
            Err(e) => st.error(e.msg),
        });
    };
    match then {
        #[cfg(windows)]
        Then::Shortcuts => {
            crate::winlink::create();
            st.toast("Shortcuts added");
        }
        Then::DeleteWorkspace(id) => {
            leaving(st, |w| w.id == id);
            del(
                st,
                format!("/workspaces/{id}"),
                Box::new(|st| {
                    st.team.dialog = None;
                    st.toast("Workspace deleted");
                    st.refresh_me();
                }),
            )
        }
        Then::DeleteTeam(id) => {
            leaving(st, |w| w.team_id.as_deref() == Some(id.as_str()));
            del(
                st,
                format!("/teams/{id}"),
                Box::new(|st| {
                    st.team.dialog = None;
                    st.toast("Team deleted");
                    st.refresh_me();
                }),
            )
        }
        Then::RemoveMember { team, user, leaving: me } => {
            if me {
                leaving(st, |w| w.team_id.as_deref() == Some(team.as_str()));
            }
            let tid = team.clone();
            del(
                st,
                format!("/teams/{team}/members/{user}"),
                Box::new(move |st| {
                    if me {
                        st.team.dialog = None;
                        st.toast("You left the team");
                        st.refresh_me();
                    } else {
                        load_team(st, &tid);
                    }
                }),
            )
        }
        Then::RemoveWorkspaceMember { ws, user } => {
            let w2 = ws.clone();
            del(
                st,
                format!("/workspaces/{ws}/members/{user}"),
                Box::new(move |st| load_workspace_members(st, &w2)),
            )
        }
        Then::MoveToTeam(id, t) => update_workspace(st, &id, json!({ "team_id": t }), "Moved: the team can see it now"),
        Then::MakePersonal(id) => update_workspace(st, &id, json!({ "team_id": null }), "This workspace is now personal"),
        Then::RevokeInvite { team, id } => del(
            st,
            format!("/invites/{id}"),
            Box::new(move |st| {
                st.toast("Invite link revoked");
                load_team(st, &team);
            }),
        ),
        Then::RevokeToken(id) => del(
            st,
            format!("/tokens/{id}"),
            Box::new(|st| {
                st.toast("Token revoked");
                load_tokens(st);
            }),
        ),
        Then::AdminRevokeToken(id) => del(
            st,
            format!("/admin/tokens/{id}"),
            Box::new(|st| {
                st.toast("Token revoked");
                load_ai_tools(st);
            }),
        ),
        Then::DeleteUser(id) => del(
            st,
            format!("/admin/users/{id}"),
            Box::new(|st| {
                st.toast("Account deleted");
                load_admin(st);
            }),
        ),
        Then::DeleteComment(id) => del(st, format!("/comment/{id}"), Box::new(load_comments)),
        Then::DeleteNotice(id) => del(
            st,
            format!("/notices/{id}"),
            Box::new(move |st| {
                if let Some(list) = st
                    .team
                    .side
                    .as_mut()
                    .and_then(|s| s.feed.as_mut())
                    .and_then(|f| f.notices.ready_mut())
                {
                    list.retain(|n| n.id != id);
                }
            }),
        ),
        Then::RevokeShare(id) => drop_link(st, &id, true),
        Then::DeleteMock(id) => drop_link(st, &id, false),
        Then::DeleteMonitor(id) => delete_monitor(st, &id),
    }
}

/// The open workspace is about to go away: move to another one first, as the web app does.
fn leaving(st: &mut State, gone: impl Fn(&apiferry_core::WorkspaceInfo) -> bool) {
    if !st.workspace().is_some_and(&gone) {
        return;
    }
    let next = st
        .me
        .as_ref()
        .and_then(|m| m.workspaces.iter().find(|w| !gone(w)))
        .map(|w| w.id.clone());
    if let Some(n) = next {
        let keep = st.team.dialog.take();
        st.switch_workspace(n);
        st.team.dialog = keep;
    }
}

/// An item's label for a team update: "POST Login" or a folder's name.
pub fn item_label(it: &Item) -> String {
    match &it.data {
        apiferry_core::ItemData::Request(r) => format!("{} {}", r.method, it.name),
        apiferry_core::ItemData::Folder(_) => it.name.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn comment(user: &str) -> Comment {
        Comment {
            id: 1,
            doc_id: "d".into(),
            user_id: user.into(),
            user_name: "Test User".into(),
            body: "hello".into(),
            at: 0,
            edited_at: 0,
        }
    }

    fn notice(id: i64, user: &str) -> Notice {
        Notice {
            id,
            workspace_id: "w1".into(),
            user_id: user.into(),
            user_name: "Test User".into(),
            body: "changed the login".into(),
            item_id: None,
            item_label: String::new(),
            at: 0,
        }
    }

    #[test]
    fn roles_never_above_your_own() {
        assert_eq!(assignable(Role::Editor), vec![Role::Viewer, Role::Editor]);
        assert_eq!(assignable(Role::Owner).len(), 4);
        assert_eq!(invite_roles(Role::Owner), vec![Role::Viewer, Role::Editor, Role::Admin]);
        assert_eq!(invite_roles(Role::Admin), vec![Role::Viewer, Role::Editor, Role::Admin]);
        assert_eq!(invite_roles(Role::Editor), vec![Role::Viewer, Role::Editor]);
    }

    #[test]
    fn who_may_change_and_remove() {
        assert!(can_change_role(Role::Admin, Role::Editor));
        assert!(can_change_role(Role::Admin, Role::Admin));
        assert!(!can_change_role(Role::Admin, Role::Owner));
        assert!(!can_change_role(Role::Editor, Role::Viewer));
        assert!(can_remove(Role::Viewer, Role::Viewer, true));
        assert!(!can_remove(Role::Viewer, Role::Viewer, false));
        assert!(can_remove(Role::Owner, Role::Owner, false));
    }

    #[test]
    fn comment_rights() {
        let c = comment("u1");
        assert!(can_edit_comment(&c, "u1"));
        assert!(!can_edit_comment(&c, "u2"));
        assert!(can_delete_comment(&c, "u1", Some(Role::Viewer)));
        assert!(!can_delete_comment(&c, "u2", Some(Role::Editor)));
        assert!(can_delete_comment(&c, "u2", Some(Role::Admin)));
        assert!(!can_delete_comment(&c, "u2", None));
    }

    #[test]
    fn diff_marks_changed_lines() {
        let d = diff("a\nb\nc", "a\nx\nc");
        assert_eq!(
            d,
            vec![
                (Line::Same, "a".into()),
                (Line::Added, "x".into()),
                (Line::Gone, "b".into()),
                (Line::Same, "c".into()),
            ]
        );
        assert!(diff("same\ntext", "same\ntext").iter().all(|l| l.0 == Line::Same));
        assert_eq!(diff("", "new"), vec![(Line::Added, "new".into())]);
        assert_eq!(diff("old", ""), vec![(Line::Gone, "old".into())]);
        // big texts (a large JSON body) take the quick way, without freezing the window
        let old: String = (0..40_000).map(|i| format!("line {i}\n")).collect();
        let new: String = (20_000..60_000).map(|i| format!("line {i}\n")).collect();
        let started = std::time::Instant::now();
        let d = diff(&old, &new);
        assert_eq!(d.iter().filter(|l| l.0 == Line::Gone).count(), 20_000);
        assert_eq!(d.iter().filter(|l| l.0 == Line::Added).count(), 20_000);
        assert!(started.elapsed().as_secs() < 2, "took {:?}", started.elapsed());
    }

    #[test]
    fn version_text_ignores_key_order_and_empty_fields() {
        let a = json!({ "data": { "b": 1, "a": "x", "empty": "", "none": null } });
        let b = json!({ "data": { "a": "x", "b": 1 } });
        assert_eq!(version_text("request", &a), version_text("request", &b));
        let c = json!({ "name": "Env", "variables": [], "rev": 3 });
        assert_eq!(version_text("environment", &c), "{\n  \"name\": \"Env\"\n}");
    }

    #[test]
    fn times_in_plain_words() {
        assert_eq!(ago(100, 110), "just now");
        assert_eq!(ago(0, 300), "5 min ago");
        assert_eq!(ago(0, 3600), "1 hour ago");
        assert_eq!(ago(0, 3 * 3600), "3 hours ago");
        assert_eq!(ago(0, 90_000), "yesterday");
        assert_eq!(ago(0, 3 * 86_400), "3 days ago");
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(1_709_510_400), "2024-03-04");
        assert_eq!(days_left(86_400 * 7, 0), 7);
        assert_eq!(days_left(1, 0), 1);
        assert_eq!(days_left(0, 10), 0);
    }

    #[test]
    fn links_use_the_team_address_only_for_localhost() {
        assert_eq!(
            link_base("http://127.0.0.1:4000", Some("https://api.example.com/")),
            "https://api.example.com"
        );
        assert_eq!(link_base("http://localhost:4000/", None), "http://localhost:4000");
        assert_eq!(
            link_base("https://team.example.com", Some("https://other.example.com")),
            "https://team.example.com"
        );
        assert_eq!(link_base("http://127.0.0.1:4000", Some("  ")), "http://127.0.0.1:4000");
    }

    #[test]
    fn fetch_coalesces_bursts() {
        let mut f: Fetch<u32> = Fetch::default();
        assert!(f.begin());
        assert!(!f.begin());
        assert!(!f.begin());
        assert!(f.finish(Ok(1)), "changes came in meanwhile: fetch once more");
        assert!(f.begin());
        assert!(!f.finish(Ok(2)));
        assert_eq!(f.load.ready(), Some(&2));
        assert!(f.begin());
        f.finish(Err(ApiErr {
            status: 500,
            msg: "down".into(),
            body: Value::Null,
        }));
        assert_eq!(f.load.ready(), Some(&2), "a failed refresh keeps the list");
    }

    #[test]
    fn notices_count_as_unread_unless_shown_or_mine() {
        let mut t = Team::default();
        let ev = |n: Notice| Event::NoticePosted {
            workspace_id: "w1".into(),
            notice: n,
        };
        assert!(t.apply(&ev(notice(1, "u2")), Some("w1"), "u1").is_empty());
        t.apply(&ev(notice(2, "u1")), Some("w1"), "u1");
        assert_eq!(t.unread.get("w1"), Some(&1));
        // the panel is open on w1: the post shows and is marked read
        let mut side = Side::new(SideKind::Updates, None);
        let mut feed = Feed::new("w1".into());
        feed.notices = Load::Ready(vec![notice(1, "u2")]);
        side.feed = Some(feed);
        t.side = Some(side);
        let out = t.apply(&ev(notice(3, "u2")), Some("w1"), "u1");
        assert_eq!(out, vec![Refresh::MarkRead("w1".into(), 3)]);
        // the same post again (our own reply and the live event) shows once
        t.apply(&ev(notice(3, "u2")), Some("w1"), "u1");
        let ids: Vec<i64> = t
            .side
            .as_ref()
            .unwrap()
            .feed
            .as_ref()
            .unwrap()
            .notices
            .ready()
            .unwrap()
            .iter()
            .map(|n| n.id)
            .collect();
        assert_eq!(ids, vec![1, 3]);
        t.apply(
            &Event::NoticeDeleted {
                workspace_id: "w1".into(),
                id: 1,
            },
            Some("w1"),
            "u1",
        );
        let ids: Vec<i64> = t
            .side
            .as_ref()
            .unwrap()
            .feed
            .as_ref()
            .unwrap()
            .notices
            .ready()
            .unwrap()
            .iter()
            .map(|n| n.id)
            .collect();
        assert_eq!(ids, vec![3]);
    }

    #[test]
    fn comment_and_history_events_refresh_the_open_panel() {
        let mut t = Team::default();
        let mut side = Side::new(SideKind::Comments, None);
        side.doc = Some("r1".into());
        t.side = Some(side);
        let ev = Event::CommentsChanged {
            workspace_id: "w1".into(),
            doc_id: "r1".into(),
            count: 4,
        };
        assert_eq!(t.apply(&ev, Some("w1"), "u1"), vec![Refresh::Comments]);
        assert_eq!(t.comment_counts.get("r1"), Some(&4));
        let other = Event::CommentsChanged {
            workspace_id: "w1".into(),
            doc_id: "r2".into(),
            count: 1,
        };
        assert!(t.apply(&other, Some("w1"), "u1").is_empty());

        let mut side = Side::new(SideKind::Changelog, None);
        side.doc = Some("r1".into());
        t.side = Some(side);
        let gone = Event::ItemsDeleted {
            workspace_id: "w1".into(),
            ids: vec!["r1".into()],
        };
        assert_eq!(t.apply(&gone, Some("w1"), "u1"), vec![Refresh::Changelog]);
        // another workspace's change is not ours
        assert!(t.apply(&gone, Some("w2"), "u1").is_empty());
    }

    #[test]
    fn plans_and_schedules() {
        assert!(Plan::default().is_empty());
        let p = Plan {
            settings: true,
            ..Default::default()
        };
        assert!(!p.is_empty());
        assert_eq!(every_label(60), "Every hour");
        assert_eq!(every_label(7), "Custom");
    }
}

// ---------------------------------------------------------------------------------------------
// server admin: people, password resets, server switches, audit log

/// Server admin, for the server's admins.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AdminPage {
    #[default]
    People,
    Requests,
    Tools,
    Server,
}

/// Someone with an account but no team, waiting for an admin to add them to one.
#[derive(Clone, Debug, Deserialize)]
pub struct AccessReq {
    pub created_at: i64,
    pub user: apiferry_core::User,
}

/// A "Forgot password?" request waiting for an admin.
#[derive(Clone, Debug, Deserialize)]
pub struct ResetReq {
    pub id: String,
    pub ip: String,
    pub created_at: i64,
    pub user: apiferry_core::User,
}

/// A reset code an admin just made, to tell the person (shown once).
#[derive(Clone, Debug, Deserialize)]
pub struct IssuedCode {
    pub code: String,
    pub name: String,
    pub email: String,
    pub minutes: i64,
}

/// One line of the audit log.
#[derive(Clone, Debug, Deserialize)]
pub struct AuditRow {
    pub at: i64,
    pub actor: String,
    pub ip: String,
    pub action: String,
    pub target: String,
}

#[derive(Default)]
pub struct AdminDlg {
    pub page: AdminPage,
    pub users: Load<Vec<apiferry_core::User>>,
    /// People not in a team yet: "invited" (hasn't signed in) or "waiting" (asking to join).
    pub pending: std::collections::HashMap<String, String>,
    pub requests: Load<Vec<ResetReq>>,
    pub audit: Load<Vec<AuditRow>>,
    /// AI tools in use, and the filter: 0 active now, 1 today, 2 all.
    pub tools: Load<Vec<AiRow>>,
    pub tools_filter: u8,
    pub search: String,
    pub new_name: String,
    pub new_email: String,
    pub new_admin: bool,
    /// (email, temporary password) of an account just made (shown once).
    pub created: Option<(String, String)>,
    pub code: Option<IssuedCode>,
    pub busy: bool,
    /// People with an account but no team, waiting for an admin to add them to one.
    pub access: Vec<AccessReq>,
    /// Team backup to Git: the server's answer (setting, git installed, last result).
    pub git: Load<Value>,
    /// The setting being edited.
    pub git_cfg: GitCfg,
}

/// Team backup to Git, as the admin page edits it (the server's `/admin/git-backup`).
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(default)]
pub struct GitCfg {
    pub on: bool,
    pub folder: String,
    pub remote: String,
    pub secrets: bool,
}

fn admin(st: &mut State) -> Option<&mut AdminDlg> {
    match st.team.dialog.as_mut() {
        Some(Dialog::Admin(a)) => Some(a),
        _ => None,
    }
}

/// Whether Server admin is offered: a team server where this person is an admin.
pub fn can_admin(st: &State) -> bool {
    !is_local(st) && st.me.as_ref().is_some_and(|m| m.user.is_admin)
}

/// Open Server admin on a page.
pub fn open_admin(st: &mut State, page: AdminPage) {
    st.team.dialog = Some(Dialog::Admin(Box::new(AdminDlg {
        page,
        ..Default::default()
    })));
    load_admin(st);
}

pub fn load_admin(st: &mut State) {
    st.net.call::<Vec<Value>>(Method::Get, "/admin/users", None, |st, res| {
        if let Some(a) = admin(st) {
            let res = res.map(|rows| {
                a.pending = rows
                    .iter()
                    .filter_map(|v| Some((v["id"].as_str()?.to_string(), v["status"].as_str()?.to_string())))
                    .collect();
                rows.into_iter()
                    .filter_map(|v| serde_json::from_value(v).ok())
                    .collect::<Vec<apiferry_core::User>>()
            });
            a.users = Load::from(res);
        }
    });
    load_requests(st);
    st.net.call::<Vec<AuditRow>>(Method::Get, "/admin/audit", None, |st, res| {
        if let Some(a) = admin(st) {
            a.audit = Load::from(res);
        }
    });
    load_git(st);
    load_ai_tools(st);
}

fn load_ai_tools(st: &mut State) {
    st.net.call::<Vec<AiRow>>(Method::Get, "/admin/ai-tools", None, |st, res| {
        if let Some(a) = admin(st) {
            // open on the first filter that has something in it
            if let Ok(l) = &res {
                let n = |lim: i64| l.iter().filter(|r| r.seen_ago < lim).count();
                a.tools_filter = if n(300) > 0 {
                    0
                } else if n(86_400) > 0 {
                    1
                } else {
                    2
                };
            }
            a.tools = match res {
                Err(e) if e.status == 404 => Load::Failed("Update the team server to see which AI tools people use.".into()),
                r => Load::from(r),
            };
        }
    });
}

pub fn load_git(st: &mut State) {
    st.net.call::<Value>(Method::Get, "/admin/git-backup", None, |st, res| {
        if let Some(a) = admin(st) {
            a.git = match res {
                Ok(v) => {
                    a.git_cfg = serde_json::from_value(v["config"].clone()).unwrap_or_default();
                    Load::Ready(v)
                }
                // a server from before this feature
                Err(e) if e.status == 404 => Load::Failed("This server is too old for Git backup. Update the server to use it.".into()),
                Err(e) => Load::Failed(e.msg),
            };
        }
    });
}

/// Save the team backup setting (the server backs up right away when it is on).
pub fn save_git(st: &mut State) {
    let Some(cfg) = admin(st).map(|a| a.git_cfg.clone()) else { return };
    let on = cfg.on;
    st.net.call::<Value>(
        Method::Put,
        "/admin/git-backup",
        serde_json::to_value(&cfg).ok(),
        move |st, res| match res {
            Ok(_) => {
                st.toast(if on {
                    "Team backup saved. It runs now and after changes."
                } else {
                    "Team backup is off"
                });
                load_git(st);
            }
            Err(e) => st.error(e.msg),
        },
    );
}

pub fn load_requests(st: &mut State) {
    st.net.call::<Value>(Method::Get, "/admin/reset-requests", None, |st, res| {
        let access: Vec<AccessReq> = res
            .as_ref()
            .ok()
            .and_then(|v| serde_json::from_value(v["access"].clone()).ok())
            .unwrap_or_default();
        let list: Result<Vec<ResetReq>, ApiErr> = res.map(|v| serde_json::from_value(v["requests"].clone()).unwrap_or_default());
        if let Ok(l) = &list {
            st.team.reset_pending = (l.len() + access.len()) as u32;
        }
        if let Some(a) = admin(st) {
            a.requests = Load::from(list);
            a.access = access;
        }
    });
}

/// The badge count when an admin signs in (afterwards the live connection keeps it).
pub fn load_reset_count(st: &mut State) {
    waiting_banner(st);
    crate::update::check(st);
    if !can_admin(st) {
        st.team.reset_pending = 0;
        return;
    }
    st.net.call::<Value>(Method::Get, "/admin/reset-requests/count", None, |st, res| {
        st.team.reset_pending = res.ok().and_then(|v| v["pending"].as_u64()).unwrap_or(0) as u32;
    });
}

fn show_code(st: &mut State, res: Result<IssuedCode, ApiErr>) {
    match res {
        Ok(c) => {
            if let Some(a) = admin(st) {
                a.code = Some(c);
                a.busy = false;
            }
            load_requests(st);
        }
        Err(e) => {
            if let Some(a) = admin(st) {
                a.busy = false;
            }
            st.error(e.msg);
            load_requests(st);
        }
    }
}

/// Approve a request: a code to tell the person.
pub fn approve_reset(st: &mut State, id: String) {
    st.net.call::<IssuedCode>(
        Method::Post,
        &format!("/admin/reset-requests/{id}/approve"),
        Some(json!({})),
        show_code,
    );
}

/// Turn a request down (it wasn't them).
pub fn deny_reset(st: &mut State, id: String) {
    st.net
        .call::<Value>(Method::Delete, &format!("/admin/reset-requests/{id}"), None, |st, res| match res {
            Ok(_) => {
                st.toast("Request turned down");
                load_requests(st);
            }
            Err(e) => st.error(e.msg),
        });
}

/// "Reset password" on a person: a code, with no request first.
pub fn reset_code_for(st: &mut State, user: String) {
    st.net
        .call::<IssuedCode>(Method::Post, &format!("/admin/users/{user}/reset-code"), Some(json!({})), show_code);
}

/// Id of the "not in a team yet" banner (team updates have positive ids).
const WAITING: i64 = -1;

/// No team yet: say that an admin was asked, until one adds them (then it goes away).
fn waiting_banner(st: &mut State) {
    let waiting = st.me.as_ref().is_some_and(|m| m.waiting_for_team);
    let shown = st.notice.as_ref().is_some_and(|n| n.id == WAITING);
    if waiting && st.notice.is_none() && !st.team.waiting_told {
        st.team.waiting_told = true;
        st.notice = Some(apiferry_core::Notice {
            id: WAITING,
            workspace_id: String::new(),
            user_id: String::new(),
            user_name: "Apiferry".into(),
            body: "You're not in a team yet. An admin has been asked to add you: the team's workspaces appear here as soon as they do."
                .into(),
            item_id: None,
            item_label: String::new(),
            at: now_s(),
        });
    } else if !waiting && shown {
        st.notice = None;
    }
}

/// Teams this person can add people to: (id, name).
pub fn manageable_teams(st: &State) -> Vec<(String, String)> {
    st.me
        .as_ref()
        .map(|m| {
            m.teams
                .iter()
                .filter(|t| t.role.can_manage())
                .map(|t| (t.id.clone(), t.name.clone()))
                .collect()
        })
        .unwrap_or_default()
}

/// The team "Add a person" puts them in: the one picked, else the first team I manage.
pub fn new_person_team(st: &State, pick: &Option<Option<String>>) -> Option<(String, String)> {
    let teams = manageable_teams(st);
    match pick {
        Some(None) => None,
        Some(Some(id)) => teams.into_iter().find(|t| &t.0 == id),
        None => teams.into_iter().next(),
    }
}

/// Add someone to a team as an editor (approving a team access request, or right after
/// making their account). They see the team's workspaces at once.
pub fn add_to_team(st: &mut State, team: (String, String), email: String) {
    let (tid, name) = team;
    st.net.call::<Value>(
        Method::Post,
        &format!("/teams/{tid}/members"),
        Some(json!({ "email": email, "role": "editor" })),
        move |st, res| match res {
            Ok(_) => {
                st.toast(format!("{email} is in {name} now"));
                load_requests(st);
            }
            Err(e) => st.error(e.msg),
        },
    );
}

/// Turn down a team access request (it isn't asked again).
pub fn deny_access(st: &mut State, user: String) {
    st.net.call::<Value>(
        Method::Delete,
        &format!("/admin/access-requests/{user}"),
        None,
        |st, res| match res {
            Ok(_) => load_requests(st),
            Err(e) => st.error(e.msg),
        },
    );
}

/// Add a person (a temporary password comes back, shown once). They join no team yet: once they've
/// signed in and chosen their password, they ask to join, and an admin approves (Requests).
pub fn create_user(st: &mut State) {
    let Some(a) = admin(st) else { return };
    let body = json!({ "name": a.new_name.trim(), "email": a.new_email.trim(), "is_admin": a.new_admin });
    a.busy = true;
    st.net
        .call::<Value>(Method::Post, "/admin/users", Some(body), move |st, res| match res {
            Ok(v) => {
                if let Some(a) = admin(st) {
                    a.busy = false;
                    a.created = v["temp_password"]
                        .as_str()
                        .map(|p| (v["email"].as_str().unwrap_or_default().to_string(), p.to_string()));
                    a.new_name.clear();
                    a.new_email.clear();
                    a.new_admin = false;
                }
                load_admin(st);
            }
            Err(e) => {
                if let Some(a) = admin(st) {
                    a.busy = false;
                }
                st.error(e.msg);
            }
        });
}

/// Make someone a server admin, or not.
pub fn set_server_admin(st: &mut State, user: String, on: bool) {
    st.net.call::<Value>(
        Method::Put,
        &format!("/admin/users/{user}"),
        Some(json!({ "is_admin": on })),
        |st, res| match res {
            Ok(_) => load_admin(st),
            Err(e) => st.error(e.msg),
        },
    );
}

/// Turn off someone's two-step sign-in (they lost their phone).
pub fn reset_two_step(st: &mut State, user: String) {
    st.net
        .call::<Value>(Method::Delete, &format!("/admin/users/{user}/2fa"), None, |st, res| match res {
            Ok(_) => st.toast("Two-step sign-in turned off for them"),
            Err(e) => st.error(e.msg),
        });
}

/// Team updates on or off for everyone.
pub fn set_team_updates(st: &mut State, on: bool) {
    st.net.call::<Value>(
        Method::Put,
        "/admin/settings",
        Some(json!({ "notices": on })),
        move |st, res| match res {
            Ok(_) => st.toast(if on { "Team updates are on" } else { "Team updates are off" }),
            Err(e) => st.error(e.msg),
        },
    );
}
