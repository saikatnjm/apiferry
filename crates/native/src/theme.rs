//! Look and feel: the palettes (dark is the default, light, and the opt-in "Ferrous"), spacing,
//! radii, text styles and the egui Visuals built from them. Colours are consts, so reading the
//! palette costs nothing: `theme::p()` returns the one in use.
use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Margin, Stroke, TextStyle, Vec2};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeKind {
    #[default]
    Dark,
    Light,
    Ferrous,
    /// Follow the OS light/dark preference.
    System,
}

impl ThemeKind {
    pub fn label(self) -> &'static str {
        match self {
            ThemeKind::Dark => "Dark",
            ThemeKind::Light => "Light",
            ThemeKind::Ferrous => "Ferrous",
            ThemeKind::System => "System",
        }
    }
}

pub struct Palette {
    pub dark: bool,
    /// Window background (behind everything).
    pub bg: Color32,
    /// Panels: sidebar, header, status bar.
    pub panel: Color32,
    /// Editors, inputs, the response body.
    pub surface: Color32,
    /// Hovered rows, menus, popups.
    pub raised: Color32,
    pub border: Color32,
    pub border_strong: Color32,
    pub text: Color32,
    pub text_weak: Color32,
    pub text_faint: Color32,
    /// The two brand accents (a gradient runs from the first to the second).
    pub accent: Color32,
    pub accent2: Color32,
    /// Text on an accent fill.
    pub on_accent: Color32,
    pub selection: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub err: Color32,
    pub get: Color32,
    pub post: Color32,
    pub put: Color32,
    pub patch: Color32,
    pub delete: Color32,
    pub other: Color32,
}

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

pub const DARK: Palette = Palette {
    dark: true,
    bg: rgb(9, 13, 26),
    panel: rgb(13, 19, 36),
    surface: rgb(16, 23, 42),
    raised: rgb(26, 35, 58),
    border: rgb(32, 43, 68),
    border_strong: rgb(52, 66, 96),
    text: rgb(226, 232, 240),
    text_weak: rgb(140, 155, 182),
    text_faint: rgb(92, 106, 134),
    accent: rgb(34, 211, 238),
    accent2: rgb(167, 139, 250),
    on_accent: rgb(6, 16, 30),
    selection: Color32::from_rgba_premultiplied(20, 84, 100, 140),
    ok: rgb(52, 211, 153),
    warn: rgb(250, 204, 21),
    err: rgb(248, 113, 113),
    get: rgb(52, 211, 153),
    post: rgb(250, 204, 21),
    put: rgb(96, 165, 250),
    patch: rgb(167, 139, 250),
    delete: rgb(248, 113, 113),
    other: rgb(125, 211, 252),
};

pub const LIGHT: Palette = Palette {
    dark: false,
    bg: rgb(241, 244, 249),
    panel: rgb(248, 250, 252),
    surface: rgb(255, 255, 255),
    raised: rgb(234, 239, 246),
    border: rgb(222, 228, 237),
    border_strong: rgb(196, 205, 219),
    text: rgb(15, 23, 42),
    text_weak: rgb(82, 96, 120),
    text_faint: rgb(140, 152, 172),
    accent: rgb(8, 145, 178),
    accent2: rgb(124, 58, 237),
    on_accent: rgb(255, 255, 255),
    selection: Color32::from_rgba_premultiplied(100, 200, 225, 110),
    ok: rgb(5, 150, 105),
    warn: rgb(161, 128, 0),
    err: rgb(220, 38, 38),
    get: rgb(5, 150, 105),
    post: rgb(161, 128, 0),
    put: rgb(37, 99, 235),
    patch: rgb(124, 58, 237),
    delete: rgb(220, 38, 38),
    other: rgb(14, 116, 144),
};

/// Deep iron and steel, with an oxide-red accent. Opt-in only.
pub const FERROUS: Palette = Palette {
    dark: true,
    bg: rgb(18, 19, 21),
    panel: rgb(24, 26, 29),
    surface: rgb(29, 31, 35),
    raised: rgb(40, 43, 48),
    border: rgb(48, 51, 57),
    border_strong: rgb(70, 74, 82),
    text: rgb(226, 226, 222),
    text_weak: rgb(160, 160, 154),
    text_faint: rgb(110, 110, 106),
    accent: rgb(196, 92, 80),
    accent2: rgb(143, 163, 184),
    on_accent: rgb(255, 250, 245),
    selection: Color32::from_rgba_premultiplied(110, 50, 44, 140),
    ok: rgb(120, 196, 140),
    warn: rgb(222, 196, 90),
    err: rgb(232, 110, 100),
    get: rgb(120, 196, 140),
    post: rgb(222, 196, 90),
    put: rgb(120, 160, 220),
    patch: rgb(176, 150, 230),
    delete: rgb(232, 110, 100),
    other: rgb(143, 163, 184),
};

static CURRENT: AtomicU8 = AtomicU8::new(0);

/// The palette in use.
pub fn p() -> &'static Palette {
    match CURRENT.load(Ordering::Relaxed) {
        1 => &LIGHT,
        2 => &FERROUS,
        _ => &DARK,
    }
}

// spacing and radii, used everywhere so the app feels consistent
pub const RADIUS: u8 = 6;
pub const RADIUS_SM: u8 = 4;
pub const ROW_H: f32 = 26.0;
pub const HEADER_H: f32 = 44.0;
pub const RAIL_W: f32 = 68.0;

pub fn method_color(m: &str) -> Color32 {
    let p = p();
    match m {
        "GET" => p.get,
        "POST" => p.post,
        "PUT" => p.put,
        "PATCH" => p.patch,
        "DELETE" => p.delete,
        _ => p.other,
    }
}

/// The short label the sidebar shows (Postman's abbreviations).
pub fn method_short(m: &str) -> &str {
    match m {
        "DELETE" => "DEL",
        "OPTIONS" => "OPT",
        "PATCH" => "PATCH",
        "HEAD" => "HEAD",
        other => other,
    }
}

pub fn status_color(code: u16) -> Color32 {
    let p = p();
    match code {
        200..=299 => p.ok,
        300..=399 => p.other,
        400..=499 => p.warn,
        _ => p.err,
    }
}

/// Switch the theme: the palette and the egui style built from it.
/// Emoji (chat): common emoji cut from Noto Emoji (assets/emoji.ttf, 132 KB, OFL: see
/// assets/emoji-OFL.txt), the last fallback of both font families, so text keeps its own font.
pub fn add_emoji(ctx: &egui::Context) {
    use egui::epaint::text::{FontData, FontInsert, FontPriority, InsertFontFamily};
    let data = FontData::from_static(include_bytes!("../assets/emoji.ttf")).tweak(egui::epaint::text::FontTweak {
        scale: 0.81,
        ..Default::default()
    });
    let families = [FontFamily::Proportional, FontFamily::Monospace]
        .into_iter()
        .map(|family| InsertFontFamily {
            family,
            priority: FontPriority::Lowest,
        })
        .collect();
    ctx.add_font(FontInsert::new("NotoEmoji-Regular", data, families));
}

/// Palette index for a choice; System asks the OS (dark when it can't tell).
fn index(ctx: &egui::Context, kind: ThemeKind) -> u8 {
    match kind {
        ThemeKind::Dark => 0,
        ThemeKind::Light => 1,
        ThemeKind::Ferrous => 2,
        ThemeKind::System => u8::from(ctx.system_theme() == Some(egui::Theme::Light)),
    }
}

/// Call every frame: re-applies the theme when System is chosen and the OS flipped, or when the
/// setting changed behind our back. One atomic read when nothing changed.
pub fn sync(ctx: &egui::Context, kind: ThemeKind) {
    if index(ctx, kind) != CURRENT.load(Ordering::Relaxed) {
        apply(ctx, kind);
    }
}

pub fn apply(ctx: &egui::Context, kind: ThemeKind) {
    CURRENT.store(index(ctx, kind), Ordering::Relaxed);
    let p = p();
    // pin egui to our palette's side so an OS change can't swap in its stock style
    ctx.set_theme(if p.dark { egui::Theme::Dark } else { egui::Theme::Light });
    let mut style = (*ctx.global_style()).clone();
    style.text_styles = [
        (TextStyle::Small, FontId::new(11.0, FontFamily::Proportional)),
        (TextStyle::Body, FontId::new(13.0, FontFamily::Proportional)),
        (TextStyle::Button, FontId::new(13.0, FontFamily::Proportional)),
        (TextStyle::Heading, FontId::new(18.0, FontFamily::Proportional)),
        (TextStyle::Monospace, FontId::new(12.5, FontFamily::Monospace)),
    ]
    .into();
    let s = &mut style.spacing;
    s.item_spacing = Vec2::new(8.0, 6.0);
    s.button_padding = Vec2::new(10.0, 4.0);
    s.interact_size = Vec2::new(24.0, 24.0);
    s.menu_margin = Margin::same(6);
    s.window_margin = Margin::same(16);
    s.combo_height = 320.0;
    s.scroll.bar_width = 8.0;
    s.scroll.floating = true;

    let mut v = if p.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.dark_mode = p.dark;
    v.override_text_color = None;
    v.panel_fill = p.panel;
    v.window_fill = p.surface;
    v.window_stroke = Stroke::new(1.0, p.border);
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(8);
    v.faint_bg_color = p.raised;
    v.extreme_bg_color = p.surface;
    v.text_edit_bg_color = Some(p.surface);
    v.code.bg_color = p.surface;
    v.hyperlink_color = p.accent;
    v.warn_fg_color = p.warn;
    v.error_fg_color = p.err;
    // a blinking caret would wake the app twice a second while a field has focus
    v.text_cursor.blink = false;
    v.selection.bg_fill = p.selection;
    v.selection.stroke = Stroke::new(1.0, p.accent);
    v.indent_has_left_vline = false;
    v.collapsing_header_frame = false;
    v.window_shadow = egui::Shadow {
        offset: [0, 8],
        blur: 28,
        spread: 0,
        color: Color32::from_black_alpha(if p.dark { 140 } else { 40 }),
    };
    v.popup_shadow = egui::Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(if p.dark { 120 } else { 30 }),
    };
    let r = CornerRadius::same(RADIUS);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = p.panel;
    w.noninteractive.weak_bg_fill = p.panel;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    w.noninteractive.corner_radius = r;
    w.inactive.bg_fill = p.raised;
    w.inactive.weak_bg_fill = p.raised;
    w.inactive.bg_stroke = Stroke::new(1.0, p.border);
    w.inactive.fg_stroke = Stroke::new(1.0, p.text);
    w.inactive.corner_radius = r;
    w.hovered.bg_fill = p.border;
    w.hovered.weak_bg_fill = p.border;
    w.hovered.bg_stroke = Stroke::new(1.0, p.border_strong);
    w.hovered.fg_stroke = Stroke::new(1.0, p.text);
    w.hovered.corner_radius = r;
    w.hovered.expansion = 0.0;
    w.active.bg_fill = p.border_strong;
    w.active.weak_bg_fill = p.border_strong;
    w.active.bg_stroke = Stroke::new(1.0, p.accent);
    w.active.fg_stroke = Stroke::new(1.0, p.text);
    w.active.corner_radius = r;
    w.active.expansion = 0.0;
    w.open.bg_fill = p.raised;
    w.open.weak_bg_fill = p.raised;
    w.open.bg_stroke = Stroke::new(1.0, p.border_strong);
    w.open.fg_stroke = Stroke::new(1.0, p.text);
    w.open.corner_radius = r;
    style.visuals = v;
    ctx.set_global_style(style);
}

/// Monospace text at the body size (numbers line up: egui's monospace digits are tabular).
pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

pub fn body(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

/// Mix two colours (t = 0: a, t = 1: b).
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()), f(a.a(), b.a()))
}

/// A colour at a given opacity (0..=1), for tints over the background.
pub fn alpha(c: Color32, a: f32) -> Color32 {
    c.gamma_multiply(a)
}
