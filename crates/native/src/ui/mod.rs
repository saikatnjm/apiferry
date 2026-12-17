//! The screens, one file each (ports of the matching crates/web modules), and the small drawing
//! helpers they share: accent buttons, quiet icon buttons, empty states, menus.
pub mod chat;
pub mod collection;
pub mod console;
pub mod cookies;
pub mod envtab;
pub mod filepick;
pub mod find_replace;
pub mod header;
#[cfg(test)]
mod headless;
pub mod htmlview;
pub mod import;
pub mod import_merge;
pub mod markdown;
pub mod modals;
pub mod notice;
pub mod private;
pub mod proto;
pub mod request;
pub mod response;
pub mod rightbar;
pub mod runner;
pub mod settings;
pub mod sidebar;
pub mod signin;
pub mod snippet;
pub mod statusbar;
pub mod tabs;
pub mod team;
pub mod trash;
pub mod vault;

use crate::icons;
use crate::theme::{self, p};
use eframe::egui::{self, Color32, CornerRadius, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};

/// A filled accent button (Send, Create...), with the cyan-to-violet gradient look.
pub fn accent_button(ui: &mut Ui, text: &str, min_w: f32) -> Response {
    let font = theme::body(13.0);
    let galley = ui.fonts_mut(|f| f.layout_no_wrap(text.to_string(), font, p().on_accent));
    let size = Vec2::new((galley.size().x + 28.0).max(min_w), 30.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        paint_gradient(ui.painter(), rect, CornerRadius::same(theme::RADIUS), resp.hovered());
        let pos = rect.center() - galley.size() / 2.0;
        ui.painter().galley(pos, galley, p().on_accent);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A horizontal cyan-to-violet fill (a mesh with four corners), brighter when hovered.
pub fn paint_gradient(painter: &egui::Painter, rect: Rect, radius: CornerRadius, hot: bool) {
    let (a, b) = if hot {
        (
            theme::mix(p().accent, Color32::WHITE, 0.12),
            theme::mix(p().accent2, Color32::WHITE, 0.12),
        )
    } else {
        (p().accent, p().accent2)
    };
    if radius == CornerRadius::ZERO {
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(rect.left_top(), a);
        mesh.colored_vertex(rect.right_top(), b);
        mesh.colored_vertex(rect.right_bottom(), b);
        mesh.colored_vertex(rect.left_bottom(), a);
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        painter.add(mesh);
        return;
    }
    // rounded: a solid blend under a gradient strip inset by the radius
    painter.rect_filled(rect, radius, theme::mix(a, b, 0.5));
    let r = radius.nw as f32;
    let left = Rect::from_min_max(rect.min, egui::pos2(rect.min.x + r, rect.max.y));
    let right = Rect::from_min_max(egui::pos2(rect.max.x - r, rect.min.y), rect.max);
    painter.rect_filled(
        left,
        CornerRadius {
            nw: radius.nw,
            sw: radius.sw,
            ne: 0,
            se: 0,
        },
        a,
    );
    painter.rect_filled(
        right,
        CornerRadius {
            ne: radius.ne,
            se: radius.se,
            nw: 0,
            sw: 0,
        },
        b,
    );
    paint_gradient(
        painter,
        Rect::from_min_max(egui::pos2(rect.min.x + r, rect.min.y), egui::pos2(rect.max.x - r, rect.max.y)),
        CornerRadius::ZERO,
        hot,
    );
}

/// The dropdown half of a split button (Send, Save): a down chevron on `fill`.
pub fn chevron_button(ui: &mut Ui, fill: Color32, color: Color32, radius: CornerRadius, h: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(26.0, h), Sense::click());
    let fill = if resp.hovered() {
        theme::mix(fill, Color32::WHITE, 0.12)
    } else {
        fill
    };
    ui.painter().rect_filled(rect, radius, fill);
    icons::paint(
        ui.painter(),
        "chevron-down",
        Rect::from_center_size(rect.center(), Vec2::splat(12.0)),
        color,
        1.6,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A plain outlined button.
pub fn button(ui: &mut Ui, text: &str) -> Response {
    ui.add(
        egui::Button::new(RichText::new(text).color(p().text))
            .fill(p().raised)
            .stroke(Stroke::new(1.0, p().border))
            .min_size(Vec2::new(0.0, 28.0)),
    )
}

/// A text-only button (links in empty states, quiet actions).
pub fn link(ui: &mut Ui, text: &str) -> Response {
    ui.add(egui::Button::new(RichText::new(text).color(p().accent)).frame(false))
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A quiet icon button with a tooltip.
pub fn icon_button(ui: &mut Ui, name: &str, tip: &str) -> Response {
    icons::icon_button(ui, name, tip, false)
}

/// Draw an icon into a rect.
pub fn icon_at(ui: &Ui, name: &str, rect: Rect, color: Color32) {
    icons::paint(ui.painter(), name, rect, color, 1.4);
}

/// An empty state, as in Postman: an icon, a line of text, a hint and one clear action.
pub fn empty_state(ui: &mut Ui, icon: &str, title: &str, hint: &str, action: Option<&str>) -> bool {
    let mut clicked = false;
    ui.vertical_centered(|ui| {
        ui.add_space(28.0);
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 24.0, p().raised);
        icons::paint(ui.painter(), icon, rect.shrink(10.0), p().text_weak, 1.6);
        ui.add_space(10.0);
        ui.label(RichText::new(title).color(p().text).size(14.0).strong());
        if !hint.is_empty() {
            ui.add_space(2.0);
            ui.label(RichText::new(hint).color(p().text_weak));
        }
        if let Some(a) = action {
            ui.add_space(10.0);
            clicked = button(ui, a).clicked();
        }
    });
    clicked
}

/// A rounded outline around a rect.
pub fn outline(ui: &Ui, rect: Rect, color: Color32) {
    ui.painter()
        .rect_stroke(rect, CornerRadius::same(theme::RADIUS), Stroke::new(1.0, color), StrokeKind::Inside);
}

/// A one-line box for a password, secret or token, hidden as dots, with Show / Hide beside it
/// so the user can check what they typed or pasted. `width` covers the box and the button;
/// `salt` tells it apart from other secret boxes in the same place (its label will do).
pub fn secret_edit(
    ui: &mut Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    value: &mut String,
    width: f32,
    hint: &str,
    font: Option<egui::FontId>,
) -> Response {
    let key = ui.scope_id().with(("show-secret", salt));
    let shown = ui.data(|d| d.get_temp::<bool>(key)).unwrap_or(false);
    ui.horizontal(|ui| {
        let toggle_w = 52.0;
        let mut te = egui::TextEdit::singleline(value)
            .password(!shown)
            .hint_text(hint)
            .desired_width((width - toggle_w - ui.spacing().item_spacing.x).max(60.0));
        if let Some(f) = font {
            te = te.font(f);
        }
        let r = ui.add(te);
        let word = if shown { "Hide" } else { "Show" };
        if ui
            .add_sized([toggle_w, r.rect.height()], egui::Button::new(word))
            .on_hover_text(if shown { "Hide it" } else { "Show what is typed here" })
            .clicked()
        {
            ui.data_mut(|d| d.insert_temp(key, !shown));
        }
        r
    })
    .inner
}

/// A one-line label no wider than `max_w`: a longer text ends in … (the whole text shows on
/// hover), so a long name can't push the buttons after it out of the row.
pub fn label_max(ui: &mut Ui, text: impl Into<egui::WidgetText>, max_w: f32) -> Response {
    ui.scope(|ui| {
        ui.set_max_width(max_w.max(24.0));
        ui.add(egui::Label::new(text).truncate())
    })
    .inner
}

/// At most `n` characters of `s`, ending in … when cut.
pub fn shorten(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        return s.to_string();
    }
    let mut out: String = s.chars().take(n.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// A row with its contents right-aligned (Cancel / OK at the foot of a dialog), one button tall.
/// Not a bare `with_layout(right_to_left)`: in a top-down layout that takes all the height left,
/// so inside a scroll area or a dialog that sizes itself the dialog became as tall as it may be.
pub fn right_row<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let size = Vec2::new(ui.available_width(), ui.spacing().interact_size.y);
    ui.allocate_ui_with_layout(size, egui::Layout::right_to_left(egui::Align::Center), add)
        .inner
}

/// A menu entry with a leading icon. Returns true when clicked (the menu closes itself).
pub fn menu_item(ui: &mut Ui, icon: &str, text: &str) -> bool {
    menu_item_tint(ui, icon, text, p().text_weak)
}

/// [`menu_item`] with the icon in its own colour (the gold star of "Star on GitHub").
pub fn menu_item_tint(ui: &mut Ui, icon: &str, text: &str, tint: Color32) -> bool {
    // As wide as the words need (icon + text + padding), or the widest item so far, so the
    // highlight lines up. Not `available_width()`: in a menu that is the largest width a menu may
    // have, so every item claimed it and menus came out far too wide.
    let text_w = ui.fonts_mut(|f| f.layout_no_wrap(text.to_owned(), theme::body(13.0), Color32::WHITE).size().x);
    let w = (30.0 + text_w + 18.0).max(150.0).max(ui.min_rect().width());
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 26.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), p().border);
    }
    if !icon.is_empty() {
        icons::paint(
            ui.painter(),
            icon,
            Rect::from_center_size(egui::pos2(rect.min.x + 14.0, rect.center().y), Vec2::splat(14.0)),
            tint,
            1.3,
        );
    }
    let danger = text.starts_with("Delete");
    ui.painter().text(
        egui::pos2(rect.min.x + 30.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        text,
        theme::body(13.0),
        if danger { p().err } else { p().text },
    );
    if resp.clicked() {
        ui.close();
        true
    } else {
        false
    }
}

/// A menu item with a short title and quieter detail after it ("A file  up to 10 MB").
pub fn menu_item_detail(ui: &mut Ui, icon: &str, title: &str, detail: &str) -> bool {
    let tw = ui.fonts_mut(|f| f.layout_no_wrap(title.to_owned(), theme::body(13.0), Color32::WHITE).size().x);
    let dw = ui.fonts_mut(|f| f.layout_no_wrap(detail.to_owned(), theme::body(11.5), Color32::WHITE).size().x);
    let w = (30.0 + tw + 10.0 + dw + 18.0).max(150.0).max(ui.min_rect().width());
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 28.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), p().border);
    }
    icons::paint(
        ui.painter(),
        icon,
        Rect::from_center_size(egui::pos2(rect.min.x + 14.0, rect.center().y), Vec2::splat(14.0)),
        p().text_weak,
        1.3,
    );
    let y = rect.center().y;
    ui.painter().text(
        egui::pos2(rect.min.x + 30.0, y),
        egui::Align2::LEFT_CENTER,
        title,
        theme::body(13.0),
        p().text,
    );
    ui.painter().text(
        egui::pos2(rect.min.x + 30.0 + tw + 10.0, y),
        egui::Align2::LEFT_CENTER,
        detail,
        theme::body(11.5),
        p().text_faint,
    );
    if resp.clicked() {
        ui.close();
        true
    } else {
        false
    }
}

/// A small quiet heading between groups in a menu.
pub fn menu_heading(ui: &mut Ui, text: &str) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.label(RichText::new(text).small().color(p().text_faint));
    });
}

/// Call first inside a dialog: it never gets shorter while it stays open (switching to a shorter
/// tab or page used to make it jump). Pair with [`steady_end`]. Starts fresh when reopened.
pub fn steady_begin(ui: &mut Ui, id: egui::Id) {
    let now = ui.ctx().cumulative_pass_nr();
    let (h, last) = ui.ctx().data(|d| d.get_temp::<(f32, u64)>(id)).unwrap_or_default();
    if last + 3 >= now {
        ui.set_min_height(h);
    }
}

/// Call last inside a dialog: remembers its tallest height so far (see [`steady_begin`]).
pub fn steady_end(ui: &Ui, id: egui::Id) {
    let now = ui.ctx().cumulative_pass_nr();
    let h = ui.min_rect().height();
    let (old, last) = ui.ctx().data(|d| d.get_temp::<(f32, u64)>(id)).unwrap_or_default();
    let keep = if last + 3 >= now { old.max(h) } else { h };
    ui.ctx().data_mut(|d| d.insert_temp(id, (keep, now)));
}

/// Bytes in everyday units ("1.2 KB").
pub fn human_size(n: u64) -> String {
    match n {
        0..=999 => format!("{n} B"),
        1000..=999_999 => format!("{:.1} KB", n as f64 / 1000.0),
        _ => format!("{:.1} MB", n as f64 / 1_000_000.0),
    }
}

/// A short, readable time for a past moment (unix ms).
pub fn day_label(at_ms: u64, now_ms: u64) -> String {
    let day = |ms: u64| ms / 86_400_000;
    match day(now_ms).saturating_sub(day(at_ms)) {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        n => format!("{n} days ago"),
    }
}

/// Call after showing a text box that posts with Ctrl+Enter itself (comments, notices): while it
/// has focus, the app's Ctrl+Enter (Send) leaves the key to it.
pub fn owns_cmd_enter(ui: &Ui, id: egui::Id) {
    ui.data_mut(|d| d.insert_temp(cmd_enter_key(), id));
}

/// The focused text box handles Ctrl+Enter itself (see [`owns_cmd_enter`]).
pub fn cmd_enter_is_taken(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<egui::Id>(cmd_enter_key()))
        .is_some_and(|id| ctx.memory(|m| m.has_focus(id)))
}

fn cmd_enter_key() -> egui::Id {
    egui::Id::unique("apiferry-cmd-enter-owner")
}

/// How long a Copy button says "Copied" after the pointer leaves it.
const COPIED_SECS: f64 = 2.5;

/// True while the Copy button `id` says "Copied": from a copy until 2.5 s after the pointer
/// leaves it. One f64 per button, in egui's temp data.
pub fn copied(ui: &Ui, id: egui::Id) -> bool {
    let now = ui.input(|i| i.time);
    let until = ui.ctx().data(|d| d.get_temp::<f64>(id)).unwrap_or(0.0);
    if until > now {
        ui.ctx().request_repaint_after_secs((until - now) as f32);
    }
    until > now
}

/// After drawing a Copy button: every click copies `text` (again), and "Copied" stays while the
/// pointer is on the button. True when it copied.
pub fn copy_clicked(ui: &Ui, id: egui::Id, r: &Response, text: impl FnOnce() -> String) -> bool {
    let click = r.clicked();
    if click {
        ui.ctx().copy_text(text());
    }
    if click || (r.hovered() && copied(ui, id)) {
        let until = ui.input(|i| i.time) + COPIED_SECS;
        ui.ctx().data_mut(|d| d.insert_temp(id, until));
        ui.ctx().request_repaint();
    }
    click
}

/// A copy icon that turns into a green ✓ "Copied" (see [`copied`]). `key` tells buttons apart.
pub fn copy_icon(ui: &mut Ui, key: impl std::hash::Hash + std::fmt::Debug, tip: &str, text: impl FnOnce() -> String) -> bool {
    let id = egui::Id::unique(("copy", key));
    let r = copy_icon_at(ui, id, tip);
    copy_clicked(ui, id, &r, text)
}

/// Just the icon of [`copy_icon`], for when the text is only known after it is drawn: pass the
/// response to [`copy_clicked`] later.
pub fn copy_icon_at(ui: &mut Ui, id: egui::Id, tip: &str) -> Response {
    if copied(ui, id) {
        icons::icon_button_tint(ui, "check", "Copied", false, Some(p().ok))
    } else {
        icons::icon_button(ui, "copy", tip, false)
    }
}

/// A text Copy button that reads "Copied" for a moment (see [`copied`]); `accent` for the
/// filled kind.
pub fn copy_button(
    ui: &mut Ui,
    key: impl std::hash::Hash + std::fmt::Debug,
    label: &str,
    accent: bool,
    text: impl FnOnce() -> String,
) -> bool {
    let id = egui::Id::unique(("copy", key));
    let label = if copied(ui, id) { "Copied" } else { label };
    let r = if accent {
        accent_button(ui, label, 100.0)
    } else {
        button(ui, label)
    };
    copy_clicked(ui, id, &r, text)
}

/// The project's links, star first: GitHub stars help people find Apiferry, coffee is a thank-you.
pub const STAR_URL: &str = "https://github.com/saikatnjm/apiferry";
pub const COFFEE_URL: &str = "https://buymeacoffee.com/njmsaikat";

/// "Star on GitHub · Buy me a coffee" (the star in gold) as links, for the About and Settings rows.
pub fn support_links(ui: &mut Ui) {
    ui.hyperlink_to(RichText::new("Star on GitHub").color(p().warn), STAR_URL);
    ui.label(RichText::new("·").color(p().text_faint));
    ui.hyperlink_to("Buy me a coffee", COFFEE_URL);
}
