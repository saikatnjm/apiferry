//! The App: owns the State, drains the network inbox at the start of each frame, handles the
//! keyboard shortcuts and lays the window out like Postman: header, icon rail and sidebar,
//! tab strip, request and response (below or beside), status bar, dialogs and toasts.
use crate::state::{Modal, Screen, State, TabKind};
use crate::theme::{self, p};
use crate::ui::{self, statusbar::MemProbe};
use eframe::egui::{self, Key, KeyboardShortcut, Modifiers, RichText};
use std::time::Instant;

pub struct App {
    st: State,
    /// When the process started (for "started in 0.10 s").
    start: Instant,
    /// Seconds from start to the first useful frame.
    ready: Option<f32>,
    mem: MemProbe,
    booted: bool,
    /// Windows: offer Start menu and desktop shortcuts when the main screen shows.
    #[cfg(windows)]
    shortcut_offer: bool,
    #[cfg(feature = "shots")]
    shots: Option<crate::shots::Shots>,
    /// Shift+Insert pastes (Linux), as clipboard managers such as SuperV press it.
    #[cfg(all(unix, not(target_os = "macos")))]
    shift_insert: crate::paste::ShiftInsert,
}

/// Length of the startup fade, in seconds.
const FADE: f32 = 0.18;

/// Opacity `t` seconds into the fade (eased). Only the "Starting…" screen uses it, which shows
/// only while the app is waiting anyway and whose spinner redraws every frame already: no extra
/// frames, no delay.
fn fade(t: f32, ctx: &egui::Context) -> f32 {
    let x = (t / FADE).clamp(0.0, 1.0);
    if x < 1.0 {
        ctx.request_repaint();
    }
    1.0 - (1.0 - x).powi(3)
}

impl App {
    /// Build the app. `files`: collections or environments to open from the command line.
    pub fn new(cc: &eframe::CreationContext<'_>, start: Instant, files: Vec<String>) -> App {
        let net = crate::net::Net::default();
        net.set_ctx(&cc.egui_ctx);
        let st = State::new(net, files);
        theme::apply(&cc.egui_ctx, st.settings.theme);
        theme::add_emoji(&cc.egui_ctx);
        App {
            st,
            start,
            ready: None,
            mem: MemProbe::default(),
            booted: false,
            #[cfg(windows)]
            shortcut_offer: false,
            #[cfg(feature = "shots")]
            shots: crate::shots::Shots::from_env(),
            #[cfg(all(unix, not(target_os = "macos")))]
            shift_insert: Default::default(),
        }
    }

    fn main_layout(&mut self, ui: &mut egui::Ui) {
        let bar = egui::Frame::new().fill(p().panel).inner_margin(egui::Margin::symmetric(8, 0));
        egui::Panel::top("header")
            .exact_size(theme::HEADER_H)
            .frame(bar)
            .show(ui, |ui| ui::header::show(ui, &mut self.st));
        if self.st.notice.is_some() {
            egui::Panel::top("notice")
                .frame(ui::notice::frame())
                .show(ui, |ui| ui::notice::show(ui, &mut self.st));
        }
        let started = self.ready;
        egui::Panel::bottom("status")
            .exact_size(26.0)
            .frame(bar)
            .show(ui, |ui| ui::statusbar::show(ui, &mut self.st, &mut self.mem, started));
        if self.st.console_open {
            let f = egui::Frame::new().fill(p().panel).inner_margin(8);
            egui::Panel::bottom("console")
                .resizable(true)
                .default_size(180.0)
                .frame(f)
                .show(ui, |ui| ui::console::show(ui, &mut self.st));
        }
        egui::Panel::left("rail")
            .exact_size(theme::RAIL_W)
            .frame(egui::Frame::new().fill(p().panel))
            .show(ui, |ui| ui::sidebar::rail(ui, &mut self.st));
        if !self.st.settings.sidebar_hidden {
            let f = egui::Frame::new().fill(p().panel).inner_margin(egui::Margin {
                left: 8,
                right: 8,
                top: 8,
                bottom: 4,
            });
            let r = egui::Panel::left("sidebar")
                .resizable(true)
                .default_size(self.st.settings.sidebar_w)
                .size_range(200.0..=560.0)
                .frame(f)
                .show(ui, |ui| ui::sidebar::panel(ui, &mut self.st));
            let w = r.response.rect.width().round();
            if (w - self.st.settings.sidebar_w).abs() > 2.0 && !ui.ctx().input(|i| i.pointer.any_down()) {
                self.st.settings.sidebar_w = w;
                self.st.settings.save();
            }
        }
        ui::team::right(ui, &mut self.st);
        egui::CentralPanel::no_frame().show(ui, |ui| {
            if ui::chat::center(ui, &mut self.st) {
                return;
            }
            ui.painter().rect_filled(ui.max_rect(), 0.0, p().bg);
            ui::tabs::show(ui, &mut self.st);
            let rect = ui.available_rect_before_wrap();
            ui.painter().rect_filled(rect, 0.0, p().surface);
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(egui::vec2(16.0, 10.0))));
            self.workbench(&mut inner);
        });
    }

    fn workbench(&mut self, ui: &mut egui::Ui) {
        let Some(key) = self.st.active else {
            ui.add_space(60.0);
            if ui::empty_state(
                ui,
                "send",
                "Send your first request",
                "Open a request from the sidebar, or start a new one. Ctrl+T opens a new tab.",
                Some("New Request"),
            ) {
                self.st.new_request_tab();
            }
            return;
        };
        match self.st.tab(key).map(|t| t.kind.clone()) {
            Some(TabKind::Request) if ui::proto::owns(&self.st, key) => ui::proto::show(ui, &mut self.st, key),
            Some(TabKind::Request) => self.split(ui, key),
            Some(TabKind::Runner) => ui::runner::show(ui, &mut self.st, key),
            Some(TabKind::Globals) => {
                egui::ScrollArea::vertical()
                    .id_salt(("globals", key))
                    .auto_shrink(false)
                    .show(ui, |ui| ui::envtab::globals(ui, &mut self.st, key));
            }
            Some(TabKind::Overview(_)) => ui::collection::show(ui, &mut self.st, key),
            Some(TabKind::Environment(_)) => {
                egui::ScrollArea::vertical()
                    .id_salt(("envtab", key))
                    .auto_shrink(false)
                    .show(ui, |ui| ui::envtab::show(ui, &mut self.st, key));
            }
            None => self.st.active = None,
        }
    }

    /// Request and response, below or beside each other, with a draggable divider.
    fn split(&mut self, ui: &mut egui::Ui, key: u64) {
        let rect = ui.max_rect();
        let beside = self.st.settings.two_pane;
        let total = if beside { rect.width() } else { rect.height() };
        let first = (total * self.st.settings.split.clamp(0.2, 0.8)).round();
        let (a, handle, b) = if beside {
            let a = egui::Rect::from_min_max(rect.min, egui::pos2(rect.min.x + first - 6.0, rect.max.y));
            let h = egui::Rect::from_min_max(
                egui::pos2(rect.min.x + first - 6.0, rect.min.y),
                egui::pos2(rect.min.x + first + 6.0, rect.max.y),
            );
            let b = egui::Rect::from_min_max(egui::pos2(rect.min.x + first + 6.0, rect.min.y), rect.max);
            (a, h, b)
        } else {
            let a = egui::Rect::from_min_max(rect.min, egui::pos2(rect.max.x, rect.min.y + first - 6.0));
            let h = egui::Rect::from_min_max(
                egui::pos2(rect.min.x, rect.min.y + first - 6.0),
                egui::pos2(rect.max.x, rect.min.y + first + 6.0),
            );
            let b = egui::Rect::from_min_max(egui::pos2(rect.min.x, rect.min.y + first + 6.0), rect.max);
            (a, h, b)
        };
        let mut top = ui.new_child(egui::UiBuilder::new().max_rect(a).id_salt(("req", key)));
        top.set_clip_rect(a.expand(2.0));
        ui::request::show(&mut top, &mut self.st, key);
        let drag = ui.interact(handle, egui::Id::unique("split-handle"), egui::Sense::drag());
        let line = if drag.hovered() || drag.dragged() { p().accent } else { p().border };
        if beside {
            ui.painter()
                .vline(handle.center().x, handle.y_range(), egui::Stroke::new(1.0, line));
        } else {
            ui.painter()
                .hline(handle.x_range(), handle.center().y, egui::Stroke::new(1.0, line));
        }
        let drag = drag.on_hover_cursor(if beside {
            egui::CursorIcon::ResizeHorizontal
        } else {
            egui::CursorIcon::ResizeVertical
        });
        if drag.dragged() {
            let d = if beside { drag.drag_delta().x } else { drag.drag_delta().y };
            self.st.settings.split = ((first + d) / total).clamp(0.2, 0.8);
        }
        if drag.drag_stopped() {
            self.st.settings.save();
        }
        let mut bottom = ui.new_child(egui::UiBuilder::new().max_rect(b).id_salt(("resp", key)));
        bottom.set_clip_rect(b);
        ui::response::show(&mut bottom, &mut self.st, key);
    }

    fn toasts(&mut self, ctx: &egui::Context) {
        let pending: Vec<String> = ctx
            .data_mut(|d| d.remove_temp::<Vec<String>>(egui::Id::unique("pending-toasts")))
            .unwrap_or_default();
        for t in pending {
            self.st.toast(t);
        }
        let now = Instant::now();
        self.st.toasts.retain(|t| t.until > now);
        let Some(next) = self.st.toasts.iter().map(|t| t.until).min() else {
            return;
        };
        ctx.request_repaint_after(next - now);
        egui::Area::new(egui::Id::unique("toasts"))
            .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -40.0))
            .order(egui::Order::Tooltip)
            .interactable(false)
            .show(ctx, |ui| {
                for t in &self.st.toasts {
                    let color = if t.err { p().err } else { p().accent };
                    egui::Frame::new()
                        .fill(p().raised)
                        .stroke(egui::Stroke::new(1.0, theme::alpha(color, 0.6)))
                        .corner_radius(8)
                        .inner_margin(egui::Margin::symmetric(14, 8))
                        .show(ui, |ui| {
                            ui.label(RichText::new(&t.text).color(p().text));
                        });
                    ui.add_space(6.0);
                }
            });
    }
}

impl App {
    /// The app around a ready state, without a window (for the headless tests).
    #[cfg(test)]
    pub(crate) fn for_test(st: State) -> App {
        App {
            st,
            start: Instant::now(),
            ready: None,
            mem: MemProbe::default(),
            booted: true,
            #[cfg(windows)]
            shortcut_offer: false,
            #[cfg(feature = "shots")]
            shots: None,
            #[cfg(all(unix, not(target_os = "macos")))]
            shift_insert: Default::default(),
        }
    }

    #[cfg(test)]
    pub(crate) fn state(&mut self) -> &mut State {
        &mut self.st
    }

    /// One frame of the whole window.
    pub(crate) fn frame(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if !self.booted {
            self.booted = true;
            self.st.boot();
            #[cfg(windows)]
            {
                crate::winlink::unblock_self();
                self.shortcut_offer = crate::winlink::should_ask();
            }
        }
        if let Some(url) = self.st.open_url.take() {
            ctx.open_url(egui::OpenUrl::new_tab(url));
        }
        // Windows, first run: offer shortcuts once the main screen is up (signing in resets dialogs)
        #[cfg(windows)]
        if self.shortcut_offer && self.st.screen == Screen::Main && self.st.team.ask.is_none() {
            self.shortcut_offer = false;
            {
                self.st.team.offer(
                    "Add Apiferry to the Start menu and desktop?",
                    "Then you can open it like any other app, with its icon.",
                    "Add shortcuts",
                    crate::team::Then::Shortcuts,
                );
            }
        }
        for job in self.st.net.drain() {
            job(&mut self.st);
        }
        self.st.proto.retain_open(&self.st.tabs); // closed tabs close their connections
        self.st.bench_step();
        let screen = self.st.screen.clone();
        match screen {
            Screen::Starting(msg) => {
                egui::CentralPanel::default_margins()
                    .frame(egui::Frame::new().fill(p().bg))
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.add_space(ui.available_height() * 0.4);
                            // the mark fades in while loading (it never makes anyone wait)
                            let t = fade(self.start.elapsed().as_secs_f32(), &ctx);
                            let (r, _) = ui.allocate_exact_size(egui::vec2(40.0, 40.0), egui::Sense::hover());
                            ui.scope(|ui| {
                                ui.set_opacity(t);
                                ui::paint_gradient(ui.painter(), r, egui::CornerRadius::same(10), false);
                                ui::icon_at(ui, "ws", r.shrink(8.0), p().on_accent);
                            });
                            ui.add_space(14.0);
                            ui.add(egui::Spinner::new().size(18.0).color(p().accent));
                            ui.add_space(8.0);
                            ui.label(RichText::new(format!("{msg}…")).color(p().text_weak));
                        });
                    });
            }
            Screen::SignIn => {
                egui::CentralPanel::default_margins()
                    .frame(egui::Frame::new().fill(p().bg))
                    .show(ui, |ui| ui::signin::show(ui, &mut self.st));
                self.ready.get_or_insert(self.start.elapsed().as_secs_f32());
            }
            Screen::Main => {
                if self.st.modal.is_none() && self.st.team.dialog.is_none() && !ui::filepick::is_open(&ctx) {
                    shortcuts(&ctx, &mut self.st);
                }
                self.main_layout(ui);
                crate::notify::tick(&ctx, &self.st);
                self.ready.get_or_insert(self.start.elapsed().as_secs_f32());
                let mem = self.mem.mb();
                ui::modals::show(&ctx, &mut self.st, mem, self.ready);
                crate::extras::tidy(&ctx, &mut self.st);
                ui::team::dialogs(&ctx, &mut self.st);
                ui::vault::show(&ctx, &mut self.st);
                ui::trash::show(&ctx, &mut self.st);
                ui::filepick::show(&ctx, &mut self.st);
                ui::find_replace::show(&ctx, &mut self.st);
                // one more frame a few seconds after the last input, never a loop
                if let Some(wait) = self.st.autosave_tabs() {
                    ctx.request_repaint_after(wait);
                }
                if let Some(wait) = crate::gitbackup::tick(&mut self.st) {
                    ctx.request_repaint_after(wait);
                }
                if let Some(wait) = crate::team::tick_tokens(&mut self.st) {
                    ctx.request_repaint_after(wait);
                }
            }
        }
        self.toasts(&ctx);
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        #[cfg(all(unix, not(target_os = "macos")))]
        self.shift_insert.attach(_frame);
        #[cfg(windows)]
        crate::notify::attach(_frame);
        #[cfg(feature = "shots")]
        if let Some(s) = self.shots.as_mut() {
            s.step(ui.ctx(), &mut self.st);
        }
        theme::sync(ui.ctx(), self.st.settings.theme);
        self.frame(ui);
        hand_over_clickable(ui.ctx());
        open_links(ui.ctx());
    }

    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        #[cfg(not(any(all(unix, not(target_os = "macos")), feature = "shots")))]
        let _ = raw; // nothing to change on Windows and macOS
        #[cfg(all(unix, not(target_os = "macos")))]
        self.shift_insert.input(raw);
        #[cfg(feature = "shots")]
        if let Some(s) = self.shots.as_mut() {
            s.input(raw);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.st.persist_tabs();
        self.st.save_history();
        self.st.net.stop_live();
        crate::local::remove_scratch();
    }
}

/// Links (hyperlinks, `open_url`) open in the system browser. eframe's own opener sits behind its
/// `links` feature, which pulls in the `webbrowser` crate; the app already has a small opener, so
/// it handles them here and that feature stays off. Without this, every link did nothing.
fn open_links(ctx: &egui::Context) {
    let urls: Vec<String> = ctx.output_mut(|o| {
        let mut urls = Vec::new();
        o.commands.retain(|c| match c {
            egui::OutputCommand::OpenUrl(u) => {
                urls.push(u.url.clone());
                false
            }
            _ => true,
        });
        urls
    });
    for url in urls {
        crate::oauth::open_in_browser(&url);
    }
}

/// The pointer says what a click will do: a hand over anything clickable (buttons, links, rows,
/// tabs, tiles). Text boxes (the I-beam), dividers (resize arrows) and drags set their own, and
/// are left alone; so is the dimmed backdrop behind a dialog, which only closes it.
fn hand_over_clickable(ctx: &egui::Context) {
    if ctx.output(|o| o.cursor_icon) != egui::CursorIcon::Default {
        return;
    }
    let screen = ctx.content_rect();
    let hovered: Vec<egui::Id> = ctx.interaction_snapshot(|s| s.hovered.iter().copied().collect());
    let clickable = hovered.into_iter().any(|id| {
        ctx.read_response(id).is_some_and(|r| {
            r.enabled() && r.sense.senses_click() && r.rect.width() < screen.width() * 0.9 && r.rect.height() < screen.height() * 0.7
        })
    });
    if clickable {
        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    }
}

/// The keyboard shortcuts of the main screen. They run before anything is drawn, so they win
/// over the text boxes (as in Postman), except Ctrl+Enter in a box that posts with it itself.
pub(crate) fn shortcuts(ctx: &egui::Context, st: &mut State) {
    let cmd = Modifiers::COMMAND;
    let hit = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(m, k)));
    let active = st.active;
    if !ui::cmd_enter_is_taken(ctx) && hit(cmd, Key::Enter) {
        if let Some(k) = active {
            st.send(k, false);
        }
    }
    if hit(cmd | Modifiers::SHIFT, Key::S) {
        if let Some(k) = active {
            st.ask_save_as(k);
        }
    }
    if hit(cmd, Key::S) {
        if let Some(k) = active {
            st.save(k, false);
        }
    }
    if hit(cmd, Key::T) {
        st.new_request_tab();
    }
    if hit(cmd, Key::W) {
        if let Some(k) = active {
            st.close_tab(k);
        }
    }
    if hit(cmd | Modifiers::SHIFT, Key::Tab) {
        st.cycle_tab(-1);
    }
    if hit(cmd, Key::Tab) {
        st.cycle_tab(1);
    }
    if hit(cmd, Key::K) {
        st.focus_search = true;
    }
    if hit(cmd, Key::L) {
        st.focus_url = true;
    }
    if hit(cmd, Key::Backslash) {
        st.settings.sidebar_hidden = !st.settings.sidebar_hidden;
        st.settings.save();
    }
    if hit(cmd | Modifiers::ALT, Key::C) {
        st.console_open = !st.console_open;
    }
    if hit(cmd | Modifiers::ALT, Key::V) {
        st.settings.two_pane = !st.settings.two_pane;
        st.settings.save();
    }
    if hit(cmd, Key::Comma) {
        st.modal = Some(Modal::Settings);
    }
    if hit(cmd, Key::O) {
        ui::import::open(st);
    }
    if hit(Modifiers::NONE, Key::F5) {
        st.refresh();
    }
}

#[cfg(test)]
mod cursor_tests {
    use eframe::egui::{self, CursorIcon, Pos2, RawInput, Rect};

    /// The cursor the app asks for with the pointer at `at`, over a button, a text box, a row
    /// that reacts to clicks and plain text (a few frames, as hovering is known a frame late).
    fn cursor_at(at: Pos2) -> CursorIcon {
        let ctx = egui::Context::default();
        let mut text = String::from("abc");
        let mut last = CursorIcon::Default;
        for _ in 0..3 {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0))),
                events: vec![egui::Event::PointerMoved(at)],
                ..Default::default()
            };
            let out = ctx.run_ui(input, |ui| {
                ui.put(
                    Rect::from_min_size(Pos2::new(10.0, 10.0), egui::vec2(80.0, 24.0)),
                    egui::Button::new("Send"),
                );
                ui.put(
                    Rect::from_min_size(Pos2::new(10.0, 50.0), egui::vec2(200.0, 24.0)),
                    egui::TextEdit::singleline(&mut text),
                );
                ui.allocate_rect(
                    Rect::from_min_size(Pos2::new(10.0, 90.0), egui::vec2(200.0, 30.0)),
                    egui::Sense::click(),
                );
                ui.put(
                    Rect::from_min_size(Pos2::new(10.0, 130.0), egui::vec2(200.0, 20.0)),
                    egui::Label::new("Just text"),
                );
                super::hand_over_clickable(ui.ctx());
            });
            last = out.platform_output.cursor_icon;
            out.drop_without_applying_deltas();
        }
        last
    }

    #[test]
    fn the_pointer_says_what_a_click_does() {
        assert_eq!(cursor_at(Pos2::new(40.0, 20.0)), CursorIcon::PointingHand, "a button");
        assert_eq!(cursor_at(Pos2::new(60.0, 100.0)), CursorIcon::PointingHand, "a clickable row");
        assert_eq!(cursor_at(Pos2::new(60.0, 60.0)), CursorIcon::Text, "a text box");
        // text you can select and copy (as on a web page)
        assert_eq!(cursor_at(Pos2::new(40.0, 140.0)), CursorIcon::Text, "plain text");
        assert_eq!(cursor_at(Pos2::new(600.0, 500.0)), CursorIcon::Default, "empty space");
    }
}
