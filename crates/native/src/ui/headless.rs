//! Headless draw tests for the dialogs and panels: each one is drawn into an `egui::Context`
//! with no window, so a panic, an endless repaint or a wrong state change shows up in
//! `cargo test`. They never touch the real config or data folder.

use crate::extras::RightPanel;
use crate::state::{ConsoleLine, Modal, State, TabKind};
use crate::ui;
use apiferry_core::{Auth, Collection, Item, ItemData, RequestData};
use eframe::egui::{self, Context, RawInput, Ui};

/// A state with one collection holding one request, using a temp config and data folder.
fn state() -> State {
    let dir = std::env::temp_dir().join(format!("apiferry-native-test-{}", std::process::id()));
    std::env::set_var("APIFERRY_NATIVE_CONFIG", &dir);
    std::env::set_var("APIFERRY_NATIVE_DATA", &dir);
    let mut st = State::new(crate::net::Net::default(), vec![]);
    st.workspace_id = Some("w".into());
    st.collections.push(Collection {
        id: "c".into(),
        workspace_id: "w".into(),
        name: "Pets".into(),
        description: "# Pets\n\nA **demo** API. See `GET /pets`.\n\n- one\n- two".into(),
        auth: Auth::None,
        variables: vec![],
        pre_request_script: String::new(),
        test_script: String::new(),
        rev: 1,
        updated_by: String::new(),
        updated_at: 0,
    });
    st.items.push(Item {
        id: "r".into(),
        collection_id: "c".into(),
        parent_id: None,
        name: "List pets".into(),
        sort: 1.0,
        data: ItemData::Request(RequestData {
            url: "https://h.test/pets?limit={{n}}".into(),
            ..Default::default()
        }),
        rev: 1,
        updated_by: String::new(),
        updated_at: 0,
    });
    st.reindex();
    st
}

/// Draw `f` for a few frames on a 1280x800 screen.
fn frames(st: &mut State, mut f: impl FnMut(&mut Ui, &mut State)) {
    let ctx = Context::default();
    crate::theme::apply(&ctx, crate::theme::ThemeKind::Dark);
    let mut drawn = 0;
    for _ in 0..3 {
        let input = RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))),
            ..Default::default()
        };
        let out = ctx.run_ui(input, |ui| f(ui, st));
        drawn += out.shapes.len();
        out.drop_without_applying_deltas();
    }
    assert!(drawn > 0, "nothing was drawn");
}

fn modal(st: &mut State, m: Modal) {
    st.modal = Some(m);
    frames(st, |ui, st| ui::modals::show(&ui.ctx().clone(), st, None, None));
}

#[test]
fn settings_draws_every_page() {
    let mut st = state();
    use ui::settings::Page::*;
    for page in [General, Themes, Shortcuts, Data, Certificates, Proxy, About] {
        st.extras.settings_page = page;
        modal(&mut st, Modal::Settings);
        assert_eq!(st.modal, Some(Modal::Settings), "{page:?}");
    }
}

/// The settings window once grew every frame (a separator taking all the height there is, inside a
/// window that sizes itself to its content). Its size must settle and stay put.
#[test]
fn settings_window_keeps_its_size() {
    let mut st = state();
    st.modal = Some(Modal::Settings);
    let ctx = Context::default();
    crate::theme::apply(&ctx, crate::theme::ThemeKind::Dark);
    let mut heights = vec![];
    for _ in 0..12 {
        let input = RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))),
            ..Default::default()
        };
        let out = ctx.run_ui(input, |ui| ui::modals::show(&ui.ctx().clone(), &mut st, None, None));
        out.drop_without_applying_deltas();
        // the window's own area (not the dark backdrop over the whole screen)
        let area = ctx
            .memory(|m| m.area_rect(egui::Id::unique("modal")))
            .expect("the settings window was drawn");
        heights.push(area.height());
    }
    let settled = heights[4];
    assert!(
        heights[4..].iter().all(|h| (h - settled).abs() < 0.5),
        "the window keeps growing: {heights:?}"
    );
    assert!(settled > 300.0 && settled < 800.0, "the window fits the screen: {heights:?}");
}

/// Menus are as wide as their longest item, not the widest a menu may be.
#[test]
fn a_menu_is_as_wide_as_its_longest_item() {
    let ctx = Context::default();
    crate::theme::apply(&ctx, crate::theme::ThemeKind::Dark);
    let items = [
        "Add request",
        "Add folder",
        "Run collection",
        "Rename",
        "Pull or merge changes",
        "Delete",
    ];
    let id = egui::Id::unique("menu-width-test");
    let mut widths = vec![];
    for _ in 0..6 {
        let input = RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))),
            ..Default::default()
        };
        let out = ctx.run_ui(input, |ui| {
            egui::Area::new(id).show(ui.ctx(), |ui| {
                egui::Frame::menu(ui.style()).show(ui, |ui| {
                    for it in items {
                        ui::menu_item(ui, "rename", it);
                    }
                });
            });
        });
        out.drop_without_applying_deltas();
        widths.push(ctx.memory(|m| m.area_rect(id)).map(|r| r.width()).unwrap_or(0.0));
    }
    let w = widths[5];
    assert!(w > 150.0 && w < 280.0, "menu width {w}: {widths:?}");
    assert!((widths[2] - w).abs() < 0.5, "the menu keeps changing width: {widths:?}");
}

#[test]
fn cookies_dialog_draws_both_pages() {
    let mut st = state();
    ui::cookies::open(&mut st);
    modal(&mut st, Modal::Cookies);
    assert!(st.extras.cookies.is_some());
    if let Some(d) = st.extras.cookies.as_mut() {
        d.allowlist = true;
    }
    modal(&mut st, Modal::Cookies);
}

#[test]
fn import_dialog_draws_each_source() {
    let mut st = state();
    ui::import::open(&mut st);
    for source in [ui::import::Source::File, ui::import::Source::Text, ui::import::Source::Link] {
        if let Some(d) = st.extras.import.as_mut() {
            d.source = source;
            d.preview = Some(Ok(ui::import::Preview {
                format: "Postman Collection v2.1".into(),
                collections: vec![("Pets".into(), 3, 1)],
                environments: vec!["Local".into()],
                warnings: vec!["one thing was skipped".into()],
            }));
        }
        modal(&mut st, Modal::Import);
        assert!(st.extras.import.is_some());
    }
}

#[test]
fn code_panel_shows_a_snippet() {
    let mut st = state();
    st.open_item("r", false);
    st.extras.right = Some(RightPanel::Code);
    frames(&mut st, |ui, st| {
        assert!(ui::rightbar::panel(ui, st));
    });
    let text = st.extras.code.as_ref().map(|c| c.text.clone()).unwrap_or_default();
    assert!(text.contains("curl") && text.contains("h.test/pets"), "{text}");
    // closing the panel frees the cached snippet
    st.extras.right = None;
    frames(&mut st, |ui, st| {
        crate::extras::tidy(&ui.ctx().clone(), st);
        ui.label("x");
    });
    assert!(st.extras.code.is_none());
}

#[test]
fn docs_panel_draws_markdown() {
    let mut st = state();
    st.open_item("r", false);
    if let Some(k) = st.active {
        if let Some(t) = st.tab_mut(k) {
            t.draft.description = "## Notes\n\n1. first\n2. second\n\n```\ncode\n```".into();
        }
    }
    st.extras.right = Some(RightPanel::Docs);
    frames(&mut st, |ui, st| {
        ui::rightbar::panel(ui, st);
    });
}

#[test]
fn collection_overview_draws_every_section() {
    let mut st = state();
    ui::collection::open(&mut st, "c", false);
    let key = st.active.unwrap_or_default();
    assert!(matches!(st.tab(key).map(|t| &t.kind), Some(TabKind::Overview(id)) if id == "c"));
    frames(&mut st, |ui, st| ui::collection::show(ui, st, key));
    assert!(!st.tab(key).is_some_and(|t| t.dirty), "drawing must not mark it edited");
}

#[test]
fn console_draws_network_details() {
    let mut st = state();
    st.console_open = true;
    st.console.push(ConsoleLine {
        method: "GET".into(),
        url: "https://h.test/pets".into(),
        status: 200,
        time_ms: 12,
        size: 20,
        error: None,
        script: false,
        detail: Some(Box::new(ui::console::Detail {
            request_headers: vec![("Accept".into(), "*/*".into())],
            request_body: String::new(),
            response_headers: vec![("Content-Type".into(), "application/json".into())],
            response_body: "{\"ok\":true}".into(),
        })),
    });
    st.console.push(ConsoleLine {
        method: "warn".into(),
        url: "a script warning".into(),
        status: 0,
        time_ms: 0,
        size: 0,
        error: None,
        script: true,
        detail: None,
    });
    st.extras.console.query = "pets".into();
    frames(&mut st, ui::console::show);
}

#[test]
fn unsaved_dialog_draws() {
    let mut st = state();
    st.open_item("r", false);
    let key = st.active.unwrap_or_default();
    if let Some(t) = st.tab_mut(key) {
        t.draft.url.push_str("&x=1");
        t.edited();
    }
    st.close_tab(key);
    assert_eq!(st.modal, Some(Modal::Unsaved(key)));
    modal(&mut st, Modal::Unsaved(key));
    assert!(st.tab(key).is_some(), "the tab stays until the user picks");
}

/// One frame with these input events on a 1280x800 screen.
fn frame_with(ctx: &Context, st: &mut State, events: Vec<egui::Event>, mut f: impl FnMut(&mut Ui, &mut State)) {
    let input = RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))),
        events,
        ..Default::default()
    };
    ctx.run_ui(input, |ui| f(ui, st)).drop_without_applying_deltas();
}

fn key(k: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key: k,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn toasted(st: &State, text: &str) -> bool {
    st.toasts.iter().any(|t| t.text.contains(text))
}

#[test]
fn enter_in_the_url_bar_sends() {
    let mut st = state();
    st.open_item("r", false);
    let k = st.active.unwrap_or_default();
    if let Some(t) = st.tab_mut(k) {
        t.draft.url.clear(); // sending then only says "Enter a URL first." (no network)
    }
    let ctx = Context::default();
    st.focus_url = true;
    let draw = |ui: &mut Ui, st: &mut State| ui::request::show(ui, st, k);
    frame_with(&ctx, &mut st, vec![], draw);
    frame_with(&ctx, &mut st, vec![], draw);
    frame_with(&ctx, &mut st, vec![key(egui::Key::Enter, egui::Modifiers::NONE)], draw);
    assert!(toasted(&st, "Enter a URL first"), "Enter in the URL bar didn't send");
}

#[test]
fn ctrl_enter_in_a_text_box_that_posts_is_left_to_it() {
    let mut st = state();
    st.open_item("r", false);
    let k = st.active.unwrap_or_default();
    if let Some(t) = st.tab_mut(k) {
        t.draft.url.clear();
    }
    let ctx = Context::default();
    let mut text = String::from("hello");
    let mut posted = false;
    let mut draw = |ui: &mut Ui, st: &mut State, claim: bool, posted: &mut bool| {
        crate::app::shortcuts(ui.ctx(), st);
        let id = egui::Id::unique("composer");
        let r = ui.add(egui::TextEdit::multiline(&mut text).id(id));
        r.request_focus();
        if claim {
            ui::owns_cmd_enter(ui, r.id);
        }
        let ctrl_enter =
            |e: &egui::Event| matches!(e, egui::Event::Key { key: egui::Key::Enter, pressed: true, modifiers, .. } if modifiers.command);
        if ui.input(|i| i.events.iter().any(ctrl_enter)) {
            *posted = true;
        }
    };
    let ctrl_enter = || vec![key(egui::Key::Enter, egui::Modifiers::COMMAND)];
    frame_with(&ctx, &mut st, vec![], |ui, st| draw(ui, st, true, &mut posted));
    frame_with(&ctx, &mut st, ctrl_enter(), |ui, st| draw(ui, st, true, &mut posted));
    assert!(posted, "the text box should get its Ctrl+Enter");
    assert!(!toasted(&st, "Enter a URL first"), "Ctrl+Enter in a text box also sent the request");
    // anywhere else, Ctrl+Enter still sends
    let ctx = Context::default();
    posted = false;
    frame_with(&ctx, &mut st, vec![], |ui, st| draw(ui, st, false, &mut posted));
    frame_with(&ctx, &mut st, ctrl_enter(), |ui, st| draw(ui, st, false, &mut posted));
    assert!(toasted(&st, "Enter a URL first"));
}

// ---------------------------------------------------------------------------------------------
// sizes: every dialog fits its content, settles at once and stays put

/// The screens every dialog is tried on: a usual laptop, a small window and the smallest the
/// app allows (see `main.rs`).
const SCREENS: [(f32, f32); 3] = [(1280.0, 800.0), (900.0, 600.0), (900.0, 560.0)];

fn screen(w: f32, h: f32) -> RawInput {
    RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h))),
        ..Default::default()
    }
}

/// What is wrong with these sizes, if anything: not drawn, still changing after 4 frames,
/// off the screen, or bigger than `cap` (the most the dialog's content needs).
fn size_problem(rects: &[egui::Rect], (w, h): (f32, f32), cap: egui::Vec2) -> Option<String> {
    let last = rects[rects.len() - 1];
    if !last.is_positive() {
        return Some("not drawn".into());
    }
    let sizes: Vec<_> = rects.iter().map(|r| (r.width().round(), r.height().round())).collect();
    if rects[4..]
        .iter()
        .any(|r| (r.min - last.min).length() > 0.5 || (r.size() - last.size()).length() > 0.5)
    {
        return Some(format!("keeps changing: {sizes:?}"));
    }
    let scr = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h));
    if !scr.expand(0.5).contains_rect(last) {
        return Some(format!("off the screen: {last:?}"));
    }
    if last.width() > cap.x || last.height() > cap.y {
        return Some(format!(
            "{:.0}x{:.0}, more than {:.0}x{:.0}",
            last.width(),
            last.height(),
            cap.x,
            cap.y
        ));
    }
    None
}

/// A signed-in user with one team and one workspace, for the team dialogs.
fn me() -> apiferry_core::Me {
    use apiferry_core::{Me, Role, TeamInfo, User, WorkspaceInfo};
    Me {
        user: User {
            id: "u".into(),
            name: "Ada Lovelace".into(),
            email: "ada@h.test".into(),
            is_admin: true,
        },
        workspaces: vec![WorkspaceInfo {
            id: "w".into(),
            name: "Payments".into(),
            role: Role::Owner,
            team_id: Some("t".into()),
            private: false,
        }],
        teams: vec![TeamInfo {
            id: "t".into(),
            name: "Core".into(),
            role: Role::Owner,
        }],
        notices: true,
        must_change: false,
        waiting_for_team: false,
    }
}

/// Opens a dialog (or sets up a case) in a fresh state.
type Opener = Box<dyn Fn(&mut State, &Context)>;
/// Reads what a text box holds now.
type Reader = Box<dyn Fn(&mut State, &Context) -> String>;
/// Sets up a case.
type Setup = Box<dyn Fn(&mut State)>;

/// One dialog to try: its name, how to open it, the id of its area and how to draw it, and the
/// most room its content needs (width, height).
struct DialogCase {
    name: String,
    open: Opener,
    area: egui::Id,
    draw: fn(&Context, &mut State),
    cap: (f32, f32),
}

fn app_modal(ctx: &Context, st: &mut State) {
    ui::modals::show(ctx, st, Some(30), Some(0.1));
}

fn team_dialogs(ctx: &Context, st: &mut State) {
    ui::team::dialogs(ctx, st);
}

fn file_pick(ctx: &Context, st: &mut State) {
    ui::filepick::show(ctx, st);
}

/// Every dialog in the app: each `Modal`, each settings page, the cookie and import pages, each
/// team dialog, the "are you sure" question and the file picker.
fn every_dialog() -> Vec<DialogCase> {
    use crate::state::ConfirmAction;
    use crate::team::{self, Dialog, Load, Then};
    use ui::team::Act;
    let modal_id = egui::Id::unique("modal");
    let mut out = vec![];
    let mut modal = |name: &str, cap: (f32, f32), open: Opener| {
        out.push(DialogCase {
            name: name.into(),
            open,
            area: modal_id,
            draw: app_modal,
            cap,
        });
    };
    let set = |m: Modal| -> Opener { Box::new(move |st, _| st.modal = Some(m.clone())) };
    let small = (420.0, 240.0);
    modal(
        "rename",
        small,
        set(Modal::Rename {
            kind: "item",
            id: "r".into(),
            name: "List pets".into(),
        }),
    );
    modal("new collection", small, set(Modal::NewCollection { name: String::new() }));
    modal(
        "confirm delete",
        small,
        set(Modal::Confirm {
            title: "Delete collection?".into(),
            body: "\"Pets\" and everything in it is deleted.".into(),
            action: ConfirmAction::DeleteCollection("c".into()),
        }),
    );
    modal(
        "save as",
        (420.0, 280.0),
        set(Modal::SaveAs {
            tab: 1,
            name: "List pets".into(),
            collection: Some("c".into()),
            parent: None,
        }),
    );
    modal("shortcuts", (540.0, 600.0), set(Modal::Shortcuts));
    modal("under the hood", (540.0, 480.0), set(Modal::UnderTheHood));
    use ui::settings::Page::*;
    for page in [General, Themes, Shortcuts, Data, Certificates, Proxy, About] {
        modal(
            &format!("settings: {page:?}"),
            (740.0, 560.0),
            Box::new(move |st, _| {
                st.extras.settings_page = page;
                st.modal = Some(Modal::Settings);
            }),
        );
    }
    for allow in [false, true] {
        modal(
            &format!("cookies (allowlist {allow})"),
            (660.0, 340.0),
            Box::new(move |st, _| {
                ui::cookies::open(st);
                if let Some(d) = st.extras.cookies.as_mut() {
                    d.allowlist = allow;
                }
                st.modal = Some(Modal::Cookies);
            }),
        );
    }
    for source in [ui::import::Source::File, ui::import::Source::Text, ui::import::Source::Link] {
        modal(
            &format!("import: {source:?}"),
            (660.0, 360.0),
            Box::new(move |st, _| {
                ui::import::open(st);
                if let Some(d) = st.extras.import.as_mut() {
                    d.source = source;
                }
                st.modal = Some(Modal::Import);
            }),
        );
    }
    modal(
        "unsaved changes",
        (460.0, 240.0),
        Box::new(|st, _| {
            st.open_item("r", false);
            st.modal = st.active.map(Modal::Unsaved);
        }),
    );
    // the team dialogs, each in the frame of `ui::team::frame`
    let mut teamd = |key: &str, cap: (f32, f32), open: Opener| {
        out.push(DialogCase {
            name: format!("team: {key}"),
            open: Box::new(move |st, ctx| {
                st.me = Some(me());
                open(st, ctx)
            }),
            area: egui::Id::unique(("team-dialog", key)),
            draw: team_dialogs,
            cap,
        });
    };
    let act = |a: Act| -> Opener { Box::new(move |st, _| ui::team::run(st, a.clone())) };
    teamd("new-ws", (440.0, 300.0), act(Act::NewWorkspace(None)));
    teamd("new-team", (440.0, 280.0), act(Act::NewTeam));
    teamd("ws", (620.0, 480.0), act(Act::WorkspaceSettings("w".into())));
    teamd("team", (660.0, 480.0), act(Act::TeamSettings("t".into())));
    // taller since "Connect an AI tool" sits at its top
    teamd("account", (540.0, 360.0), act(Act::Account));
    teamd("fork", (480.0, 300.0), act(Act::Fork("c".into())));
    teamd("fork-status", (480.0, 240.0), act(Act::ForkStatus("c".into())));
    teamd("share", (540.0, 300.0), act(Act::Share("c".into())));
    teamd("mock", (540.0, 240.0), act(Act::Mock("c".into())));
    teamd("monitor", (620.0, 240.0), act(Act::Monitor("c".into())));
    teamd("roles", (620.0, 240.0), act(Act::Roles("c".into())));
    teamd(
        "version",
        (740.0, 240.0),
        Box::new(|st, _| team::open(st, Dialog::Version(team::VersionDlg::new(1)))),
    );
    teamd(
        "merge",
        (540.0, 240.0),
        Box::new(|st, _| {
            let plan = Load::Ready(team::Plan {
                changed: vec!["List pets".into()],
                ..Default::default()
            });
            team::open(
                st,
                Dialog::Merge(team::MergeDlg {
                    collection: "c".into(),
                    pull: true,
                    plan,
                    busy: false,
                }),
            )
        }),
    );
    out.push(DialogCase {
        name: "are you sure (team)".into(),
        open: Box::new(|st, _| {
            st.team.ask(
                "Delete workspace?",
                "Everything in it is deleted.",
                "Delete",
                Then::DeleteWorkspace("w".into()),
            )
        }),
        area: egui::Id::unique(("apiferry_confirm", "Delete workspace?")),
        draw: team_dialogs,
        cap: (360.0, 200.0),
    });
    out.push(DialogCase {
        name: "file picker".into(),
        open: Box::new(|_, ctx| {
            let pick = ui::filepick::FilePick::open_file(ui::filepick::Purpose::Import, "Import a file", &["json"]);
            ui::filepick::open(ctx, pick);
        }),
        area: egui::Id::unique("file-pick-modal"),
        draw: file_pick,
        cap: (740.0, 520.0),
    });
    out
}

/// Every dialog, on a big and a small screen: its size settles within 4 frames and stays put, it
/// is on the screen, and it is no bigger than its content needs (no huge empty dialogs). The
/// team dialogs once filled three quarters of the screen around one text box.
#[test]
fn every_dialog_fits_and_keeps_its_size() {
    let mut bad = vec![];
    for (w, h) in SCREENS {
        for case in every_dialog() {
            let mut st = state();
            let ctx = Context::default();
            crate::theme::apply(&ctx, crate::theme::ThemeKind::Dark);
            ctx.run_ui(screen(w, h), |_| {}).drop_without_applying_deltas();
            (case.open)(&mut st, &ctx);
            let mut rects = vec![];
            for _ in 0..12 {
                ctx.run_ui(screen(w, h), |ui| (case.draw)(&ui.ctx().clone(), &mut st))
                    .drop_without_applying_deltas();
                rects.push(ctx.memory(|m| m.area_rect(case.area)).unwrap_or(egui::Rect::NOTHING));
            }
            if let Some(why) = size_problem(&rects, (w, h), egui::vec2(case.cap.0, case.cap.1)) {
                bad.push(format!("{w}x{h} {}: {why}", case.name));
            }
        }
    }
    assert!(bad.is_empty(), "dialogs with a wrong size:\n{}", bad.join("\n"));
}

/// Every shape drawn, nested lists opened up.
fn flat_shapes(out: &egui::FullOutput) -> Vec<egui::Shape> {
    fn walk(s: &egui::Shape, into: &mut Vec<egui::Shape>) {
        match s {
            egui::Shape::Vec(v) => v.iter().for_each(|x| walk(x, into)),
            other => into.push(other.clone()),
        }
    }
    let mut v = vec![];
    for c in &out.shapes {
        walk(&c.shape, &mut v);
    }
    v
}

/// The key/value table (Params, Headers...): the text in each cell is padded from the cell's
/// edge and its focus outline, like the column titles above it; the empty last row has an
/// enable box like the others instead of a gap. (egui 0.38 drops `.margin()` on a text box
/// that has its own frame, so the text once sat on the cell's edge.)
#[test]
fn key_value_cells_line_up_and_pad_their_text() {
    use apiferry_core::model::KV;
    let ctx = Context::default();
    crate::theme::apply(&ctx, crate::theme::ThemeKind::Dark);
    let mut rows = vec![KV {
        key: "limit".into(),
        value: "10".into(),
        enabled: true,
        ..Default::default()
    }];
    let table = egui::Id::unique(("params", 7u64));
    let area = egui::Rect::from_min_size(egui::pos2(100.0, 50.0), egui::vec2(700.0, 400.0));
    let mut last = None;
    for f in 0..4 {
        let out = ctx.run_ui(screen(1280.0, 800.0), |ui| {
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area));
            crate::widgets::KvTable::new(("params", 7u64), &mut rows).show(&mut child);
        });
        if f == 1 {
            // focus the Key cell of the empty last row
            ctx.memory_mut(|m| m.request_focus(table.with(1usize).with("k")));
        }
        if let Some(prev) = last.replace(out) {
            prev.drop_without_applying_deltas();
        }
    }
    let Some(out) = last else { return };
    let shapes = flat_shapes(&out);
    out.drop_without_applying_deltas();
    let text_x = |t: &str, row: egui::Rect| {
        shapes.iter().find_map(|s| match s {
            egui::Shape::Text(x) if x.galley.job.text == t && row.contains(x.pos + egui::vec2(1.0, 1.0)) => Some(x.pos.x),
            _ => None,
        })
    };
    let cell = |i: usize, tag: &str| ctx.read_response(table.with(i).with(tag)).map(|r| r.rect);
    let (Some(k0), Some(v0), Some(k1), Some(v1)) = (cell(0, "k"), cell(0, "v"), cell(1, "k"), cell(1, "v")) else {
        panic!("the table's cells were not drawn");
    };
    for (what, text, c) in [
        ("key", "limit", k0),
        ("value", "10", v0),
        ("empty key", "Key", k1),
        ("empty value", "Value", v1),
    ] {
        let x = text_x(text, c).unwrap_or_else(|| panic!("no {what} text in its cell"));
        assert!(
            x - c.min.x >= 6.0,
            "the {what} text touches its cell's left edge: text at {x}, cell {c:?}"
        );
    }
    // the focus outline sits inside the focused cell, with room around the text
    let outline = shapes.iter().find_map(|s| match s {
        egui::Shape::Rect(r) if r.stroke.width > 1.0 && k1.expand(0.5).contains_rect(r.rect) => Some(r.rect),
        _ => None,
    });
    let outline = outline.expect("the focused cell has an outline inside it");
    let hint_x = text_x("Key", k1).unwrap_or(0.0);
    assert!(
        hint_x - outline.min.x >= 5.0,
        "the text touches the focus outline: {hint_x} vs {outline:?}"
    );
    // the empty last row has an enable box in the same column as the row above
    let check_col = |row: egui::Rect| egui::Rect::from_min_max(egui::pos2(k0.min.x - 28.0, row.min.y), egui::pos2(k0.min.x, row.max.y));
    let has_box = |col: egui::Rect| {
        shapes
            .iter()
            .any(|s| matches!(s, egui::Shape::Rect(r) if col.contains_rect(r.rect) && r.rect.width() > 8.0))
    };
    assert!(has_box(check_col(k0)), "the first row has an enable box");
    assert!(
        has_box(check_col(k1)),
        "the empty last row has no enable box: a gap at the start of the row"
    );
}

/// A long name, to check names are cut short with … instead of pushing the layout.
const LONG: &str = "Payments and refunds API for the merchant dashboard, version two (do not use in production)";

/// The whole window at a small, a medium, the user's and a big size, with long names
/// everywhere: nothing is laid out left of the window or off its right edge, the left rail,
/// sidebar and header all start inside the window, the layout settles (nothing grows frame
/// after frame), and long names are cut short with … inside their room.
#[test]
fn main_window_fits_at_every_size() {
    let mut bad = vec![];
    let sizes = [(900.0, 560.0), (900.0, 600.0), (1024.0, 700.0), (1828.0, 845.0), (1920.0, 1080.0)];
    // each size plain, and with the console open and the response beside the request
    for (w, h, busy) in sizes.iter().flat_map(|&(w, h)| [(w, h, false), (w, h, true)]) {
        let mut st = state();
        st.console_open = busy;
        st.settings.two_pane = busy;
        st.screen = crate::state::Screen::Main;
        let mut me = me();
        me.workspaces[0].name = LONG.into();
        st.me = Some(me);
        st.collections[0].name = LONG.into();
        if let Some(it) = st.items.first_mut() {
            it.name = LONG.into();
        }
        st.reindex();
        st.open_item("r", false);
        let mut app = crate::app::App::for_test(st);
        let ctx = Context::default();
        crate::theme::apply(&ctx, crate::theme::ThemeKind::Dark);
        let mut used = vec![];
        let mut texts = vec![];
        for f in 0..8 {
            let out = ctx.run_ui(screen(w, h), |ui| app.frame(ui));
            used.push(ctx.globally_used_rect());
            if f == 7 {
                for c in &out.shapes {
                    let mut v = vec![];
                    fn walk(s: &egui::Shape, into: &mut Vec<egui::Shape>) {
                        match s {
                            egui::Shape::Vec(v) => v.iter().for_each(|x| walk(x, into)),
                            o => into.push(o.clone()),
                        }
                    }
                    walk(&c.shape, &mut v);
                    for s in v {
                        if let egui::Shape::Text(t) = s {
                            let shown = egui::Rect::from_min_size(t.pos, t.galley.size()).intersect(c.clip_rect);
                            texts.push((
                                t.galley.job.text.clone(),
                                egui::Rect::from_min_size(t.pos, t.galley.size()),
                                c.clip_rect,
                                shown,
                            ));
                        }
                    }
                }
            }
            out.drop_without_applying_deltas();
        }
        let tag = format!("{w}x{h}{}", if busy { " with console, side by side" } else { "" });
        if used[4..].iter().any(|r| (r.size() - used[7].size()).length() > 0.5) {
            bad.push(format!(
                "{tag}: the layout keeps changing: {:?}",
                used.iter().map(|r| r.size()).collect::<Vec<_>>()
            ));
        }
        let scr = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h));
        for (text, full, clip, shown) in &texts {
            if shown.is_positive() && !scr.expand(0.5).contains_rect(*shown) {
                bad.push(format!("{tag}: {text:?} is drawn outside the window at {shown:?}"));
            }
            // a long name: cut short with … to the room it is shown in, not clipped mid-letter
            if text.contains("Payments and refunds") && full.width() > clip.width() + 1.0 {
                bad.push(format!(
                    "{tag}: {:.30}… is {:.0} px wide in {:.0} px, cut mid-letter",
                    text,
                    full.width(),
                    clip.width()
                ));
            }
        }
        let at = |t: &str| texts.iter().find(|x| x.0 == t).map(|x| x.3);
        match at("Collections") {
            Some(r) if r.min.x >= 0.0 && r.max.x <= crate::theme::RAIL_W => {}
            other => bad.push(format!("{tag}: the left rail's 'Collections' is at {other:?}")),
        }
        match at("Apiferry") {
            Some(r) if r.min.x >= 0.0 && r.width() > 40.0 => {}
            other => bad.push(format!("{tag}: the header's name is at {other:?}")),
        }
        // the header's search box and the request's Save button are not pushed out by long names
        match texts.iter().find(|x| x.0.starts_with("Search Apiferry")) {
            Some(x) if x.3.width() >= x.1.width() - 1.0 => {}
            other => bad.push(format!(
                "{tag}: the header's search box is squeezed: {:?}",
                other.map(|x| (x.1, x.3))
            )),
        }
        match at("Save") {
            Some(r) if r.width() > 20.0 && r.max.x <= w => {}
            other => bad.push(format!("{tag}: the request's Save button is at {other:?}")),
        }
        match at("AL") {
            Some(r) if r.max.x <= w => {}
            other => bad.push(format!("{tag}: the account button (right end of the header) is at {other:?}")),
        }
    }
    assert!(bad.is_empty(), "main window problems:\n{}", bad.join("\n"));
}

/// The features of dependency `name` in Cargo.toml (its one line), after the section `section`.
fn dep_features(toml: &str, section: &str, name: &str) -> Vec<String> {
    let mut in_section = false;
    for line in toml.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.starts_with('[') {
            in_section = line == section;
            continue;
        }
        if !in_section || !line.starts_with(&format!("{name} ")) && !line.starts_with(&format!("{name}=")) {
            continue;
        }
        // "features = [...]" (not the "default-features = false" before it)
        let Some(at) = line.find("features = [") else { return vec![] };
        let list = line[at + "features = [".len()..].split(']').next().unwrap_or("");
        return list
            .split(',')
            .map(|f| f.trim().trim_matches('"').to_string())
            .filter(|f| !f.is_empty())
            .collect();
    }
    vec![]
}

/// Features the app can't do without. eframe and winit are built without their defaults, so
/// a feature dropped by mistake fails nothing at build time; the user just loses it.
#[test]
fn needed_build_features_are_on() {
    let toml = include_str!("../../Cargo.toml");
    let eframe = dep_features(toml, "[dependencies]", "eframe");
    assert!(
        eframe.iter().any(|f| f == "clipboard"),
        "eframe needs its \"clipboard\" feature: without it copy and paste with other apps do nothing ({eframe:?})"
    );
    let winit = dep_features(toml, "[target.'cfg(target_os = \"linux\")'.dependencies]", "winit");
    for (f, loss) in [
        (
            "wayland-csd-adwaita",
            "the title bar's minimise, maximise and close buttons are blank boxes on GNOME/Wayland",
        ),
        (
            "wayland-dlopen",
            "the Wayland library is linked in, so the app fails to start on a Linux without it",
        ),
    ] {
        assert!(
            winit.iter().any(|x| x == f),
            "winit (Linux) needs its \"{f}\" feature: without it {loss} ({winit:?})"
        );
    }
}

/// How a text box gets the keyboard in [`every_text_box_takes_typing_and_paste`].
enum Focus {
    /// The app focuses it itself (a flag set by the case, or a dialog that focuses its box).
    ByApp,
    /// This widget id.
    Id(egui::Id),
    /// A click this far below the text shown as its label.
    BelowLabel(&'static str, f32),
}

struct TypeCase {
    name: &'static str,
    setup: Setup,
    focus: Focus,
    /// What the box holds now.
    read: Reader,
}

fn every_text_box() -> Vec<TypeCase> {
    use crate::state::{ReqSection, Screen, SignMode};
    let tab = |st: &mut State| st.active.and_then(|k| st.tab(k)).map(|t| t.draft.clone()).unwrap_or_default();
    let section = |s: ReqSection| {
        Box::new(move |st: &mut State| {
            if let Some(t) = st.active.and_then(|k| st.tab_mut(k)) {
                t.section = s;
            }
        }) as Setup
    };
    vec![
        TypeCase {
            name: "URL bar",
            setup: Box::new(|st| st.focus_url = true),
            focus: Focus::ByApp,
            read: Box::new(move |st, _| tab(st).url),
        },
        TypeCase {
            name: "Params key",
            setup: section(ReqSection::Params),
            focus: Focus::Id(egui::Id::NULL),
            read: Box::new(move |st, _| tab(st).params.first().map(|r| r.key.clone()).unwrap_or_default()),
        },
        TypeCase {
            name: "Headers value",
            setup: section(ReqSection::Headers),
            focus: Focus::Id(egui::Id::NULL),
            read: Box::new(move |st, _| tab(st).headers.first().map(|r| r.value.clone()).unwrap_or_default()),
        },
        TypeCase {
            name: "Body (raw)",
            setup: Box::new(|st| {
                if let Some(t) = st.active.and_then(|k| st.tab_mut(k)) {
                    t.section = ReqSection::Body;
                    t.draft.body = apiferry_core::Body::Raw {
                        text: String::new(),
                        lang: "json".into(),
                    };
                }
            }),
            focus: Focus::Id(egui::Id::NULL),
            read: Box::new(move |st, _| match tab(st).body {
                apiferry_core::Body::Raw { text, .. } => text,
                _ => String::new(),
            }),
        },
        TypeCase {
            name: "header search",
            setup: Box::new(|st| st.focus_search = true),
            focus: Focus::ByApp,
            read: Box::new(|_, ctx| {
                ctx.data(|d| d.get_temp::<String>(egui::Id::unique("header-search")))
                    .unwrap_or_default()
            }),
        },
        TypeCase {
            name: "rename dialog",
            setup: Box::new(|st| {
                st.modal = Some(Modal::Rename {
                    kind: "item",
                    id: "r".into(),
                    name: String::new(),
                })
            }),
            focus: Focus::ByApp,
            read: Box::new(|st, _| match &st.modal {
                Some(Modal::Rename { name, .. }) => name.clone(),
                _ => String::new(),
            }),
        },
        TypeCase {
            name: "new collection dialog",
            setup: Box::new(|st| st.modal = Some(Modal::NewCollection { name: String::new() })),
            focus: Focus::ByApp,
            read: Box::new(|st, _| match &st.modal {
                Some(Modal::NewCollection { name }) => name.clone(),
                _ => String::new(),
            }),
        },
        TypeCase {
            name: "sign-in server address",
            setup: Box::new(|st| st.screen = Screen::SignIn),
            focus: Focus::BelowLabel("Server address", 22.0),
            read: Box::new(|st, _| st.signin.url.clone()),
        },
        TypeCase {
            name: "sign-in email",
            setup: Box::new(|st| {
                st.screen = Screen::SignIn;
                st.signin.mode = Some(SignMode::Login);
            }),
            focus: Focus::BelowLabel("Email", 22.0),
            read: Box::new(|st, _| st.signin.email.clone()),
        },
        TypeCase {
            name: "sign-in password (shown)",
            setup: Box::new(|st| {
                st.screen = Screen::SignIn;
                st.signin.mode = Some(SignMode::Login);
                st.signin.show_password = true;
            }),
            focus: Focus::BelowLabel("Password", 22.0),
            read: Box::new(|st, _| st.signin.password.clone()),
        },
    ]
}

fn click(at: egui::Pos2) -> Vec<egui::Event> {
    let button = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    vec![egui::Event::PointerMoved(at), button(true), button(false)]
}

/// Every kind of text box takes typed text, a paste, select-all, copy and cut through the
/// whole app (its keyboard shortcuts included), on the main screen, in dialogs and on sign-in.
#[test]
fn every_text_box_takes_typing_and_paste() {
    let mut bad = vec![];
    for case in every_text_box() {
        let mut st = state();
        st.screen = crate::state::Screen::Main;
        st.open_item("r", false);
        if let Some(t) = st.active.and_then(|k| st.tab_mut(k)) {
            t.draft.url.clear();
            t.draft.params.clear();
        }
        (case.setup)(&mut st);
        let k = st.active.unwrap_or_default();
        let focus_id = match case.name {
            "Params key" => Some(egui::Id::unique(("params", k)).with(0usize).with("k")),
            "Headers value" => Some(egui::Id::unique(("headers", k)).with(0usize).with("v")),
            "Body (raw)" => Some(egui::Id::unique(("raw", k)).with("text")),
            _ => match case.focus {
                Focus::Id(id) => Some(id),
                _ => None,
            },
        };
        let mut app = crate::app::App::for_test(st);
        let ctx = Context::default();
        crate::theme::apply(&ctx, crate::theme::ThemeKind::Dark);
        let copied = std::cell::RefCell::new(Vec::<String>::new());
        let run = |app: &mut crate::app::App, events: Vec<egui::Event>| {
            let mut input = screen(1280.0, 800.0);
            input.events = events;
            let out = ctx.run_ui(input, |ui| app.frame(ui));
            for c in &out.platform_output.commands {
                if let egui::OutputCommand::CopyText(t) = c {
                    copied.borrow_mut().push(t.clone());
                }
            }
            let shapes = flat_shapes(&out);
            out.drop_without_applying_deltas();
            shapes
        };
        let shapes = run(&mut app, vec![]);
        run(&mut app, vec![]);
        if let Some(id) = focus_id {
            ctx.memory_mut(|m| m.request_focus(id));
        }
        if let Focus::BelowLabel(label, dy) = case.focus {
            let at = shapes.iter().find_map(|s| match s {
                egui::Shape::Text(t) if t.galley.job.text == label => Some(t.pos + egui::vec2(10.0, dy)),
                _ => None,
            });
            let Some(at) = at else {
                bad.push(format!("{}: its label isn't drawn", case.name));
                continue;
            };
            run(&mut app, click(at));
        }
        run(&mut app, vec![]);
        let Some(focused) = ctx.memory(|m| m.focused()) else {
            bad.push(format!("{}: never got the keyboard", case.name));
            continue;
        };
        let cmd = egui::Modifiers::COMMAND;
        run(&mut app, vec![egui::Event::Text("ab".into())]);
        run(&mut app, vec![egui::Event::Paste("cd".into())]);
        let value = (case.read)(app_state(&mut app), &ctx);
        if value != "abcd" {
            bad.push(format!("{}: typing \"ab\" and pasting \"cd\" gave {value:?}", case.name));
            continue;
        }
        run(&mut app, vec![key(egui::Key::A, cmd), egui::Event::Copy]);
        if !copied.borrow().iter().any(|c| c == "abcd") {
            bad.push(format!("{}: Ctrl+A, Ctrl+C copied {:?}", case.name, copied.borrow()));
        }
        run(&mut app, vec![key(egui::Key::A, cmd), egui::Event::Cut]);
        let value = (case.read)(app_state(&mut app), &ctx);
        if !value.is_empty() {
            bad.push(format!("{}: Ctrl+A, Ctrl+X left {value:?}", case.name));
        }
        if ctx.memory(|m| m.focused()) != Some(focused) {
            bad.push(format!("{}: lost the keyboard while editing", case.name));
        }
    }
    assert!(bad.is_empty(), "text boxes that don't take input:\n{}", bad.join("\n"));
}

fn app_state(app: &mut crate::app::App) -> &mut State {
    app.state()
}

/// Esc closes every dialog (the keyboard user's way out), even one with a text box in focus.
#[test]
fn esc_closes_every_dialog() {
    let mut bad = vec![];
    for case in every_dialog() {
        let mut st = state();
        let ctx = Context::default();
        crate::theme::apply(&ctx, crate::theme::ThemeKind::Dark);
        ctx.run_ui(screen(1280.0, 800.0), |_| {}).drop_without_applying_deltas();
        (case.open)(&mut st, &ctx);
        let mut drawn = false;
        for f in 0..5 {
            let mut input = screen(1280.0, 800.0);
            if f == 3 {
                input.events = vec![key(egui::Key::Escape, egui::Modifiers::NONE)];
            }
            ctx.run_ui(input, |ui| (case.draw)(&ui.ctx().clone(), &mut st))
                .drop_without_applying_deltas();
            if f == 2 {
                drawn = ctx.memory(|m| m.area_rect(case.area)).is_some();
            }
        }
        let open = st.modal.is_some() || st.team.dialog.is_some() || st.team.ask.is_some() || ui::filepick::is_open(&ctx);
        if !drawn {
            bad.push(format!("{}: not drawn", case.name));
        } else if open {
            bad.push(format!("{}: still open after Esc", case.name));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// A greyed-out main button (Import with nothing to import, Run with nothing chosen) looks
/// greyed out and does nothing when clicked.
#[test]
fn a_disabled_accent_button_looks_and_acts_disabled() {
    let ctx = Context::default();
    crate::theme::apply(&ctx, crate::theme::ThemeKind::Dark);
    let mut alpha = [0u8; 2];
    let mut clicked = [false; 2];
    for (n, on) in [true, false].into_iter().enumerate() {
        for f in 0..3 {
            let mut input = screen(400.0, 200.0);
            if f == 1 {
                input.events = click(egui::pos2(60.0, 20.0));
            }
            let out = ctx.run_ui(input, |ui| {
                let r = ui.add_enabled_ui(on, |ui| ui::accent_button(ui, "Import", 90.0)).inner;
                clicked[n] |= r.clicked();
            });
            if f == 2 {
                alpha[n] = flat_shapes(&out)
                    .iter()
                    .find_map(|s| match s {
                        egui::Shape::Rect(r) if r.fill != egui::Color32::TRANSPARENT && r.rect.width() > 80.0 => Some(r.fill.a()),
                        _ => None,
                    })
                    .unwrap_or(0);
            }
            out.drop_without_applying_deltas();
        }
    }
    assert!(clicked[0] && !clicked[1], "clicks: enabled {}, disabled {}", clicked[0], clicked[1]);
    assert!(
        alpha[1] < alpha[0],
        "the disabled button is drawn as solid as the enabled one: {alpha:?}"
    );
}

/// Every popup a click opens on the main screen (the workspace and account menus, the method
/// and environment pickers, right-click menus on the sidebar and tabs) fits its items, settles
/// at once, stays put and is on the screen.
#[test]
fn every_popup_fits_its_items() {
    let secondary = |at: egui::Pos2| {
        let b = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        vec![egui::Event::PointerMoved(at), b(true), b(false)]
    };
    // (what to click, right click, widest the popup may be)
    let targets: [(&str, bool, f32); 7] = [
        ("Payments    ", false, 330.0),
        ("AL", false, 300.0),
        ("GET", false, 220.0),
        ("No environment", false, 300.0),
        ("Pets", true, 300.0),
        ("List pets", true, 300.0),
        ("Collections", false, 300.0),
    ];
    let mut bad = vec![];
    for (w, h) in [(1280.0, 800.0), (900.0, 560.0)] {
        for (label, right, cap_w) in targets {
            let mut st = state();
            st.screen = crate::state::Screen::Main;
            st.me = Some(me());
            st.open_item("r", false);
            let mut app = crate::app::App::for_test(st);
            let ctx = Context::default();
            crate::theme::apply(&ctx, crate::theme::ThemeKind::Dark);
            let frame = |app: &mut crate::app::App, events: Vec<egui::Event>| {
                let mut input = screen(w, h);
                input.events = events;
                let out = ctx.run_ui(input, |ui| app.frame(ui));
                let s = flat_shapes(&out);
                out.drop_without_applying_deltas();
                s
            };
            frame(&mut app, vec![]);
            let shapes = frame(&mut app, vec![]);
            // right clicks go to the sidebar (the leftmost match); the others to the last match
            // (the sidebar's "Collections" title, not the rail's)
            let mut hits = shapes.iter().filter_map(|s| match s {
                egui::Shape::Text(t) if t.galley.job.text == label => Some(t.pos + egui::vec2(4.0, t.galley.size().y / 2.0)),
                _ => None,
            });
            let hit = if right {
                hits.min_by(|a, b| a.x.total_cmp(&b.x))
            } else {
                hits.next_back()
            };
            let Some(at) = hit else {
                bad.push(format!("{w}x{h} {label:?}: not on the screen"));
                continue;
            };
            let before: Vec<egui::LayerId> = ctx.memory(|m| m.layer_ids().filter(|l| l.order == egui::Order::Foreground).collect());
            if right {
                // pressed and released in two frames, like a hand does
                let ev = secondary(at);
                frame(&mut app, ev[..2].to_vec());
                frame(&mut app, ev[2..].to_vec());
            } else {
                frame(&mut app, click(at));
            }
            let mut sizes = vec![];
            for _ in 0..8 {
                frame(&mut app, vec![egui::Event::PointerMoved(egui::pos2(w - 2.0, h - 2.0))]);
                let popup = ctx.memory(|m| {
                    m.layer_ids()
                        .filter(|l| l.order == egui::Order::Foreground && !before.contains(l))
                        .filter_map(|l| m.area_rect(l.id))
                        .find(|r| r.is_positive())
                });
                sizes.push(popup);
            }
            let Some(Some(last)) = sizes.last().copied() else {
                if label != "Collections" {
                    bad.push(format!("{w}x{h} {label:?}: no popup opened"));
                }
                continue;
            };
            if sizes[3..].iter().any(|r| r.is_none_or(|r| (r.size() - last.size()).length() > 0.5)) {
                bad.push(format!("{w}x{h} {label:?}: the popup keeps changing: {sizes:?}"));
            }
            let scr = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h));
            if !scr.expand(0.5).contains_rect(last) {
                bad.push(format!("{w}x{h} {label:?}: the popup is off the screen: {last:?}"));
            }
            if last.width() > cap_w {
                bad.push(format!(
                    "{w}x{h} {label:?}: the popup is {:.0} px wide, more than {cap_w}",
                    last.width()
                ));
            }
            if last.height() > h {
                bad.push(format!("{w}x{h} {label:?}: the popup is {:.0} px tall", last.height()));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Every password or secret box has Show / Hide, so the user can check what they typed or
/// pasted: request auth (Basic password), the proxy password in Settings, and the account
/// dialog's passwords.
#[test]
fn every_secret_box_can_be_shown() {
    use crate::state::ReqSection;
    let cases: Vec<(&str, Setup)> = vec![
        (
            "Basic auth password",
            Box::new(|st| {
                if let Some(t) = st.active.and_then(|k| st.tab_mut(k)) {
                    t.section = ReqSection::Auth;
                    t.draft.auth = Auth::Basic {
                        username: "ada".into(),
                        password: "hunter22".into(),
                    };
                }
            }),
        ),
        (
            "proxy password",
            Box::new(|st| {
                st.settings.prefs.proxy = crate::prefs::ProxyMode::Custom;
                st.settings.prefs.proxy_pass = "hunter22".into();
                st.extras.settings_page = ui::settings::Page::Proxy;
                st.modal = Some(Modal::Settings);
            }),
        ),
        (
            "account password (temporary, must change)",
            Box::new(|st| {
                let mut me = me();
                me.must_change = true;
                st.me = Some(me);
                st.team.dialog = Some(crate::team::Dialog::Account(crate::team::AccountDlg {
                    current: "hunter22".into(),
                    ..Default::default()
                }));
            }),
        ),
    ];
    let mut bad = vec![];
    for (name, setup) in cases {
        let mut st = state();
        st.screen = crate::state::Screen::Main;
        st.open_item("r", false);
        setup(&mut st);
        let mut app = crate::app::App::for_test(st);
        let ctx = Context::default();
        crate::theme::apply(&ctx, crate::theme::ThemeKind::Dark);
        let frame = |app: &mut crate::app::App, events: Vec<egui::Event>| {
            let mut input = screen(1280.0, 800.0);
            input.events = events;
            let out = ctx.run_ui(input, |ui| app.frame(ui));
            let s = flat_shapes(&out);
            out.drop_without_applying_deltas();
            s
        };
        frame(&mut app, vec![]);
        let shapes = frame(&mut app, vec![]);
        let shows = |shapes: &[egui::Shape], t: &str| {
            shapes.iter().find_map(|s| match s {
                egui::Shape::Text(x) if x.galley.job.text == t => Some(x.pos + egui::vec2(4.0, 6.0)),
                _ => None,
            })
        };
        if shows(&shapes, "hunter22").is_some() {
            bad.push(format!("{name}: shown before Show was clicked"));
            continue;
        }
        let Some(at) = shows(&shapes, "Show") else {
            bad.push(format!("{name}: no Show button"));
            continue;
        };
        frame(&mut app, click(at));
        frame(&mut app, vec![]);
        let shapes = frame(&mut app, vec![]);
        if shows(&shapes, "hunter22").is_none() || shows(&shapes, "Hide").is_none() {
            bad.push(format!("{name}: Show didn't show it"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The Settings page list: each name starts right of its icon, not under it.
#[test]
fn settings_page_names_clear_their_icons() {
    let mut st = state();
    st.modal = Some(Modal::Settings);
    let ctx = Context::default();
    crate::theme::apply(&ctx, crate::theme::ThemeKind::Dark);
    let mut shapes = vec![];
    for _ in 0..3 {
        let out = ctx.run_ui(screen(1280.0, 800.0), |ui| ui::modals::show(&ui.ctx().clone(), &mut st, None, None));
        shapes = flat_shapes(&out);
        out.drop_without_applying_deltas();
    }
    let x_of = |s: &str| {
        shapes.iter().find_map(|sh| match sh {
            egui::Shape::Text(t) if t.galley.job.text == s => Some(t.pos.x),
            _ => None,
        })
    };
    let title = x_of("Settings").expect("the title is drawn");
    for name in ["General", "Themes", "Shortcuts", "Data", "Certificates", "Proxy", "About"] {
        let x = x_of(name).unwrap_or_else(|| panic!("{name} is drawn"));
        // the icon is 13 px wide, centred 14 px in: the name must start past it
        assert!(x - title >= 24.0, "{name} starts {} px in, under its icon", x - title);
    }
}

/// A long response body fills the response pane down to its bottom edge: no empty strip under
/// the last visible line while there are more lines to scroll to.
#[test]
fn long_response_body_fills_the_pane() {
    let mut st = state();
    st.new_request_tab();
    let rows: Vec<String> = (1..=60)
        .map(|i| format!(r#"{{"id":{i},"machine":{{"id":9,"name":"Office"}},"color_mode":"bw","price":"0.50"}}"#))
        .collect();
    let body = format!(r#"{{"count":60,"results":[{}]}}"#, rows.join(","));
    let r = apiferry_core::SendResponse {
        status: 200,
        status_text: "OK".into(),
        size: body.len() as u64,
        headers: vec![("Content-Type".into(), "application/json".into())],
        body,
        ..Default::default()
    };
    let view = ui::response::BodyView::build(&r);
    let key = st.active.unwrap();
    if let Some(t) = st.tabs.iter_mut().find(|t| t.key == key) {
        t.resp_section = crate::state::RespSection::Body;
        t.response = Some(crate::state::Resp::Done(Box::new(crate::state::Done {
            r,
            view,
            url: String::new(),
        })));
    }
    let ctx = Context::default();
    crate::theme::apply(&ctx, crate::theme::ThemeKind::Dark);
    let pane = egui::Rect::from_min_max(egui::pos2(0.0, 400.0), egui::pos2(1280.0, 800.0));
    let mut out = None;
    for _ in 0..4 {
        let o = ctx.run_ui(screen(1280.0, 800.0), |ui| {
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(pane));
            child.set_clip_rect(pane);
            ui::response::show(&mut child, &mut st, key);
        });
        if let Some(prev) = out.replace(o) {
            prev.drop_without_applying_deltas();
        }
    }
    let out = out.unwrap();
    let lowest = flat_shapes(&out)
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Text(t) if t.visual_bounding_rect().min.y < pane.max.y => Some(t.visual_bounding_rect().max.y),
            _ => None,
        })
        .fold(0.0f32, f32::max);
    out.drop_without_applying_deltas();
    assert!(
        pane.max.y - lowest < 40.0,
        "empty strip of {} px under the body",
        pane.max.y - lowest
    );
}
