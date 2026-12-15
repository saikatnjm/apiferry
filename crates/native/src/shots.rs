//! Visual check before a release (build with `--features shots`, never in the shipped app):
//! `APIFERRY_SHOTS=DIR apiferry` opens each screen and dialog in the real window, saves a picture
//! of each to DIR (PPM), then quits. `APIFERRY_SHOTS_CLICKS="name:x,y,r;..."` adds clicks
//! (r = right click) to picture menus. Headless tests measure; this is for a person's eyes.

use crate::state::{Modal, State};
use crate::ui::settings::Page;
use eframe::egui;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

enum Step {
    Set(&'static str, fn(&mut State)),
    Click(String, egui::Pos2, bool),
}

pub struct Shots {
    dir: std::path::PathBuf,
    steps: Vec<Step>,
    at: usize,
    frames: u32,
    saved: Arc<AtomicBool>,
    asked: bool,
    begun: bool,
}

fn clear(st: &mut State) {
    st.modal = None;
    st.console_open = false;
    st.team.dialog = None;
    if let Some(me) = st.me.as_mut() {
        me.must_change = false;
    }
    st.update = crate::update::Update::None;
    st.screen = crate::state::Screen::Main;
    st.signin.forgot = Default::default();
}

/// A sample response set straight into the active tab (nothing is sent or saved anywhere).
fn body_sample(st: &mut State, mode: crate::state::BodyMode) {
    clear(st);
    if st.active.is_none() {
        st.new_request_tab();
    }
    let jwt = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0NTY3ODkwIiwibmFtZSI6IkpvaG4gRG9lIiwiYWRtaW4iOnRydWUsImlhdCI6MTUxNjIzOTAyMiwiZXhwIjoxOTE2MjM5MDIyLCJzY29wZSI6InJlYWQgd3JpdGUgYWRtaW4ifQ.SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c";
    let users: Vec<String> = (1..=40)
        .map(|i| format!(r#"{{"id":{i},"name":"User {i}","email":"user{i}@example.com","active":{},"roles":["admin","dev"],"address":{{"city":"Dhaka","zip":"12{i:02}"}}}}"#, i % 2 == 0))
        .collect();
    let body = format!(r#"{{"access_token":"{jwt}","token_type":"Bearer","data":[{}]}}"#, users.join(","));
    let r = apiferry_core::SendResponse {
        status: 200,
        status_text: "OK".into(),
        body_is_base64: false,
        size: body.len() as u64,
        headers: vec![("Content-Type".into(), "application/json".into())],
        body,
        ..Default::default()
    };
    let view = crate::ui::response::BodyView::build(&r);
    if let Some(t) = st.active.and_then(|k| st.tabs.iter_mut().find(|t| t.key == k)) {
        t.resp_section = crate::state::RespSection::Body;
        t.resp_mode = mode;
        t.response = Some(crate::state::Resp::Done(Box::new(crate::state::Done {
            r,
            view,
            url: String::new(),
        })));
    }
}

const SAMPLE_SNIPPET: &str = r#"{
  "challan_id": "CH-2026-00481",
  "status": "PAID",
  "amount": "1250.50",
  "currency": "BDT",
  "paid_at": "2026-12-13T05:42:10Z",
  "payer": {
    "name": "Rahim Uddin",
    "account": "01XXXXXXXXX"
  },
  "items": [
    { "code": "VAT", "amount": "150.50" },
    { "code": "FEE", "amount": "1100.00" }
  ]
}"#;

/// Chat with sample conversations: a direct message (read ticks, a file) or the team channel.
fn chat_sample(st: &mut State, open: &str) {
    let me = crate::team::my_id(st);
    let ws = st.workspace_id.clone().unwrap_or_default();
    let now = crate::team::now_s();
    let ch = |id: &str, name: &str, members: Vec<String>, body: &str, who: &str, ago: i64, unread: i64| apiferry_core::ChatChannel {
        id: id.into(),
        workspace_id: ws.clone(),
        name: name.into(),
        members,
        last_body: body.into(),
        last_user: who.into(),
        last_at: now - ago,
        last_id: 9,
        unread,
        peer_read: 7,
        ..Default::default()
    };
    let m = |id: i64, chan: &str, who: &str, name: &str, ago: i64, body: &str| apiferry_core::ChatMessage {
        id,
        channel_id: chan.into(),
        user_id: who.into(),
        user_name: name.into(),
        body: body.into(),
        at: now - ago,
        ..Default::default()
    };
    let file = apiferry_core::ChatCard {
        kind: "file".into(),
        id: "f".into(),
        name: "challan-response.json".into(),
        size: 48_213,
        mime: "application/json".into(),
        ..Default::default()
    };
    let msgs = if open == "dm" {
        vec![
            m(1, "dm", &me, "saikat", 86_400 + 600, "hello"),
            m(2, "dm", "d", "Diureza", 86_400 + 540, "hello, new work: the challan API"),
            m(3, "dm", "d", "Diureza", 86_400 + 530, "can you check the response format?"),
            m(4, "dm", &me, "saikat", 3_000, "Sure, sending you what I get back 👍"),
            apiferry_core::ChatMessage {
                card: Some(file),
                ..m(5, "dm", &me, "saikat", 2_950, "")
            },
            apiferry_core::ChatMessage {
                card: Some(apiferry_core::ChatCard {
                    kind: "snippet".into(),
                    id: "sn".into(),
                    name: "refund-response.json".into(),
                    mime: "json".into(),
                    size: SAMPLE_SNIPPET.lines().count() as i64,
                    ..Default::default()
                }),
                ..m(6, "dm", &me, "saikat", 2_940, "and the refund one:")
            },
            m(7, "dm", &me, "saikat", 2_900, "the amount field is a string, not a number"),
            m(8, "dm", "d", "Diureza", 300, "ah, I'll fix it in the serializer"),
            m(9, "dm", "d", "Diureza", 240, "deploying to staging in 10 minutes 🚀"),
        ]
    } else {
        vec![
            m(1, "g", "s", "Shihab Ahmed", 7_200, "Morning everyone ☕"),
            m(2, "g", "d", "Diureza", 7_000, "Morning! Staging is back up."),
            m(
                3,
                "g",
                &me,
                "saikat",
                6_800,
                "Great. I updated the Coin APIs collection from the new Swagger file.",
            ),
            m(
                4,
                "g",
                "s",
                "Shihab Ahmed",
                600,
                "@saikat the refund endpoint returns 500 on staging",
            ),
            m(5, "g", "s", "Shihab Ahmed", 560, "only when the amount has decimals"),
        ]
    };
    st.extras.snippets.cache.insert(
        "sn".into(),
        crate::team::Load::Ready(apiferry_core::Snippet {
            id: "sn".into(),
            title: "refund-response.json".into(),
            lang: "json".into(),
            body: SAMPLE_SNIPPET.into(),
            user_name: "saikat".into(),
            at: now - 2_940,
            lines: SAMPLE_SNIPPET.lines().count() as i64,
            ..Default::default()
        }),
    );
    st.chat.open = true;
    st.chat.view = Some(Box::new(crate::chat::View {
        ws: ws.clone(),
        channels: crate::team::Load::Ready(vec![
            ch(
                "g",
                "general",
                vec![],
                "only when the amount has decimals",
                "Shihab Ahmed",
                560,
                if open == "g" { 0 } else { 2 },
            ),
            ch(
                "dm",
                "",
                vec![me.clone(), "d".into()],
                "deploying to staging in 10 minutes 🚀",
                "Diureza",
                240,
                0,
            ),
            ch("dm2", "", vec![me.clone(), "s".into()], "thanks, merged", "saikat", 90_000, 0),
            ch("b", "backend", vec![], "migrations ran clean on staging", "Diureza", 3_600, 0),
            ch("q", "qa", vec![], "regression pass is green ✅", "Nusrat Jahan", 1_800, 5),
            ch("r", "releases", vec![], "v0.2.9 is out", "saikat", 172_800, 0),
            ch(
                "dm3",
                "",
                vec![me.clone(), "n".into()],
                "can you share the refund collection?",
                "Nusrat Jahan",
                900,
                1,
            ),
        ]),
        people: vec![
            (me.clone(), "saikat".into()),
            ("d".into(), "Diureza".into()),
            ("s".into(), "Shihab Ahmed".into()),
            ("a".into(), "Amirhamjah Yc".into()),
            ("n".into(), "Nusrat Jahan".into()),
            ("k".into(), "Kamrul Hasan".into()),
        ],
        current: Some(open.into()),
        msgs,
        divider: (open == "dm").then_some((7, 2)),
        to_bottom: true,
        ..Default::default()
    }));
}

/// The sign-in screen on "Reset your password": step 1, or step 2 after asking.
fn forgot_sample(st: &mut State, step2: bool) {
    st.screen = crate::state::Screen::SignIn;
    st.signin.url = "https://apiferry.example.com".into();
    st.signin.mode = Some(crate::state::SignMode::Login);
    st.signin.email = "shihab@example.com".into();
    let f = &mut st.signin.forgot;
    f.open = true;
    f.have_code = step2;
    f.asked = step2;
    if step2 {
        f.code = "FFR-9GT".into();
        f.new_password = "new-password".into();
        f.confirm = "new-passwor".into();
    }
}

/// Server admin with sample people (long names, so a squeezed column shows).
/// Made-up teammates for the team pages (you first, as the owner).
fn sample_people(st: &State) -> Vec<apiferry_core::Member> {
    let me = crate::team::my_id(st);
    let m = |id: &str, name: &str, email: &str, role, via_team| apiferry_core::Member {
        user_id: id.into(),
        name: name.into(),
        email: email.into(),
        role,
        via_team,
    };
    use apiferry_core::Role::*;
    vec![
        m(&me, "Saikat Roy", "saikat@example.com", Owner, true),
        m("u2", "Rina Das", "rina@example.com", Admin, true),
        m("u3", "Tanvir Hasan", "tanvir@example.com", Editor, false),
        m("u4", "Mitu Akter", "mitu@example.com", Viewer, true),
    ]
}

fn admin(st: &mut State) {
    clear(st);
    let user = |id: &str, name: &str, email: &str, is_admin| apiferry_core::User {
        id: id.into(),
        name: name.into(),
        email: email.into(),
        is_admin,
    };
    st.team.dialog = Some(crate::team::Dialog::Admin(Box::new(crate::team::AdminDlg {
        users: crate::team::Load::Ready(vec![
            user("1", "saikat", "njmsaikat@gmail.com", true),
            user("2", "Shihab Ahmed", "ahmedshihab7@gmail.com", false),
        ]),
        requests: crate::team::Load::Ready(vec![]),
        access: vec![crate::team::AccessReq {
            created_at: crate::team::now_s() - 600,
            user: user("3", "Diureza", "diureza@gmail.com", false),
        }],
        audit: crate::team::Load::Ready(vec![]),
        ..Default::default()
    })));
}

impl Shots {
    pub fn from_env() -> Option<Shots> {
        let dir = std::path::PathBuf::from(std::env::var_os("APIFERRY_SHOTS")?);
        std::fs::create_dir_all(&dir).ok()?;
        let mut steps: Vec<Step> = vec![
            Step::Set("01-main", clear),
            Step::Set("02-console", |st| {
                clear(st);
                st.console_open = true;
            }),
            Step::Set("10-settings-general", |st| {
                clear(st);
                st.extras.settings_page = Page::General;
                st.modal = Some(Modal::Settings);
            }),
            Step::Set("11-settings-themes", |st| {
                st.extras.settings_page = Page::Themes;
            }),
            Step::Set("12-settings-shortcuts", |st| {
                st.extras.settings_page = Page::Shortcuts;
            }),
            Step::Set("12b-settings-notifications", |st| {
                st.extras.settings_page = Page::Notifications;
            }),
            Step::Set("13-settings-data", |st| {
                st.extras.settings_page = Page::Data;
            }),
            Step::Set("14-settings-certificates", |st| {
                st.extras.settings_page = Page::Certificates;
            }),
            Step::Set("15-settings-proxy", |st| {
                st.extras.settings_page = Page::Proxy;
            }),
            Step::Set("16-settings-about", |st| {
                st.extras.settings_page = Page::About;
            }),
            Step::Set("20-shortcuts", |st| {
                clear(st);
                st.modal = Some(Modal::Shortcuts);
            }),
            Step::Set("21-under-the-hood", |st| {
                clear(st);
                st.modal = Some(Modal::UnderTheHood);
            }),
            Step::Set("22-cookies", |st| {
                clear(st);
                crate::ui::cookies::open(st);
            }),
            Step::Set("23-import", |st| {
                clear(st);
                crate::ui::import::open(st);
            }),
            // APIFERRY_SHOTS_IMPORT=file: the Import dialog with that file read (to see its preview)
            Step::Set("23b-import-file", |st| {
                clear(st);
                if let Some(f) = std::env::var_os("APIFERRY_SHOTS_IMPORT") {
                    crate::ui::import::open_file(st, std::path::Path::new(&f));
                }
            }),
            Step::Set("24-new-collection", |st| {
                clear(st);
                st.modal = Some(Modal::NewCollection { name: String::new() });
            }),
            Step::Set("25-save-as", |st| {
                clear(st);
                if let Some(tab) = st.active {
                    st.modal = Some(Modal::SaveAs {
                        tab,
                        name: "Copy of request".into(),
                        collection: None,
                        parent: None,
                    });
                }
            }),
            Step::Set("03-update", |st| st.update = crate::update::Update::Available("0.2.6".into())),
            Step::Set("27-server-admin", admin),
            // AI tools: your tokens with the tools on them, with Claude Code picked; then the admins' list
            Step::Set("60-ai-account", |st| {
                clear(st);
                st.team.dialog = Some(crate::team::Dialog::Account(crate::team::AccountDlg {
                    pick: Some(0),
                    focus: true,
                    ..Default::default()
                }));
                crate::team::load_account(st);
            }),
            Step::Set("61-ai-admin", |st| {
                clear(st);
                crate::team::open_admin(st, crate::team::AdminPage::Tools);
            }),
            Step::Set("31-team-settings", |st| {
                clear(st);
                if let Some(id) = st.me.as_ref().and_then(|m| m.teams.first()).map(|t| t.id.clone()) {
                    let mut d = crate::team::team_dialog(st, &id);
                    if let crate::team::Dialog::Team(t) = &mut d {
                        t.members = crate::team::Load::Ready(sample_people(st));
                    }
                    st.team.dialog = Some(d);
                }
            }),
            // many workspaces: a compact, searchable list (the window keeps one size on every tab)
            Step::Set("31c-team-workspaces", |st| {
                let tid = st.me.as_ref().and_then(|m| m.teams.first()).map(|t| t.id.clone());
                if let (Some(tid), Some(me)) = (tid, st.me.as_mut()) {
                    for (i, n) in [
                        "Coin APIs",
                        "Laundry APIs",
                        "medikeeper APIs",
                        "MNT APIs",
                        "sms_service",
                        "Your shop",
                        "admin-activity-log",
                        "employee_management",
                        "refiller_service",
                        "Voucher Service",
                        "insurance",
                        "your-locker",
                        "Survey and Loyalty System",
                        "Product Service",
                    ]
                    .iter()
                    .enumerate()
                    {
                        me.workspaces.push(apiferry_core::WorkspaceInfo {
                            id: format!("ws{i}"),
                            name: n.to_string(),
                            role: apiferry_core::Role::Editor,
                            team_id: Some(tid.clone()),
                            private: i == 3,
                        });
                    }
                }
                if let Some(crate::team::Dialog::Team(t)) = st.team.dialog.as_mut() {
                    t.tab = crate::team::TeamTab::Workspaces;
                }
            }),
            Step::Set("31b-team-invite", |st| {
                if let Some(crate::team::Dialog::Team(t)) = st.team.dialog.as_mut() {
                    t.tab = crate::team::TeamTab::Invite;
                    t.new_link = Some("https://apiferry.example.com/join/7f3a9c".into());
                    t.invites = vec![crate::team::Invite {
                        id: "i1".into(),
                        role: "editor".into(),
                        created_by: "Rina Das".into(),
                        created_at: 0,
                        expires_at: crate::team::now_s() + 2 * 86_400,
                        max_uses: 25,
                        uses: 1,
                    }];
                }
            }),
            Step::Set("31c-workspace-general", |st| {
                clear(st);
                let id = st
                    .me
                    .as_ref()
                    .and_then(|m| m.workspaces.iter().find(|w| w.team_id.is_some()))
                    .map(|w| w.id.clone());
                if let Some(id) = id {
                    let mut d = crate::team::workspace_dialog(st, &id);
                    if let crate::team::Dialog::Workspace(w) = &mut d {
                        w.members = crate::team::Load::Ready(sample_people(st));
                    }
                    st.team.dialog = Some(d);
                }
            }),
            Step::Set("31d-workspace-people", |st| {
                if let Some(crate::team::Dialog::Workspace(w)) = st.team.dialog.as_mut() {
                    w.tab = crate::team::WsTab::People;
                }
            }),
            Step::Set("29-chat-dm", |st| {
                clear(st);
                chat_sample(st, "dm");
            }),
            // a long conversation at the bottom, then a new message arrives: it must show in full
            Step::Set("62a-chat-long", |st| {
                clear(st);
                chat_sample(st, "dm");
                let now = crate::team::now_s();
                let me = crate::team::my_id(st);
                if let Some(v) = st.chat.view.as_deref_mut() {
                    for i in 0..14 {
                        v.msgs.push(apiferry_core::ChatMessage {
                            id: 100 + i,
                            channel_id: "dm".into(),
                            user_id: if i % 2 == 0 { "d".into() } else { me.clone() },
                            user_name: if i % 2 == 0 { "Diureza".into() } else { "saikat".into() },
                            body: format!("step {} of the challan checks looks fine", i + 1),
                            at: now - 1_200 + i * 60,
                            ..Default::default()
                        });
                    }
                    v.to_bottom = true;
                }
            }),
            Step::Set("62b-chat-new-message", |st| {
                let at = crate::team::now_s();
                crate::chat::add(
                    st,
                    apiferry_core::ChatMessage {
                        id: 500,
                        channel_id: "dm".into(),
                        user_id: "d".into(),
                        user_name: "Diureza".into(),
                        body: "New one just now: the refund endpoint returns 422 when the amount has decimals.\nCan you check it before the deploy?".into(),
                        at,
                        ..Default::default()
                    },
                );
            }),
            // the attach menu, with enough collections to need the search box
            Step::Set("63-chat-attach", |st| {
                clear(st);
                chat_sample(st, "dm");
                for (i, n) in [
                    "Admin Base Laundry",
                    "Auth",
                    "External Services (Coin, Notification)",
                    "Firebase",
                    "IoT",
                    "IoT URL Request",
                    "Laundry Dashboard",
                    "User Base Laundry",
                ]
                .iter()
                .enumerate()
                {
                    if let Ok(c) =
                        serde_json::from_value(serde_json::json!({"id": format!("c{i}"), "workspace_id": "", "name": n, "rev": 1}))
                    {
                        st.collections.push(c);
                    }
                }
                for (i, n) in ["Local", "Staging", "Production"].iter().enumerate() {
                    if let Ok(e) =
                        serde_json::from_value(serde_json::json!({"id": format!("e{i}"), "workspace_id": "", "name": n, "rev": 1}))
                    {
                        st.envs.push(e);
                    }
                }
                crate::ui::chat::SHOT_ATTACH.store(true, std::sync::atomic::Ordering::Relaxed);
            }),
            // a saved tab and a preview tab (single click in the sidebar): the preview is upright and dimmer
            // a message's Copy just used: "Copied" in green, the actions stay shown
            Step::Set("65-chat-copied", |st| {
                crate::ui::chat::SHOT_ATTACH.store(false, std::sync::atomic::Ordering::Relaxed);
                clear(st);
                chat_sample(st, "dm");
                let id = st
                    .chat
                    .view
                    .as_deref()
                    .and_then(|v| v.msgs.iter().rev().find(|m| m.user_id == "d").map(|m| m.id));
                crate::ui::chat::SHOT_COPIED.store(id.unwrap_or(0), std::sync::atomic::Ordering::Relaxed);
            }),
            Step::Set("64-preview-tab", |st| {
                crate::ui::chat::SHOT_COPIED.store(0, std::sync::atomic::Ordering::Relaxed);
                crate::ui::chat::SHOT_ATTACH.store(false, std::sync::atomic::Ordering::Relaxed);
                clear(st);
                st.chat.open = false;
                st.new_request_tab();
                st.new_request_tab();
                st.new_request_tab();
                let n = st.tabs.len();
                if n >= 3 {
                    st.tabs[n - 3].name = "Get users".into();
                    st.tabs[n - 2].name = "Admin login".into();
                    st.tabs[n - 2].preview = true;
                    st.tabs[n - 1].name = "Refund order".into();
                    st.tabs[n - 1].preview = true;
                }
            }),
            Step::Set("29b-chat-channel", |st| {
                clear(st);
                chat_sample(st, "g");
            }),
            Step::Set("54-chat-search", |st| {
                clear(st);
                chat_sample(st, "g");
                if let Some(v) = st.chat.view.as_deref_mut() {
                    let at = crate::team::now_s();
                    let hit = |id: i64, ch: &str, who: &str, ago: i64, body: &str| apiferry_core::ChatMessage {
                        id,
                        channel_id: ch.into(),
                        user_id: who.into(),
                        user_name: who.into(),
                        body: body.into(),
                        at: at - ago,
                        ..Default::default()
                    };
                    v.find.open = true;
                    v.find.all = true;
                    v.find.text = "refund".into();
                    v.find.searched = true;
                    v.find.results = vec![
                        hit(4, "g", "Shihab Ahmed", 600, "@saikat the refund endpoint returns 500 on staging"),
                        hit(6, "dm", "saikat", 2_940, "and the refund one:"),
                        hit(
                            30,
                            "b",
                            "Diureza",
                            90_000,
                            "migrations for the refund tables ran clean on staging, nothing to do",
                        ),
                    ];
                }
            }),
            Step::Set("55-chat-pins", |st| {
                clear(st);
                chat_sample(st, "g");
                if let Some(v) = st.chat.view.as_deref_mut() {
                    let at = crate::team::now_s();
                    let pin = |i: usize, by: &str| crate::chat::Pin {
                        message: v.msgs[i].clone(),
                        by: by.into(),
                        at: at - 300,
                    };
                    let pins = vec![pin(3, "saikat"), pin(2, "Diureza")];
                    v.pins = pins;
                    v.pins_open = true;
                }
            }),
            Step::Set("29c-snippet-new", |st| {
                clear(st);
                chat_sample(st, "dm");
                crate::snippet::start(st, "dm".into(), "Diureza".into(), SAMPLE_SNIPPET.into());
                if let Some(d) = st.extras.snippets.draft.as_deref_mut() {
                    d.title = "challan-response.json".into();
                    d.message = "this is what staging returns for a refund".into();
                }
            }),
            Step::Set("29d-snippet-view", |st| {
                clear(st);
                chat_sample(st, "dm");
                st.modal = Some(crate::state::Modal::ViewSnippet("sn".into()));
            }),
            Step::Set("28-first-signin", |st| {
                clear(st);
                if let Some(me) = st.me.as_mut() {
                    me.must_change = true; // the bell opens "Choose your own password"
                }
            }),
            Step::Set("27b-admin-requests", |st| {
                admin(st);
                if let Some(crate::team::Dialog::Admin(a)) = st.team.dialog.as_mut() {
                    a.page = crate::team::AdminPage::Requests;
                    a.requests = crate::team::Load::Ready(vec![crate::team::ResetReq {
                        id: "r1".into(),
                        ip: "192.168.15.42".into(),
                        created_at: crate::team::now_s() - 120,
                        user: apiferry_core::User {
                            id: "2".into(),
                            name: "Shihab Ahmed".into(),
                            email: "shihab@example.com".into(),
                            is_admin: false,
                        },
                    }]);
                }
            }),
            Step::Set("27c-admin-reset-code", |st| {
                admin(st);
                if let Some(crate::team::Dialog::Admin(a)) = st.team.dialog.as_mut() {
                    a.page = crate::team::AdminPage::Requests;
                    a.code = Some(crate::team::IssuedCode {
                        code: "FFR-9GT".into(),
                        name: "Shihab Ahmed".into(),
                        email: "shihab@example.com".into(),
                        minutes: 15,
                    });
                }
            }),
            Step::Set("30-forgot-request", |st| {
                clear(st);
                forgot_sample(st, false);
            }),
            Step::Set("30b-forgot-code", |st| {
                clear(st);
                forgot_sample(st, true);
            }),
            Step::Set("26-unsaved", |st| {
                clear(st);
                if let Some(tab) = st.active {
                    st.modal = Some(Modal::Unsaved(tab));
                }
            }),
        ];
        steps.push(Step::Set("29-closed", clear));
        steps.push(Step::Set("40-light-main", |st| {
            clear(st);
            st.settings.theme = crate::theme::ThemeKind::Light;
        }));
        steps.push(Step::Set("40-light-request", |st| {
            clear(st);
            st.new_request_tab();
        }));
        steps.push(Step::Set("41-light-settings-themes", |st| {
            clear(st);
            st.extras.settings_page = Page::Themes;
            st.modal = Some(Modal::Settings);
        }));
        steps.push(Step::Set("42-light-settings-general", |st| {
            st.extras.settings_page = Page::General;
        }));
        steps.push(Step::Set("43-light-team", |st| {
            st.modal = None;
            if let Some(id) = st.me.as_ref().and_then(|m| m.teams.first()).map(|t| t.id.clone()) {
                let mut d = crate::team::team_dialog(st, &id);
                if let crate::team::Dialog::Team(t) = &mut d {
                    t.members = crate::team::Load::Ready(sample_people(st));
                }
                st.team.dialog = Some(d);
            }
        }));
        steps.push(Step::Set("44-light-workspace", |st| {
            clear(st);
            let id = st
                .me
                .as_ref()
                .and_then(|m| m.workspaces.iter().find(|w| w.team_id.is_some()))
                .map(|w| w.id.clone());
            if let Some(id) = id {
                st.team.dialog = Some(crate::team::workspace_dialog(st, &id));
            }
        }));
        steps.push(Step::Set("45-light-chat", |st| {
            clear(st);
            st.chat.open = true;
        }));
        // sample data only: nothing is saved, nothing is sent to the server
        steps.push(Step::Set("52-vault", |st| {
            clear(st);
            st.vault = vec![
                apiferry_core::KV::new("stripe_key", "demo-payment-key-1234"),
                apiferry_core::KV::new("db_password", "correct-horse-battery"),
            ];
            for k in st.vault.iter_mut() {
                k.secret = true;
            }
            crate::ui::vault::open(st);
        }));
        steps.push(Step::Set("53-trash", |st| {
            clear(st);
            st.vault_open = false;
            let ws = st.workspace_id.clone().unwrap_or_default();
            let now = crate::team::now_s();
            let v = |id: i64, kind: &str, name: &str, by: &str, ago: i64| apiferry_core::Version {
                id,
                workspace_id: ws.clone(),
                kind: kind.into(),
                doc_id: format!("d{id}"),
                name: name.into(),
                action: "delete".into(),
                by: by.into(),
                at: now - ago,
                ..Default::default()
            };
            st.trash.open = true;
            st.trash.ws = ws.clone();
            st.trash.load = crate::team::Load::Ready(vec![
                v(4, "request", "Create pet", "Asha Rahman", 420),
                v(3, "folder", "Legacy v1", "Tanvir Hasan", 7200),
                v(2, "environment", "Staging", "Asha Rahman", 90_000),
                v(1, "collection", "Petstore (old)", "Tanvir Hasan", 400_000),
            ]);
        }));
        steps.push(Step::Set("51-find-replace", |st| {
            clear(st);
            st.settings.theme = crate::theme::ThemeKind::Dark;
            st.extras.find = Some(Box::new(crate::ui::find_replace::Dlg::new("http")));
        }));
        steps.push(Step::Set("50-0-tab", |st| {
            clear(st);
            st.new_request_tab();
        }));
        steps.push(Step::Set("50-body-wrap-find", |st| {
            st.settings.theme = crate::theme::ThemeKind::Dark;
            body_sample(st, crate::state::BodyMode::Pretty);
            *crate::ui::response::SHOT_FIND.lock().unwrap() = Some("user 1".into());
        }));
        steps.push(Step::Set("50-body-table", |st| {
            st.settings.theme = crate::theme::ThemeKind::Dark;
            body_sample(st, crate::state::BodyMode::Table)
        }));
        steps.push(Step::Set("50-light-body", |st| {
            body_sample(st, crate::state::BodyMode::Pretty);
            st.settings.theme = crate::theme::ThemeKind::Light;
            *crate::ui::response::SHOT_FIND.lock().unwrap() = Some("example".into());
        }));
        for c in std::env::var("APIFERRY_SHOTS_CLICKS").unwrap_or_default().split(';') {
            let Some((name, xy)) = c.split_once(':') else { continue };
            let v: Vec<&str> = xy.split(',').collect();
            if let [x, y, rest @ ..] = v.as_slice() {
                if let (Ok(x), Ok(y)) = (x.parse(), y.parse()) {
                    steps.push(Step::Click(name.to_owned(), egui::pos2(x, y), rest.first() == Some(&"r")));
                }
            }
        }
        // APIFERRY_SHOTS_ONLY=30,27b: only the steps whose names start with these
        if let Ok(only) = std::env::var("APIFERRY_SHOTS_ONLY") {
            let keep: Vec<&str> = only.split(',').filter(|p| !p.is_empty()).collect();
            steps.retain(|s| match s {
                Step::Set(n, _) => keep.iter().any(|k| n.starts_with(k)),
                Step::Click(..) => true,
            });
        }
        Some(Shots {
            dir,
            steps,
            at: 0,
            frames: 0,
            saved: Arc::new(AtomicBool::new(false)),
            asked: false,
            begun: false,
        })
    }

    /// Clicks of the current step, put into this frame's input.
    pub fn input(&mut self, raw: &mut egui::RawInput) {
        if let Some(Step::Click(_, at, right)) = self.steps.get(self.at) {
            let button = if *right {
                egui::PointerButton::Secondary
            } else {
                egui::PointerButton::Primary
            };
            let ev = |pressed| egui::Event::PointerButton {
                pos: *at,
                button,
                pressed,
                modifiers: Default::default(),
            };
            match self.frames {
                0 => raw.events.push(egui::Event::PointerMoved(*at)),
                1 => raw.events.push(ev(true)),
                2 => raw.events.push(ev(false)),
                _ => {}
            }
        }
    }

    /// Before the frame is drawn: set up the step, picture it once it has settled, move on.
    pub fn step(&mut self, ctx: &egui::Context, st: &mut State) {
        ctx.request_repaint();
        // wait for the main screen once at start (later steps may show the sign-in screen)
        if !self.begun {
            if !matches!(st.screen, crate::state::Screen::Main) {
                return;
            }
            self.begun = true;
        }
        let Some(step) = self.steps.get(self.at) else {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        };
        if self.frames == 0 {
            if let Step::Set(_, f) = step {
                f(st);
            }
        }
        self.frames += 1;
        if self.frames == 12 && !self.asked {
            self.asked = true;
            let name = match step {
                Step::Set(n, _) => n.to_string(),
                Step::Click(n, ..) => format!("30-{n}"),
            };
            let path = self.dir.join(format!("{name}.ppm"));
            let saved = self.saved.clone();
            ctx.request_screenshot(move |img| {
                let [w, h] = img.resolution();
                let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
                for c in img.pixels() {
                    out.extend_from_slice(&[c.r(), c.g(), c.b()]);
                }
                let _ = std::fs::write(path, out);
                saved.store(true, Ordering::SeqCst);
            });
        }
        if self.asked && self.saved.swap(false, Ordering::SeqCst) {
            self.at += 1;
            self.frames = 0;
            self.asked = false;
        }
    }
}
