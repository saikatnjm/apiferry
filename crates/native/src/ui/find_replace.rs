//! Find and replace across the open workspace: request URLs, params, headers, bodies, auth,
//! scripts, and environment and collection variable values. Replacing saves through the same
//! server calls as the editors; requests open with unsaved changes are skipped.
use crate::net::Method;
use crate::state::{State, TabKind};
use crate::theme::{self, p};
use crate::ui;
use apiferry_core::{Auth, Body, Collection, Environment, Event, Item, ItemData, RequestData};
use eframe::egui::{self, text::LayoutJob, Color32, RichText, TextFormat, Ui};
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// Replace saves sent and not yet answered.
static PENDING: AtomicUsize = AtomicUsize::new(0);

/// When the last replace save was sent.
static SENT: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

/// A save is still on its way. A reply the network drops (switching server, signing out) never
/// arrives, so after 30 s the count is let go and Replace works again.
fn pending() -> bool {
    if PENDING.load(Relaxed) == 0 {
        return false;
    }
    let sent = *SENT.lock().unwrap_or_else(|e| e.into_inner());
    if sent.is_none_or(|t| t.elapsed() > std::time::Duration::from_secs(30)) {
        PENDING.store(0, Relaxed);
        return false;
    }
    true
}

/// Send `body` and apply the reply; counts the call while it is in flight.
fn put<T: serde::de::DeserializeOwned + Send + 'static>(
    st: &mut State,
    path: String,
    body: serde_json::Value,
    what: &'static str,
    ok: fn(&mut State, T),
) {
    PENDING.fetch_add(1, Relaxed);
    *SENT.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::time::Instant::now());
    st.net.call::<T>(Method::Put, &path, Some(body), move |st, res| {
        let _ = PENDING.try_update(Relaxed, Relaxed, |n| n.checked_sub(1));
        match res {
            Ok(v) => ok(st, v),
            Err(e) if e.status == 409 => st.error(format!("Someone else changed {what} while replacing. Find again and retry.")),
            Err(e) => st.error(e.msg),
        }
    });
}

/// Why an owner was left alone.
#[derive(Clone, Copy)]
enum Skip {
    Unsaved,
    Gone,
    Changed,
}

// ---------- pure helpers ----------

#[derive(Clone, Copy, Default, PartialEq)]
pub struct Opts {
    pub case: bool,
    pub word: bool,
}

fn same(a: char, b: char, case: bool) -> bool {
    a == b || (!case && a.to_lowercase().eq(b.to_lowercase()))
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Byte ranges of every non-overlapping match of `needle` in `hay`.
pub fn find_all(hay: &str, needle: &str, o: Opts) -> Vec<(usize, usize)> {
    let n: Vec<char> = needle.chars().collect();
    let mut out = vec![];
    if n.is_empty() {
        return out;
    }
    let mut from = 0;
    for (i, _) in hay.char_indices() {
        if i < from {
            continue;
        }
        let mut it = hay[i..].chars();
        let mut len = 0;
        if !n.iter().all(|&c| match it.next() {
            Some(h) if same(h, c, o.case) => {
                len += h.len_utf8();
                true
            }
            _ => false,
        }) {
            continue;
        }
        let end = i + len;
        if o.word && (hay[..i].chars().next_back().is_some_and(is_word) || hay[end..].chars().next().is_some_and(is_word)) {
            continue;
        }
        out.push((i, end));
        from = end;
    }
    out
}

/// `hay` with every match replaced, and how many there were.
pub fn replace_all(hay: &str, needle: &str, with: &str, o: Opts) -> (String, usize) {
    let hits = find_all(hay, needle, o);
    let mut s = String::with_capacity(hay.len());
    let mut at = 0;
    for &(a, b) in &hits {
        s.push_str(&hay[at..a]);
        s.push_str(with);
        at = b;
    }
    s.push_str(&hay[at..]);
    (s, hits.len())
}

/// One line around a match: (before, match, after), with `...` where it was cut.
pub fn snippet(hay: &str, (a, b): (usize, usize), room: usize) -> (String, String, String) {
    let flat = |s: &str| s.replace(['\n', '\r', '\t'], " ");
    let before: Vec<char> = flat(&hay[..a]).chars().collect();
    let after: Vec<char> = flat(&hay[b..]).chars().collect();
    let mid: String = flat(&hay[a..b]).chars().take(room * 2).collect();
    let cut = |v: &[char], tail: bool| -> String {
        if v.len() <= room {
            return v.iter().collect();
        }
        if tail {
            format!("{}...", v[..room].iter().collect::<String>())
        } else {
            format!("...{}", v[v.len() - room..].iter().collect::<String>())
        }
    };
    (cut(&before, false), mid, cut(&after, true))
}

// ---------- where things are ----------

#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    Url,
    /// (row, false = name, true = value)
    Param(usize, bool),
    Header(usize, bool),
    Raw,
    Field(usize, bool),
    Form(usize),
    GqlQuery,
    GqlVars,
    Auth(u8),
    Pre,
    Test,
    Var(usize),
}

#[derive(Clone, Debug, PartialEq)]
enum Owner {
    Item(String),
    Env(String),
    Coll(String),
}

#[derive(Clone, Copy)]
pub struct Scope {
    url: bool,
    params: bool,
    headers: bool,
    body: bool,
    auth: bool,
    scripts: bool,
    envs: bool,
    colls: bool,
}

impl Default for Scope {
    fn default() -> Self {
        Scope {
            url: true,
            params: true,
            headers: true,
            body: true,
            auth: true,
            scripts: true,
            envs: true,
            colls: true,
        }
    }
}

impl Scope {
    fn has(&self, pl: Place, owner: &Owner) -> bool {
        match pl {
            Place::Url => self.url,
            Place::Param(..) => self.params,
            Place::Header(..) => self.headers,
            Place::Raw | Place::Field(..) | Place::Form(_) | Place::GqlQuery | Place::GqlVars => self.body,
            Place::Auth(_) => self.auth,
            Place::Pre | Place::Test => self.scripts,
            Place::Var(_) => match owner {
                Owner::Env(_) => self.envs,
                _ => self.colls,
            },
        }
    }
}

/// Every searchable text of a request, in reading order.
fn req_slots(r: &RequestData) -> Vec<(Place, &str)> {
    let mut v = vec![(Place::Url, r.url.as_str())];
    for (i, k) in r.params.iter().enumerate() {
        v.push((Place::Param(i, false), &k.key));
        v.push((Place::Param(i, true), &k.value));
    }
    for (i, k) in r.headers.iter().enumerate() {
        v.push((Place::Header(i, false), &k.key));
        v.push((Place::Header(i, true), &k.value));
    }
    match &r.auth {
        Auth::Bearer { token } => v.push((Place::Auth(0), token)),
        Auth::Basic { username, password } => v.extend([(Place::Auth(0), username.as_str()), (Place::Auth(1), password)]),
        Auth::ApiKey { key, value, .. } => v.extend([(Place::Auth(0), key.as_str()), (Place::Auth(1), value)]),
        _ => {}
    }
    match &r.body {
        Body::Raw { text, .. } => v.push((Place::Raw, text)),
        Body::UrlEncoded { fields } => {
            for (i, k) in fields.iter().enumerate() {
                v.push((Place::Field(i, false), &k.key));
                v.push((Place::Field(i, true), &k.value));
            }
        }
        Body::FormData { fields } => {
            for (i, f) in fields.iter().enumerate().filter(|(_, f)| f.kind == "text") {
                v.push((Place::Form(i), &f.value));
            }
        }
        Body::GraphQl { query, variables } => v.extend([(Place::GqlQuery, query.as_str()), (Place::GqlVars, variables)]),
        _ => {}
    }
    v.push((Place::Pre, &r.pre_request_script));
    v.push((Place::Test, &r.test_script));
    v
}

fn req_slot_mut(r: &mut RequestData, pl: Place) -> Option<&mut String> {
    fn kv(v: &mut [apiferry_core::KV], i: usize, val: bool) -> Option<&mut String> {
        v.get_mut(i).map(|k| if val { &mut k.value } else { &mut k.key })
    }
    match pl {
        Place::Url => Some(&mut r.url),
        Place::Param(i, v) => kv(&mut r.params, i, v),
        Place::Header(i, v) => kv(&mut r.headers, i, v),
        Place::Pre => Some(&mut r.pre_request_script),
        Place::Test => Some(&mut r.test_script),
        Place::Auth(n) => match (&mut r.auth, n) {
            (Auth::Bearer { token }, 0) => Some(token),
            (Auth::Basic { username, .. }, 0) => Some(username),
            (Auth::Basic { password, .. }, 1) => Some(password),
            (Auth::ApiKey { key, .. }, 0) => Some(key),
            (Auth::ApiKey { value, .. }, 1) => Some(value),
            _ => None,
        },
        _ => match &mut r.body {
            Body::Raw { text, .. } if pl == Place::Raw => Some(text),
            Body::UrlEncoded { fields } => match pl {
                Place::Field(i, v) => kv(fields, i, v),
                _ => None,
            },
            Body::FormData { fields } => match pl {
                Place::Form(i) => fields.get_mut(i).map(|f| &mut f.value),
                _ => None,
            },
            Body::GraphQl { query, .. } if pl == Place::GqlQuery => Some(query),
            Body::GraphQl { variables, .. } if pl == Place::GqlVars => Some(variables),
            _ => None,
        },
    }
}

fn req_label(r: &RequestData, pl: Place) -> String {
    let named = |what: &str, v: &[apiferry_core::KV], i: usize, val: bool| {
        let k = v.get(i).map(|k| k.key.as_str()).unwrap_or("");
        if val && !k.is_empty() {
            format!("{what}: {k}")
        } else if val {
            format!("{what} value")
        } else {
            format!("{what} name")
        }
    };
    match pl {
        Place::Url => "URL".into(),
        Place::Param(i, v) => named("Param", &r.params, i, v),
        Place::Header(i, v) => named("Header", &r.headers, i, v),
        Place::Raw => "Body".into(),
        Place::Field(i, v) => match &r.body {
            Body::UrlEncoded { fields } => named("Body field", fields, i, v),
            _ => "Body".into(),
        },
        Place::Form(i) => match &r.body {
            Body::FormData { fields } => format!("Form: {}", fields.get(i).map(|f| f.key.as_str()).unwrap_or("")),
            _ => "Body".into(),
        },
        Place::GqlQuery => "GraphQL query".into(),
        Place::GqlVars => "GraphQL variables".into(),
        Place::Auth(n) => match (&r.auth, n) {
            (Auth::Bearer { .. }, _) => "Bearer token".into(),
            (Auth::Basic { .. }, 0) => "Basic username".into(),
            (Auth::Basic { .. }, _) => "Basic password".into(),
            (Auth::ApiKey { .. }, 0) => "API key name".into(),
            _ => "API key value".into(),
        },
        Place::Pre => "Pre-request script".into(),
        Place::Test => "Post-response script".into(),
        Place::Var(_) => "Variable".into(),
    }
}

// ---------- the window ----------

pub struct Hit {
    owner: Owner,
    place: Place,
    field: String,
    parts: (String, String, String),
    count: usize,
    on: bool,
    /// The owner's revision when found; a different one later means the row numbers are stale.
    rev: i64,
}

#[derive(Clone, PartialEq)]
struct Key(String, Opts, [bool; 8], u64);

/// Changes whenever any searched item, environment or collection is saved or added.
fn fingerprint(st: &State) -> u64 {
    let revs = st
        .items
        .iter()
        .map(|i| i.rev)
        .chain(st.envs.iter().map(|e| e.rev))
        .chain(st.collections.iter().map(|c| c.rev));
    revs.fold(0u64, |a, r| a.wrapping_mul(31).wrapping_add(r as u64 + 1))
}

/// Auth values and Authorization headers are shown masked.
fn secret_slot(r: &RequestData, pl: Place) -> bool {
    match pl {
        Place::Auth(n) => matches!(
            (&r.auth, n),
            (Auth::Bearer { .. }, _) | (Auth::Basic { .. }, 1) | (Auth::ApiKey { .. }, 1)
        ),
        Place::Header(i, true) => r.headers.get(i).is_some_and(|k| k.key.to_lowercase().ends_with("authorization")),
        _ => false,
    }
}

pub struct Dlg {
    pub find: String,
    with: String,
    opts: Opts,
    scope: Scope,
    hits: Vec<Hit>,
    /// What `hits` was computed for.
    key: Option<Key>,
    /// Hits dropped from the list (replaced), so a stale answer doesn't come back.
    focus: bool,
    /// "Replace selected" was clicked once: ask before changing anything.
    confirm: bool,
}

impl Dlg {
    pub fn new(find: &str) -> Dlg {
        Dlg {
            find: find.into(),
            with: String::new(),
            opts: Opts::default(),
            scope: Scope::default(),
            hits: vec![],
            key: None,
            focus: true,
            confirm: false,
        }
    }
    fn scope_bits(&self) -> [bool; 8] {
        let s = &self.scope;
        [s.url, s.params, s.headers, s.body, s.auth, s.scripts, s.envs, s.colls]
    }
}

pub fn open(st: &mut State) {
    st.extras.find = Some(Box::new(Dlg::new("")));
}

fn search(st: &State, d: &Dlg) -> Vec<Hit> {
    let mut out = vec![];
    if d.find.is_empty() {
        return out;
    }
    let mut add = |owner: &Owner, rev: i64, place: Place, field: String, text: &str, mask: bool| {
        let m = find_all(text, &d.find, d.opts);
        if let Some(&first) = m.first() {
            out.push(Hit {
                owner: owner.clone(),
                place,
                field,
                parts: if mask {
                    (String::new(), "\u{2022}\u{2022}\u{2022}\u{2022}".into(), String::new())
                } else {
                    snippet(text, first, 28)
                },
                count: m.len(),
                on: true,
                rev,
            });
        }
    };
    for it in &st.items {
        let ItemData::Request(r) = &it.data else { continue };
        let owner = Owner::Item(it.id.clone());
        for (pl, text) in req_slots(r) {
            if d.scope.has(pl, &owner) {
                add(&owner, it.rev, pl, req_label(r, pl), text, secret_slot(r, pl));
            }
        }
    }
    if d.scope.envs {
        for e in &st.envs {
            for (i, v) in e.variables.iter().enumerate().filter(|(_, v)| !v.secret) {
                add(
                    &Owner::Env(e.id.clone()),
                    e.rev,
                    Place::Var(i),
                    format!("Variable: {}", v.key),
                    &v.value,
                    false,
                );
            }
        }
    }
    if d.scope.colls {
        for c in &st.collections {
            for (i, v) in c.variables.iter().enumerate().filter(|(_, v)| !v.secret) {
                add(
                    &Owner::Coll(c.id.clone()),
                    c.rev,
                    Place::Var(i),
                    format!("Variable: {}", v.key),
                    &v.value,
                    false,
                );
            }
        }
    }
    out
}

/// Draw the window while it is open.
pub fn show(ctx: &egui::Context, st: &mut State) {
    let Some(mut d) = st.extras.find.take() else { return };
    let key = Key(d.find.clone(), d.opts, d.scope_bits(), fingerprint(st));
    // not while saves are in flight: the data is about to change, and the hits would be stale
    if d.key.as_ref() != Some(&key) && !pending() {
        d.hits = search(st, &d);
        d.key = Some(key);
    }
    let mut open = true;
    let mut act = None;
    let frame = egui::Frame::window(&ctx.global_style())
        .fill(p().panel)
        .stroke(egui::Stroke::new(1.0, p().border_strong))
        .inner_margin(14.0);
    egui::Window::new("Find and replace")
        .id(egui::Id::unique("find-replace"))
        .title_bar(false)
        .frame(frame)
        .default_width(560.0)
        .default_pos(egui::pos2(ctx.content_rect().center().x - 280.0, 90.0))
        .resizable([true, false])
        .collapsible(false)
        .show(ctx, |ui| body(ui, st, &mut d, &mut open, &mut act));
    if let Some(a) = act {
        a.run(st, &mut d);
    }
    if open {
        st.extras.find = Some(d);
    }
}

enum Act {
    Go(Owner),
    Replace,
}

impl Act {
    fn run(self, st: &mut State, d: &mut Dlg) {
        match self {
            Act::Go(Owner::Item(id)) => st.open_item(&id, false),
            Act::Go(Owner::Env(id)) => st.open_env_tab(&id),
            Act::Go(Owner::Coll(id)) => ui::collection::open(st, &id, false),
            Act::Replace => replace(st, d),
        }
    }
}

fn body(ui: &mut Ui, st: &State, d: &mut Dlg, open: &mut bool, act: &mut Option<Act>) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("Find and replace").size(16.0).strong().color(p().text));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui::icon_button(ui, "close", "Close").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                *open = false;
            }
        });
    });
    ui.add_space(8.0);
    let edit =
        |ui: &mut Ui, text: &mut String, hint: &str| ui.add(egui::TextEdit::singleline(text).hint_text(hint).desired_width(f32::INFINITY));
    let r = edit(ui, &mut d.find, "Find");
    if std::mem::take(&mut d.focus) {
        r.request_focus();
    }
    ui.add_space(4.0);
    edit(ui, &mut d.with, "Replace with");
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut d.opts.case, "Match case");
        ui.checkbox(&mut d.opts.word, "Whole word");
    });
    ui.horizontal_wrapped(|ui| {
        let s = &mut d.scope;
        ui.label(RichText::new("Look in").color(p().text_weak));
        ui.checkbox(&mut s.url, "URLs");
        ui.checkbox(&mut s.params, "Params");
        ui.checkbox(&mut s.headers, "Headers");
        ui.checkbox(&mut s.body, "Bodies");
        ui.checkbox(&mut s.auth, "Auth");
        ui.checkbox(&mut s.scripts, "Scripts");
        ui.checkbox(&mut s.envs, "Environments");
        ui.checkbox(&mut s.colls, "Collection variables");
    });
    ui.add_space(6.0);
    let can = st.can_edit();
    let total: usize = d.hits.iter().map(|h| h.count).sum();
    let mut owners: Vec<&Owner> = d.hits.iter().map(|h| &h.owner).collect();
    owners.dedup();
    let sel: usize = d.hits.iter().filter(|h| h.on).map(|h| h.count).sum();
    let (what, ones) = if d.find.is_empty() {
        ("Type something to find.".to_string(), 0)
    } else {
        let n = owners.len();
        (
            format!(
                "{total} {} in {n} {}",
                plural(total, "match", "matches"),
                plural(n, "place", "places")
            ),
            n,
        )
    };
    ui.horizontal(|ui| {
        ui.label(RichText::new(what).color(if ones == 0 { p().text_faint } else { p().text }));
        if can && ones > 0 {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let all = d.hits.iter().all(|h| h.on);
                if ui::link(ui, if all { "Select none" } else { "Select all" }).clicked() {
                    d.hits.iter_mut().for_each(|h| h.on = !all);
                }
            });
        }
    });
    ui.add_space(4.0);
    egui::ScrollArea::vertical()
        .max_height(300.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            let mut last: Option<&Owner> = None;
            for h in d.hits.iter_mut() {
                if last != Some(&h.owner) {
                    last = Some(&h.owner);
                    ui.add_space(4.0);
                    if heading(ui, st, &h.owner) {
                        *act = Some(Act::Go(h.owner.clone()));
                    }
                }
                ui.horizontal(|ui| {
                    if can {
                        ui.checkbox(&mut h.on, "");
                    }
                    ui.vertical(|ui| {
                        let n = if h.count > 1 {
                            format!("  ({} matches)", h.count)
                        } else {
                            String::new()
                        };
                        ui.label(RichText::new(format!("{}{n}", h.field)).small().color(p().text_faint));
                        let r = ui.add(egui::Label::new(snippet_job(&h.parts)).sense(egui::Sense::click()).truncate());
                        if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            *act = Some(Act::Go(h.owner.clone()));
                        }
                    });
                });
            }
            if d.hits.is_empty() && !d.find.is_empty() {
                ui.label(RichText::new("Nothing found.").color(p().text_faint));
            }
        });
    ui.add_space(8.0);
    if !can {
        ui.label(
            RichText::new("You can view this workspace but not change it, so this is find only.")
                .small()
                .color(p().text_faint),
        );
    } else {
        let ready = sel > 0;
        if !ready {
            d.confirm = false;
        }
        if d.confirm {
            // a second, explicit step: this changes shared data for the whole workspace
            let with = if d.with.is_empty() {
                "nothing (the text is deleted)".to_string()
            } else {
                format!("\"{}\"", d.with)
            };
            ui.label(
                RichText::new(format!(
                    "Replace {sel} {} of \"{}\" with {with}? Everyone in the workspace sees the change. Earlier versions stay in history.",
                    plural(sel, "match", "matches"),
                    d.find
                ))
                .color(if d.with.is_empty() { p().warn } else { p().text }),
            );
            ui.horizontal(|ui| {
                if ui::accent_button(ui, "Yes, replace", 0.0).clicked() && !pending() {
                    d.confirm = false;
                    *act = Some(Act::Replace);
                }
                if ui::button(ui, "Cancel").clicked() {
                    d.confirm = false;
                }
            });
        } else {
            ui.horizontal(|ui| {
                ui.add_enabled_ui(ready && !pending(), |ui| {
                    if ui::accent_button(ui, "Replace selected", 0.0).clicked() {
                        d.confirm = true;
                    }
                });
                if pending() {
                    ui.label(RichText::new("Saving...").color(p().text_weak));
                } else if ready {
                    ui.label(RichText::new(format!("{sel} {}", plural(sel, "match", "matches"))).color(p().text_weak));
                }
            });
        }
        ui.label(
            RichText::new("Requests with unsaved changes in a tab are skipped.")
                .small()
                .color(p().text_faint),
        );
    }
}

fn plural<'a>(n: usize, one: &'a str, many: &'a str) -> &'a str {
    if n == 1 {
        one
    } else {
        many
    }
}

/// The owner's title row (method, name, where it lives). True when clicked.
fn heading(ui: &mut Ui, st: &State, o: &Owner) -> bool {
    let (method, name, path) = match o {
        Owner::Item(id) => match st.item(id) {
            Some(Item {
                name,
                data: ItemData::Request(r),
                ..
            }) => {
                let mut path = st.path_of(id);
                path.pop();
                (Some(r.method.clone()), name.clone(), path.join(" / "))
            }
            _ => (None, "(gone)".into(), String::new()),
        },
        Owner::Env(id) => (
            None,
            st.env(id).map(|e: &Environment| e.name.clone()).unwrap_or_default(),
            "Environment".into(),
        ),
        Owner::Coll(id) => (
            None,
            st.collection(id).map(|c: &Collection| c.name.clone()).unwrap_or_default(),
            "Collection".into(),
        ),
    };
    let mut job = LayoutJob::default();
    let f = |c: Color32, size: f32| TextFormat {
        font_id: theme::body(size),
        color: c,
        ..Default::default()
    };
    if let Some(m) = &method {
        job.append(
            theme::method_short(m),
            0.0,
            TextFormat {
                font_id: theme::mono(11.0),
                color: theme::method_color(m),
                ..Default::default()
            },
        );
        job.append(" ", 0.0, f(p().text, 13.0));
    }
    job.append(&name, 0.0, f(p().text, 13.5));
    if !path.is_empty() {
        job.append(&format!("   {path}"), 0.0, f(p().text_faint, 11.5));
    }
    ui.add(egui::Label::new(job).sense(egui::Sense::click()).truncate())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

fn snippet_job((a, m, b): &(String, String, String)) -> LayoutJob {
    let mut job = LayoutJob::default();
    let f = |c: Color32, bg: Color32| TextFormat {
        font_id: theme::mono(12.0),
        color: c,
        background: bg,
        ..Default::default()
    };
    job.append(a, 0.0, f(p().text_weak, Color32::TRANSPARENT));
    job.append(m, 0.0, f(p().text, theme::mix(p().panel, p().accent, 0.4)));
    job.append(b, 0.0, f(p().text_weak, Color32::TRANSPARENT));
    job
}

// ---------- replacing ----------

fn replace(st: &mut State, d: &mut Dlg) {
    if !st.can_edit() || pending() {
        return;
    }
    let (needle, with, o) = (d.find.clone(), d.with.clone(), d.opts);
    let mut owners: Vec<Owner> = vec![];
    for h in d.hits.iter().filter(|h| h.on) {
        if !owners.contains(&h.owner) {
            owners.push(h.owner.clone());
        }
    }
    let (mut changed, mut places, mut skips) = (0, 0, [0; 3]);
    for owner in owners {
        let mine: Vec<Place> = d.hits.iter().filter(|h| h.on && h.owner == owner).map(|h| h.place).collect();
        let rev = d.hits.iter().find(|h| h.owner == owner).map_or(0, |h| h.rev);
        let n = match &owner {
            Owner::Item(id) => replace_item(st, id, rev, &mine, &needle, &with, o),
            Owner::Env(id) => replace_env(st, id, rev, &mine, &needle, &with, o),
            Owner::Coll(id) => replace_coll(st, id, rev, &mine, &needle, &with, o),
        };
        match n {
            Ok(n) => {
                changed += n;
                places += (n > 0) as usize;
                d.hits.retain(|h| !(h.on && h.owner == owner));
            }
            Err(s) => skips[s as usize] += 1,
        }
    }
    let mut msg = format!(
        "Replaced {changed} {} in {places} {}",
        plural(changed, "match", "matches"),
        plural(places, "place", "places")
    );
    for (n, why) in skips
        .iter()
        .zip(["with unsaved changes open", "that no longer exist", "changed since the search"])
    {
        if *n > 0 {
            msg += &format!(". Skipped {n} {why}");
        }
    }
    st.toast(msg);
    d.key = None;
}

/// Does a tab with this kind have unsaved changes?
fn unsaved(st: &State, pred: impl Fn(&TabKind, Option<&str>) -> bool) -> bool {
    st.tabs.iter().any(|t| t.dirty && pred(&t.kind, t.item_id.as_deref()))
}

fn replace_item(st: &mut State, id: &str, rev: i64, places: &[Place], needle: &str, with: &str, o: Opts) -> Result<usize, Skip> {
    if unsaved(st, |_, item| item == Some(id)) {
        return Err(Skip::Unsaved);
    }
    let it = st.item(id).ok_or(Skip::Gone)?.clone();
    if it.rev != rev {
        return Err(Skip::Changed);
    }
    let ItemData::Request(mut req) = it.data else {
        return Err(Skip::Gone);
    };
    let mut n = 0;
    for &pl in places {
        if let Some(s) = req_slot_mut(&mut req, pl) {
            let (t, c) = replace_all(s, needle, with, o);
            *s = t;
            n += c;
        }
    }
    if n == 0 {
        return Ok(0);
    }
    let shared = st.device.keep(&st.conn.key(), id, &req);
    let body = json!({ "data": ItemData::Request(shared), "base_rev": it.rev, "force": false });
    put(st, format!("/items/{id}"), body, "a request", |st, item: Item| {
        st.apply(Event::ItemUpserted {
            workspace_id: String::new(),
            item,
        })
    });
    Ok(n)
}

fn replace_vars(vars: &mut [apiferry_core::KV], places: &[Place], needle: &str, with: &str, o: Opts) -> usize {
    let mut n = 0;
    for &pl in places {
        if let Place::Var(i) = pl {
            if let Some(v) = vars.get_mut(i) {
                let (t, c) = replace_all(&v.value, needle, with, o);
                v.value = t;
                n += c;
            }
        }
    }
    n
}

fn replace_env(st: &mut State, id: &str, rev: i64, places: &[Place], needle: &str, with: &str, o: Opts) -> Result<usize, Skip> {
    if unsaved(st, |k, _| *k == TabKind::Environment(id.into())) {
        return Err(Skip::Unsaved);
    }
    let e = st.env(id).ok_or(Skip::Gone)?.clone();
    if e.rev != rev {
        return Err(Skip::Changed);
    }
    let mut vars = e.variables;
    let n = replace_vars(&mut vars, places, needle, with, o);
    if n > 0 {
        let body = json!({ "variables": vars, "base_rev": e.rev });
        put(
            st,
            format!("/environments/{id}"),
            body,
            "an environment",
            |st, environment: Environment| {
                st.apply(Event::EnvironmentUpserted {
                    workspace_id: String::new(),
                    environment,
                })
            },
        );
    }
    Ok(n)
}

fn replace_coll(st: &mut State, id: &str, rev: i64, places: &[Place], needle: &str, with: &str, o: Opts) -> Result<usize, Skip> {
    if unsaved(st, |k, _| *k == TabKind::Overview(id.into())) {
        return Err(Skip::Unsaved);
    }
    let c = st.collection(id).ok_or(Skip::Gone)?.clone();
    if c.rev != rev {
        return Err(Skip::Changed);
    }
    let mut vars = c.variables;
    let n = replace_vars(&mut vars, places, needle, with, o);
    if n > 0 {
        let body = json!({
            "description": c.description, "auth": c.auth, "variables": vars,
            "pre_request_script": c.pre_request_script, "test_script": c.test_script, "base_rev": c.rev,
        });
        put(
            st,
            format!("/collections/{id}"),
            body,
            "a collection",
            |st, collection: Collection| {
                st.apply(Event::CollectionUpserted {
                    workspace_id: String::new(),
                    collection,
                })
            },
        );
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANY: Opts = Opts { case: false, word: false };

    #[test]
    fn finds_positions_and_skips_overlaps() {
        assert_eq!(find_all("a{{x}} b {{x}}", "{{x}}", ANY), vec![(1, 6), (9, 14)]);
        assert_eq!(find_all("aaaa", "aa", ANY), vec![(0, 2), (2, 4)]);
        assert!(find_all("abc", "", ANY).is_empty());
    }

    #[test]
    fn case_option() {
        assert_eq!(find_all("Host host HOST", "host", ANY).len(), 3);
        assert_eq!(find_all("Host host HOST", "host", Opts { case: true, word: false }), vec![(5, 9)]);
        assert_eq!(find_all("Straße", "STRASSE", ANY).len(), 0);
        assert_eq!(find_all("ÉCOLE école", "école", ANY), vec![(0, 6), (7, 13)]);
    }

    #[test]
    fn whole_word() {
        let w = Opts { case: false, word: true };
        assert_eq!(find_all("api apis my_api api.com", "api", w), vec![(0, 3), (16, 19)]);
        assert_eq!(find_all("api", "api", w), vec![(0, 3)]);
    }

    #[test]
    fn replaces_and_counts() {
        assert_eq!(
            replace_all("http://a http://b", "http://", "https://", ANY),
            ("https://a https://b".into(), 2)
        );
        assert_eq!(replace_all("none", "x", "y", ANY), ("none".into(), 0));
        assert_eq!(replace_all("ab", "b", "", ANY), ("a".into(), 1));
    }

    #[test]
    fn auth_and_authorization_are_secret() {
        let r = RequestData {
            auth: Auth::Bearer { token: "t".into() },
            headers: vec![apiferry_core::KV::new("Authorization", "x"), apiferry_core::KV::new("Host", "y")],
            ..Default::default()
        };
        assert!(secret_slot(&r, Place::Auth(0)));
        assert!(secret_slot(&r, Place::Header(0, true)));
        assert!(!secret_slot(&r, Place::Header(1, true)));
        assert!(!secret_slot(&r, Place::Url));
    }

    #[test]
    fn snippets_cut_on_chars() {
        let (a, m, b) = snippet("é".repeat(40).as_str(), (40, 42), 5);
        assert_eq!((a.as_str(), m.as_str()), ("...ééééé", "é"));
        assert_eq!(b, "ééééé...");
        let (a, m, b) = snippet("one\ntwo", (4, 7), 10);
        assert_eq!((a.as_str(), m.as_str(), b.as_str()), ("one ", "two", ""));
    }

    #[test]
    fn searches_and_draws_in_memory_data() {
        let dir = std::env::temp_dir().join(format!("apiferry-native-test-{}", std::process::id()));
        std::env::set_var("APIFERRY_NATIVE_CONFIG", &dir);
        std::env::set_var("APIFERRY_NATIVE_DATA", &dir);
        let mut st = State::new(crate::net::Net::default(), vec![]);
        let req = RequestData {
            url: "http://h.test/a".into(),
            headers: vec![apiferry_core::KV::new("Host", "http://h.test")],
            ..Default::default()
        };
        st.items.push(Item {
            id: "r".into(),
            collection_id: "c".into(),
            parent_id: None,
            name: "One".into(),
            sort: 1.0,
            data: ItemData::Request(req),
            rev: 1,
            updated_by: String::new(),
            updated_at: 0,
        });
        st.reindex();
        let mut d = Dlg::new("http");
        assert_eq!(search(&st, &d).len(), 2);
        d.scope.headers = false;
        assert_eq!(search(&st, &d).len(), 1);
        // draw it (no replacing: nothing here is saved)
        st.extras.find = Some(Box::new(Dlg::new("http")));
        let ctx = egui::Context::default();
        for _ in 0..3 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))),
                ..Default::default()
            };
            let out = ctx.run_ui(input, |ui| show(&ui.ctx().clone(), &mut st));
            out.drop_without_applying_deltas();
        }
        assert!(st.extras.find.is_some());
    }
}
