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
    let dir = std::env::temp_dir().join(format!("apiferry-native-headless-{}", std::process::id()));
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
