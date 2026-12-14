//! Small pieces: method badge, status pill, sub-tab bar, toasts, confirm dialog, searchable dropdown.
use eframe::egui::{
    self, Align, Align2, Color32, Context, Frame, Id, Key, Margin, Pos2, Rect, Response, RichText, Sense, Shape, Stroke, TextStyle, Ui,
    Vec2,
};
use std::hash::Hash;
use std::time::Duration;

/// Colour for an HTTP method name (case-insensitive), from the palette in use.
pub fn method_color(method: &str) -> Color32 {
    crate::theme::method_color(&method.to_ascii_uppercase())
}

/// Colour for an HTTP status code, from the palette in use.
pub fn status_color(code: u16) -> Color32 {
    crate::theme::status_color(code)
}

/// Short form for tight lists (DELETE -> DEL, OPTIONS -> OPT).
pub fn method_short(method: &str) -> String {
    match method.to_ascii_uppercase().as_str() {
        "DELETE" => "DEL".into(),
        "OPTIONS" => "OPT".into(),
        m => m.to_owned(),
    }
}

/// Coloured bold method name, e.g. GET.
pub fn method_badge(ui: &mut Ui, method: &str) -> Response {
    ui.label(
        RichText::new(method.to_ascii_uppercase())
            .monospace()
            .strong()
            .size(12.0)
            .color(method_color(method)),
    )
}

/// Same, shortened, in a fixed-width slot so rows line up in a list.
pub fn method_badge_short(ui: &mut Ui, method: &str) -> Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::new(34.0, ui.text_style_height(&TextStyle::Monospace)), Sense::hover());
    ui.painter().text(
        rect.left_center(),
        Align2::LEFT_CENTER,
        method_short(method),
        TextStyle::Monospace.resolve(ui.style()).clone(),
        method_color(method),
    );
    r
}

/// Rounded pill such as "200 OK", tinted by status class.
pub fn status_pill(ui: &mut Ui, code: u16, text: &str) -> Response {
    let c = status_color(code);
    let label = if text.is_empty() {
        code.to_string()
    } else {
        format!("{code} {text}")
    };
    Frame::new()
        .fill(c.gamma_multiply(0.16))
        .corner_radius(10)
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui| ui.label(RichText::new(label).strong().size(12.0).color(c)))
        .response
}

// ---------------------------------------------------------------------------------------------
// sub tabs

/// One tab for [`sub_tabs`].
pub struct TabItem<'a> {
    /// Tab text.
    pub label: &'a str,
    /// Shown as "(n)" when above zero.
    pub count: usize,
    /// A small green dot (for example: "this tab has content").
    pub dot: bool,
}

impl<'a> TabItem<'a> {
    /// A tab with this label.
    pub fn new(label: &'a str) -> Self {
        TabItem {
            label,
            count: 0,
            dot: false,
        }
    }
    /// Show a count after the label (hidden when 0).
    pub fn count(mut self, n: usize) -> Self {
        self.count = n;
        self
    }
    /// Show a small green dot after the label.
    pub fn dot(mut self, on: bool) -> Self {
        self.dot = on;
        self
    }
}

/// Postman-like compact tabs with an underline on the selected one. `changed()` when the selection moved.
///
/// ```ignore
/// sub_tabs(ui, &mut self.tab, &[TabItem::new("Params").count(2), TabItem::new("Body").dot(true)]);
/// ```
pub fn sub_tabs(ui: &mut Ui, selected: &mut usize, items: &[TabItem]) -> Response {
    let font = TextStyle::Button.resolve(ui.style());
    let small = TextStyle::Small.resolve(ui.style());
    let strong = ui.visuals().strong_text_color();
    let accent = crate::theme::p().accent;
    let weak = ui.visuals().weak_text_color();
    let text = ui.visuals().text_color();
    let line = ui.visuals().widgets.noninteractive.bg_stroke;
    let mut changed = false;
    let inner = ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let mut bottom = 0.0;
        for (i, it) in items.iter().enumerate() {
            let sel = *selected == i;
            let base = ui.fonts_mut(|f| f.layout_no_wrap(it.label.to_owned(), font.clone(), Color32::PLACEHOLDER));
            let cnt =
                (it.count > 0).then(|| ui.fonts_mut(|f| f.layout_no_wrap(format!("{}", it.count), small.clone(), Color32::PLACEHOLDER)));
            let w = 20.0 + base.size().x + cnt.as_ref().map_or(0.0, |c| c.size().x + 5.0) + if it.dot { 10.0 } else { 0.0 };
            let (rect, r) = ui.allocate_exact_size(Vec2::new(w, 28.0), Sense::click());
            let col = if sel {
                strong
            } else if r.hovered() {
                text
            } else {
                weak
            };
            let mut x = rect.min.x + 10.0;
            let cy = rect.center().y;
            ui.painter().galley(Pos2::new(x, cy - base.size().y / 2.0), base.clone(), col);
            x += base.size().x;
            if let Some(c) = cnt {
                x += 5.0;
                ui.painter()
                    .galley(Pos2::new(x, cy - c.size().y / 2.0), c.clone(), if sel { accent } else { weak });
                x += c.size().x;
            }
            if it.dot {
                ui.painter().circle_filled(Pos2::new(x + 6.0, cy), 2.5, crate::theme::p().ok);
            }
            if sel {
                ui.painter().rect_filled(
                    Rect::from_min_max(
                        Pos2::new(rect.min.x + 4.0, rect.max.y - 2.0),
                        Pos2::new(rect.max.x - 4.0, rect.max.y),
                    ),
                    1.0,
                    accent,
                );
            }
            bottom = rect.max.y;
            if r.clicked() && !sel {
                *selected = i;
                changed = true;
            }
        }
        // thin baseline under all tabs, beneath the cyan underline
        let x = ui.max_rect().x_range();
        ui.painter().hline(x, bottom, line);
    });
    let mut r = inner.response;
    if changed {
        r.mark_changed();
    }
    r
}

// ---------------------------------------------------------------------------------------------
// toasts

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
/// Colour and lifetime of a toast.
pub enum ToastKind {
    Info,
    Success,
    Error,
}

struct Toast {
    kind: ToastKind,
    text: String,
    until: f64,
}

/// Small messages that fade after a few seconds. Keep one `Toasts` in the app, call `show` once per frame.
/// While it is empty it costs nothing and never schedules a repaint.
///
/// ```ignore
/// self.toasts.success(ctx, "Saved");   // anywhere
/// self.toasts.show(ctx);               // once per frame
/// ```
#[derive(Default)]
pub struct Toasts {
    items: Vec<Toast>,
}

impl Toasts {
    /// Show a message. Errors stay longer (6 s) than the rest (3 s).
    pub fn push(&mut self, ctx: &Context, kind: ToastKind, text: impl Into<String>) {
        let secs = if kind == ToastKind::Error { 6.0 } else { 3.0 };
        let now = ctx.input(|i| i.time);
        self.items.push(Toast {
            kind,
            text: text.into(),
            until: now + secs,
        });
        if self.items.len() > 5 {
            self.items.remove(0);
        }
        ctx.request_repaint();
    }
    /// Show a neutral message.
    pub fn info(&mut self, ctx: &Context, text: impl Into<String>) {
        self.push(ctx, ToastKind::Info, text);
    }
    /// Show a success message.
    pub fn success(&mut self, ctx: &Context, text: impl Into<String>) {
        self.push(ctx, ToastKind::Success, text);
    }
    /// Show an error message.
    pub fn error(&mut self, ctx: &Context, text: impl Into<String>) {
        self.push(ctx, ToastKind::Error, text);
    }
    /// True when no toast is showing.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Draw the toasts and expire old ones. Wakes the app only when the next toast needs to change.
    pub fn show(&mut self, ctx: &Context) {
        if self.items.is_empty() {
            return;
        }
        let now = ctx.input(|i| i.time);
        self.items.retain(|t| t.until > now);
        if self.items.is_empty() {
            return;
        }
        let mut dismiss: Option<usize> = None;
        egui::Area::new(Id::unique("apiferry_toasts"))
            .order(egui::Order::Tooltip)
            .anchor(Align2::RIGHT_BOTTOM, Vec2::new(-16.0, -40.0))
            .show(ctx, |ui| {
                ui.with_layout(egui::Layout::bottom_up(Align::Max), |ui| {
                    for (i, t) in self.items.iter().enumerate().rev() {
                        let accent = match t.kind {
                            ToastKind::Info => crate::theme::p().accent,
                            ToastKind::Success => crate::theme::p().ok,
                            ToastKind::Error => crate::theme::p().err,
                        };
                        let fade = ((t.until - now) / 0.4).clamp(0.0, 1.0) as f32;
                        let r = Frame::popup(ui.style())
                            .fill(ui.visuals().window_fill.gamma_multiply(fade.max(0.3)))
                            .inner_margin(Margin {
                                left: 14,
                                right: 12,
                                top: 8,
                                bottom: 8,
                            })
                            .show(ui, |ui| {
                                ui.set_max_width(380.0);
                                ui.label(RichText::new(&t.text).color(ui.visuals().text_color().gamma_multiply(fade.max(0.3))));
                            })
                            .response;
                        let bar = Rect::from_min_max(r.rect.min, Pos2::new(r.rect.min.x + 3.0, r.rect.max.y));
                        ui.painter().rect_filled(bar, 2.0, accent);
                        if r.interact(Sense::click()).clicked() {
                            dismiss = Some(i);
                        }
                        ui.add_space(6.0);
                    }
                });
            });
        if let Some(i) = dismiss {
            self.items.remove(i);
        }
        // wake exactly when the next one expires (and every 50 ms during the last fade-out)
        if let Some(next) = self.items.iter().map(|t| t.until).reduce(f64::min) {
            let left = (next - now).max(0.0);
            let wake = if left < 0.4 { 0.05 } else { left - 0.4 };
            ctx.request_repaint_after(Duration::from_secs_f64(wake));
        }
    }
}

// ---------------------------------------------------------------------------------------------
// confirm dialog

/// A yes/no dialog.
///
/// ```ignore
/// if let Some(c) = &self.confirm {
///     match c.show(ctx) { Some(true) => { /* do it */ self.confirm = None }, Some(false) => self.confirm = None, None => {} }
/// }
/// ```
pub struct Confirm {
    /// Dialog heading.
    pub title: String,
    /// Explanation under the heading.
    pub message: String,
    /// Text of the main button.
    pub confirm_label: String,
    /// Red button for things that cannot be undone.
    pub danger: bool,
}

impl Confirm {
    /// A dialog with an "OK" button.
    pub fn new(title: impl Into<String>, message: impl Into<String>) -> Self {
        Confirm {
            title: title.into(),
            message: message.into(),
            confirm_label: "OK".into(),
            danger: false,
        }
    }
    /// Text of the main button, e.g. "Delete".
    pub fn confirm_label(mut self, s: impl Into<String>) -> Self {
        self.confirm_label = s.into();
        self
    }
    /// Make the main button red.
    pub fn danger(mut self, on: bool) -> Self {
        self.danger = on;
        self
    }
    /// Draw while open. `Some(true)` = confirmed, `Some(false)` = cancelled (button, Esc, or click outside),
    /// `None` = still open. Keep the `Confirm` in an `Option` and clear it when this returns `Some`.
    pub fn show(&self, ctx: &Context) -> Option<bool> {
        let mut result = None;
        let m = egui::Modal::new(Id::unique(("apiferry_confirm", &self.title))).show(ctx, |ui| {
            ui.set_width(340.0);
            ui.heading(&self.title);
            ui.add_space(6.0);
            ui.label(&self.message);
            ui.add_space(14.0);
            // one button tall: a bare right-to-left layout here would take all the height left
            let row = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
            ui.allocate_ui_with_layout(row, egui::Layout::right_to_left(Align::Center), |ui| {
                let mut b = egui::Button::new(RichText::new(&self.confirm_label).strong().color(crate::theme::p().on_accent));
                let pal = crate::theme::p();
                b = b.fill(if self.danger { pal.err } else { pal.accent });
                if ui.add(b).clicked() || (!self.danger && ui.input(|i| i.key_pressed(Key::Enter))) {
                    result = Some(true);
                }
                if ui.button("Cancel").clicked() {
                    result = Some(false);
                }
            });
        });
        if result.is_none() && m.should_close() {
            result = Some(false);
        }
        result
    }
}

// ---------------------------------------------------------------------------------------------
// searchable dropdown

/// A drop-down with a filter box, for long lists (environments, workspaces).
///
/// ```ignore
/// if let Some(pick) = SearchCombo::new("env", &names, current).none_label("No environment").show(ui) {
///     current = pick;
/// }
/// ```
pub struct SearchCombo<'a, S: AsRef<str>> {
    id: Id,
    items: &'a [S],
    selected: Option<usize>,
    none_label: Option<&'a str>,
    placeholder: &'a str,
    width: f32,
}

impl<'a, S: AsRef<str>> SearchCombo<'a, S> {
    /// A drop-down over `items` with `selected` as the current choice.
    pub fn new(id: impl Hash + std::fmt::Debug, items: &'a [S], selected: Option<usize>) -> Self {
        SearchCombo {
            id: Id::unique(id),
            items,
            selected,
            none_label: None,
            placeholder: "Select",
            width: 200.0,
        }
    }
    /// Adds an entry at the top that clears the choice, such as "No environment".
    pub fn none_label(mut self, s: &'a str) -> Self {
        self.none_label = Some(s);
        self
    }
    /// Button text when nothing is chosen.
    pub fn placeholder(mut self, s: &'a str) -> Self {
        self.placeholder = s;
        self
    }
    /// Button width in points.
    pub fn width(mut self, w: f32) -> Self {
        self.width = w;
        self
    }

    /// `Some(Some(i))` = item `i` was picked, `Some(None)` = the "none" entry was picked, `None` = no change.
    pub fn show(self, ui: &mut Ui) -> Option<Option<usize>> {
        let SearchCombo {
            id,
            items,
            selected,
            none_label,
            placeholder,
            width,
        } = self;
        let current = match selected {
            Some(i) if i < items.len() => items[i].as_ref().to_owned(),
            _ => none_label.unwrap_or(placeholder).to_owned(),
        };
        let btn = ui.add(
            egui::Button::new(format!("{current}   "))
                .min_size(Vec2::new(width, 24.0))
                .truncate(),
        );
        let c = Pos2::new(btn.rect.max.x - 12.0, btn.rect.center().y);
        let col = ui.visuals().weak_text_color();
        ui.painter().add(Shape::convex_polygon(
            vec![c + Vec2::new(-4.0, -2.0), c + Vec2::new(4.0, -2.0), c + Vec2::new(0.0, 3.0)],
            col,
            Stroke::NONE,
        ));

        let mut pick: Option<Option<usize>> = None;
        let fid = id.with("filter");
        egui::Popup::from_toggle_button_response(&btn)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .width(width.max(220.0))
            .show(|ui| {
                let mut q: String = ui.data(|d| d.get_temp(fid)).unwrap_or_default();
                let te = ui.add(egui::TextEdit::singleline(&mut q).hint_text("Search").desired_width(f32::INFINITY));
                te.request_focus();
                let needle = q.to_lowercase();
                let hits: Vec<usize> = (0..items.len())
                    .filter(|&i| needle.is_empty() || items[i].as_ref().to_lowercase().contains(&needle))
                    .collect();
                ui.add_space(4.0);
                egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                    if let Some(n) = none_label {
                        if needle.is_empty() && ui.selectable_label(selected.is_none(), n).clicked() {
                            pick = Some(None);
                        }
                    }
                    for &i in &hits {
                        if ui.selectable_label(selected == Some(i), items[i].as_ref()).clicked() {
                            pick = Some(Some(i));
                        }
                    }
                    if hits.is_empty() {
                        ui.label(RichText::new("Nothing found").weak());
                    }
                });
                if te.has_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    if let Some(&i) = hits.first() {
                        pick = Some(Some(i));
                    }
                }
                if pick.is_some() {
                    q.clear();
                    ui.close();
                }
                ui.data_mut(|d| d.insert_temp(fid, q));
            });
        pick
    }
}
