//! Postman-style key/value table: enable box, key, value, description, an always-present empty last row,
//! delete on hover, drag to reorder, "Edit as text" (one `key:value` per line) and masked secret values.
use super::code::{ac_post, ac_pre, var_line_galley, var_tooltip, CodeEditor, VarState};
use super::lex::{self, Lang};
use apiferry_core::model::KV;
use eframe::egui::{
    self, Align, Color32, Frame, Id, Margin, Pos2, Rect, Response, Sense, Stroke, StrokeKind, TextBuffer, TextStyle, Ui, Vec2,
};
use std::hash::Hash;
use std::sync::Arc;

const ROW_H: f32 = 28.0;
const CYAN: Color32 = Color32::from_rgb(0x22, 0xd3, 0xee);

// ---------------------------------------------------------------------------------------------
// text form

/// One line per row: `key:value`; disabled rows start with `// `.
pub fn kv_to_bulk(rows: &[KV]) -> String {
    let mut s = String::new();
    for (i, r) in rows.iter().enumerate() {
        if i > 0 {
            s.push('\n');
        }
        if !r.enabled {
            s.push_str("// ");
        }
        s.push_str(&r.key);
        s.push(':');
        s.push_str(&r.value);
    }
    s
}

/// Parse the text form. Blank lines are skipped. The key ends at the first `:`.
pub fn bulk_to_kv(text: &str) -> Vec<KV> {
    bulk_to_kv_with(text, &[])
}

/// Like [`bulk_to_kv`], but keeps the description and secret flag of earlier rows that have the same key
/// (the text form has no place for them).
pub fn bulk_to_kv_with(text: &str, prev: &[KV]) -> Vec<KV> {
    let mut used = vec![false; prev.len()];
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        let (enabled, body) = match t.strip_prefix("//") {
            Some(rest) => (false, rest.trim_start()),
            None => (true, t),
        };
        let (key, value) = match body.split_once(':') {
            Some((k, v)) => (k.trim(), v.trim()),
            None => (body.trim(), ""),
        };
        if key.is_empty() && value.is_empty() {
            continue;
        }
        let mut row = KV {
            key: key.to_owned(),
            value: value.to_owned(),
            enabled,
            ..Default::default()
        };
        // same position first, then any unused row with that key
        let at = if prev.get(n).is_some_and(|p| p.key == key) && !used.get(n).copied().unwrap_or(true) {
            Some(n)
        } else {
            prev.iter().enumerate().position(|(i, p)| !used[i] && p.key == key)
        };
        if let Some(i) = at {
            used[i] = true;
            row.description = prev[i].description.clone();
            row.secret = prev[i].secret;
        }
        out.push(row);
    }
    out
}

// ---------------------------------------------------------------------------------------------
// icons (painted, tiny)

#[derive(Clone, Copy, PartialEq)]
enum Ic {
    Cross,
    Eye(bool),
    Lock(bool),
}

fn icon_button(ui: &mut Ui, rect: Rect, id: Id, ic: Ic, tip: &str) -> Response {
    let r = ui.interact(rect, id, Sense::click());
    let col = if r.hovered() {
        ui.visuals().text_color()
    } else {
        ui.visuals().weak_text_color()
    };
    let st = Stroke::new(1.3, col);
    let c = rect.center();
    let p = ui.painter();
    match ic {
        Ic::Cross => {
            p.line_segment([c + Vec2::new(-4.0, -4.0), c + Vec2::new(4.0, 4.0)], st);
            p.line_segment([c + Vec2::new(-4.0, 4.0), c + Vec2::new(4.0, -4.0)], st);
        }
        Ic::Eye(open) => {
            let pts: Vec<Pos2> = (0..=16)
                .map(|k| {
                    let t = k as f32 / 16.0 * std::f32::consts::TAU;
                    c + Vec2::new(t.cos() * 7.0, t.sin() * 4.0)
                })
                .collect();
            p.add(egui::Shape::line(pts, st));
            p.circle_filled(c, 1.8, col);
            if !open {
                p.line_segment([c + Vec2::new(-6.0, 6.0), c + Vec2::new(6.0, -6.0)], st);
            }
        }
        Ic::Lock(on) => {
            let body = Rect::from_center_size(c + Vec2::new(0.0, 2.0), Vec2::new(9.0, 6.0));
            if on {
                p.rect_filled(body, 1.0, col);
            } else {
                p.rect_stroke(body, 1.0, st, StrokeKind::Inside);
            }
            let top = body.center_top();
            let pts: Vec<Pos2> = (0..=8)
                .map(|k| {
                    let t = std::f32::consts::PI * (k as f32 / 8.0);
                    top + Vec2::new(-t.cos() * 2.8, -t.sin() * 3.2)
                })
                .collect();
            p.add(egui::Shape::line(pts, st));
        }
    }
    r.on_hover_text(tip)
}

fn drag_dots(ui: &Ui, rect: Rect, col: Color32) {
    let c = rect.center();
    for dx in [-2.0, 2.0] {
        for dy in [-4.0, 0.0, 4.0] {
            ui.painter().circle_filled(c + Vec2::new(dx, dy), 1.1, col);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// the table

#[derive(Default, Clone)]
struct KvState {
    init: bool,
    bulk: bool,
    text: String,
    desc: bool,
}

/// pub struct KvTable
///
/// ```ignore
/// if KvTable::new(("params", tab_id), &mut req.params).placeholder_key("Key").vars(&lookup).show(ui).changed() {
///     /* mark the request as edited */
/// }
/// ```
pub struct KvTable<'a> {
    id: Id,
    rows: &'a mut Vec<KV>,
    ph_key: &'a str,
    ph_value: &'a str,
    ph_desc: &'a str,
    vars: Option<&'a dyn Fn(&str) -> VarState>,
    var_names: &'a [String],
    description: bool,
    bulk: bool,
    read_only: bool,
    secrets: bool,
    /// Keys whose values stay on this device (a lock per row), matched in any case or not,
    /// and the hint shown in such a row's empty value.
    locks: Option<(&'a mut Vec<String>, bool, &'a str)>,
}

impl<'a> KvTable<'a> {
    /// Start a table over `rows` (the always-present empty last row is not stored in the list).
    pub fn new(id: impl Hash + std::fmt::Debug, rows: &'a mut Vec<KV>) -> Self {
        KvTable {
            id: Id::unique(id),
            rows,
            ph_key: "Key",
            ph_value: "Value",
            ph_desc: "Description",
            vars: None,
            var_names: &[],
            description: true,
            bulk: true,
            read_only: false,
            secrets: false,
            locks: None,
        }
    }
    /// Header and hint text of the key column.
    pub fn placeholder_key(mut self, s: &'a str) -> Self {
        self.ph_key = s;
        self
    }
    /// Header and hint text of the value column.
    pub fn placeholder_value(mut self, s: &'a str) -> Self {
        self.ph_value = s;
        self
    }
    /// Hint text of the description column.
    pub fn placeholder_description(mut self, s: &'a str) -> Self {
        self.ph_desc = s;
        self
    }
    /// Colours `{{variables}}` in keys and values; the closure looks a name up.
    pub fn vars(mut self, f: &'a dyn Fn(&str) -> VarState) -> Self {
        self.vars = Some(f);
        self
    }
    /// Names offered when the user types `{{`.
    pub fn var_names(mut self, names: &'a [String]) -> Self {
        self.var_names = names;
        self
    }
    /// Allow the description column (default true; the user can hide it).
    pub fn description(mut self, on: bool) -> Self {
        self.description = on;
        self
    }
    /// Offer "Edit as text" (default true).
    pub fn bulk_edit(mut self, on: bool) -> Self {
        self.bulk = on;
        self
    }
    /// No editing; text can still be selected and copied.
    pub fn read_only(mut self, ro: bool) -> Self {
        self.read_only = ro;
        self
    }
    /// Let the user mark a row as secret (a lock button on hover). Secret values are masked.
    pub fn secrets(mut self, on: bool) -> Self {
        self.secrets = on;
        self
    }

    /// A lock per row that keeps the row's value on this device ("Only on this device"):
    /// `keys` lists the locked keys (compared ignoring case when `any_case`).
    pub fn device_locks(mut self, keys: &'a mut Vec<String>, any_case: bool, hint: &'a str) -> Self {
        self.locks = Some((keys, any_case, hint));
        self
    }

    /// Returns a response that reports `changed()` when any row was edited, added, removed or moved.
    pub fn show(self, ui: &mut Ui) -> Response {
        let KvTable {
            id,
            rows,
            ph_key,
            ph_value,
            ph_desc,
            vars,
            var_names,
            description,
            bulk,
            read_only,
            secrets,
            mut locks,
        } = self;
        let ctx = ui.ctx().clone();
        let mut st: KvState = ui.data_mut(|d| d.remove_temp(id)).unwrap_or_default();
        if !st.init {
            st.init = true;
            st.desc = description;
        }
        let mut changed = false;
        let inner = ui.scope(|ui| {
            // top bar
            if (bulk && !read_only) || description {
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if bulk && !read_only {
                            let label = if st.bulk { "Edit as table" } else { "Edit as text" };
                            if ui.add(egui::Button::new(label).frame(false)).clicked() {
                                st.bulk = !st.bulk;
                                if st.bulk {
                                    st.text = kv_to_bulk(rows);
                                }
                            }
                        }
                        if description && !st.bulk && ui.add(egui::Button::new("Description").frame(false).selected(st.desc)).clicked() {
                            st.desc = !st.desc;
                        }
                    });
                });
            }

            if st.bulk {
                ui.label(
                    egui::RichText::new("One per line as key:value. Start a line with // to turn it off.")
                        .small()
                        .weak(),
                );
                let h = (rows.len() as f32 * 20.0 + 60.0).clamp(160.0, 420.0);
                let mut ed = CodeEditor::new(id.with("bulk"), &mut st.text)
                    .lang(Lang::Text)
                    .toolbar(false)
                    .height(h);
                if let Some(v) = vars {
                    ed = ed.vars(v);
                }
                if ed.var_names(var_names).show(ui).changed() {
                    *rows = bulk_to_kv_with(&st.text, rows);
                    changed = true;
                }
                return;
            }

            let total = ui.available_width();
            let handle_w = if read_only { 4.0 } else { 18.0 };
            let chk_w = 28.0;
            let act_w = if read_only {
                4.0
            } else if secrets || locks.is_some() {
                56.0
            } else {
                30.0
            };
            let flex = (total - handle_w - chk_w - act_w).max(120.0);
            let (kw, vw, dw) = if st.desc {
                (flex * 0.3, flex * 0.4, flex * 0.3)
            } else {
                (flex * 0.4, flex * 0.6, 0.0)
            };
            let line = ui.visuals().widgets.noninteractive.bg_stroke;
            let weak = ui.visuals().weak_text_color();

            // header
            let (hr, _) = ui.allocate_exact_size(Vec2::new(total, 24.0), Sense::hover());
            let xk = hr.min.x + handle_w + chk_w;
            for (x, t) in [(xk, ph_key), (xk + kw, ph_value), (xk + kw + vw, "Description")] {
                if t == "Description" && !st.desc {
                    continue;
                }
                ui.painter().text(
                    Pos2::new(x + 8.0, hr.center().y),
                    egui::Align2::LEFT_CENTER,
                    t,
                    TextStyle::Small.resolve(ui.style()),
                    weak,
                );
            }
            ui.painter().hline(hr.x_range(), hr.max.y, line);

            let dragging: Option<usize> = ui.data(|d| d.get_temp(id.with("drag")));
            let mut new_drag = dragging;
            let mut delete: Option<usize> = None;
            let n_real = rows.len();
            let n_total = n_real + usize::from(!read_only);
            let mut rows_top = 0.0;
            let font = TextStyle::Body.resolve(ui.style());
            let mut phantom = KV {
                enabled: true,
                ..Default::default()
            };
            let mut phantom_changed = false;

            for i in 0..n_total {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(total, ROW_H), Sense::hover());
                if i == 0 {
                    rows_top = rect.min.y;
                }
                let is_ph = i >= n_real;
                let hovered = dragging.is_none() && ui.rect_contains_pointer(rect);
                if hovered {
                    ui.painter()
                        .rect_filled(rect, 0.0, ui.visuals().widgets.hovered.weak_bg_fill.gamma_multiply(0.35));
                }
                ui.painter().hline(rect.x_range(), rect.max.y, line);
                let cell = |x: f32, w: f32| Rect::from_min_size(Pos2::new(x, rect.min.y), Vec2::new(w, ROW_H));
                let handle = cell(rect.min.x, handle_w);
                let chk = cell(rect.min.x + handle_w, chk_w);
                let kr = cell(xk, kw);
                let vr = cell(xk + kw, vw);
                let dr = cell(xk + kw + vw, dw);
                let ar = cell(rect.max.x - act_w, act_w);
                for r in [vr, dr] {
                    if r.width() > 0.0 {
                        ui.painter().vline(r.min.x, rect.y_range(), line);
                    }
                }
                let row: &mut KV = rows.get_mut(i).unwrap_or(&mut phantom);
                let dim = !row.enabled;
                let locked = locks.as_ref().is_some_and(|(k, any, _)| {
                    !row.key.is_empty()
                        && k.iter()
                            .any(|x| if *any { x.eq_ignore_ascii_case(&row.key) } else { *x == row.key })
                });

                // drag handle
                if !is_ph && !read_only {
                    let hr = ui.interact(handle, id.with(("h", i)), Sense::drag());
                    if hovered || dragging == Some(i) {
                        drag_dots(ui, handle, if hr.hovered() { ui.visuals().text_color() } else { weak });
                    }
                    if hr.hovered() || hr.dragged() {
                        ctx.set_cursor_icon(if hr.dragged() {
                            egui::CursorIcon::Grabbing
                        } else {
                            egui::CursorIcon::Grab
                        });
                    }
                    if hr.drag_started() {
                        new_drag = Some(i);
                    }
                }
                // enable box; the empty last row shows a faint one too, so its cells line up
                // with the rows above instead of leaving a gap at the start of the row
                if is_ph && !read_only {
                    let mut on = true;
                    ui.put(Rect::from_center_size(chk.center(), Vec2::splat(18.0)), |ui: &mut Ui| {
                        ui.add_enabled(false, egui::Checkbox::without_text(&mut on))
                    })
                    .on_disabled_hover_text("Type a key or value to add a row");
                }
                if !is_ph {
                    let mut en = row.enabled;
                    let r = ui.put(
                        Rect::from_center_size(chk.center(), Vec2::splat(18.0)),
                        egui::Checkbox::without_text(&mut en),
                    );
                    if r.changed() && !read_only {
                        row.enabled = en;
                        changed = true;
                    }
                }
                // cells
                let rid = id.with(i);
                let reveal_key = rid.with("reveal");
                let revealed: bool = ui.data(|d| d.get_temp(reveal_key)).unwrap_or(false);
                let mask = row.secret && !revealed;
                let eye_w = if row.secret { 24.0 } else { 0.0 };
                let c = |ui: &mut Ui, r: Rect, s: &mut String, tag: &str, hint: &str, with_vars: bool, mask: bool| -> bool {
                    cell_edit(
                        ui,
                        r,
                        rid.with(tag),
                        s,
                        hint,
                        if with_vars { vars } else { None },
                        var_names,
                        mask,
                        dim,
                        read_only,
                        &font,
                    )
                };
                let ch_k = c(ui, kr, &mut row.key, "k", ph_key, true, false);
                let ch_v = c(
                    ui,
                    Rect::from_min_max(vr.min, vr.max - Vec2::new(eye_w, 0.0)),
                    &mut row.value,
                    "v",
                    match (&locks, locked) {
                        (Some((_, _, h)), true) => h,
                        _ => ph_value,
                    },
                    true,
                    mask,
                );
                let ch_d = if dw > 0.0 {
                    c(ui, dr, &mut row.description, "d", ph_desc, false, false)
                } else {
                    false
                };
                if ch_k || ch_v || ch_d {
                    if is_ph {
                        phantom_changed = true;
                    } else {
                        changed = true;
                    }
                }
                if row.secret && !is_ph {
                    let er = Rect::from_center_size(Pos2::new(vr.max.x - 12.0, vr.center().y), Vec2::splat(20.0));
                    if icon_button(
                        ui,
                        er,
                        rid.with("eye"),
                        Ic::Eye(revealed),
                        if revealed { "Hide value" } else { "Show value" },
                    )
                    .clicked()
                    {
                        ui.data_mut(|d| d.insert_temp(reveal_key, !revealed));
                    }
                }
                // row buttons
                if !is_ph && !read_only && (hovered || row.secret && secrets || locked) {
                    let mut x = ar.max.x - 4.0;
                    if hovered {
                        let xr = Rect::from_center_size(Pos2::new(x - 10.0, ar.center().y), Vec2::splat(20.0));
                        if icon_button(ui, xr, rid.with("del"), Ic::Cross, "Remove").clicked() {
                            delete = Some(i);
                        }
                        x -= 24.0;
                    }
                    if let Some((keys, any, _)) = locks.as_mut().filter(|_| !row.key.is_empty()) {
                        let lr = Rect::from_center_size(Pos2::new(x - 10.0, ar.center().y), Vec2::splat(20.0));
                        let tip = if locked {
                            "Only on this device: this value is never sent to the team. Click to share it"
                        } else {
                            "Keep this value only on this device"
                        };
                        if icon_button(ui, lr, rid.with("dev"), Ic::Lock(locked), tip).clicked() {
                            if locked {
                                let k = row.key.clone();
                                keys.retain(|x| if *any { !x.eq_ignore_ascii_case(&k) } else { *x != k });
                            } else {
                                keys.push(row.key.clone());
                            }
                            changed = true;
                        }
                    }
                    if secrets {
                        let lr = Rect::from_center_size(Pos2::new(x - 10.0, ar.center().y), Vec2::splat(20.0));
                        let tip = if row.secret {
                            "Secret: hidden on screen. Click to show normally"
                        } else {
                            "Hide this value on screen"
                        };
                        if icon_button(ui, lr, rid.with("sec"), Ic::Lock(row.secret), tip).clicked() {
                            row.secret = !row.secret;
                            changed = true;
                        }
                    }
                }
                if dragging == Some(i) {
                    ui.painter()
                        .rect_filled(rect, 0.0, ui.visuals().extreme_bg_color.gamma_multiply(0.5));
                }
            }
            if phantom_changed {
                rows.push(phantom);
                changed = true;
            }
            if let Some(i) = delete {
                rows.remove(i);
                changed = true;
            }
            // drag and drop reorder
            if let (Some(from), Some(p)) = (new_drag, ctx.pointer_interact_pos()) {
                if from < n_real {
                    let to = (((p.y - rows_top) / ROW_H).floor().max(0.0) as usize).min(n_real - 1);
                    let y = rows_top + (to + usize::from(to > from)) as f32 * ROW_H;
                    ui.painter().hline(ui.min_rect().x_range(), y, Stroke::new(2.0, CYAN));
                    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                    if ctx.input(|i| i.pointer.any_released()) {
                        if to != from {
                            let r = rows.remove(from);
                            rows.insert(to, r);
                            changed = true;
                        }
                        new_drag = None;
                    }
                } else {
                    new_drag = None;
                }
            }
            ui.data_mut(|d| match new_drag {
                Some(v) => {
                    d.insert_temp(id.with("drag"), v);
                }
                None => {
                    d.remove::<usize>(id.with("drag"));
                }
            });
        });
        ui.data_mut(|d| d.insert_temp(id, st));
        let mut r = inner.response;
        if changed {
            r.mark_changed();
        }
        r
    }
}

/// One borderless text cell. Returns true when its text changed.
#[allow(clippy::too_many_arguments)]
fn cell_edit(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    s: &mut String,
    hint: &str,
    vars: Option<&dyn Fn(&str) -> VarState>,
    names: &[String],
    mask: bool,
    dim: bool,
    read_only: bool,
    font: &egui::FontId,
) -> bool {
    let color = if dim {
        ui.visuals().weak_text_color()
    } else {
        ui.visuals().text_color()
    };
    let mut changed = false;
    if !read_only && ac_pre(ui, id, s) {
        changed = true;
    }
    let mut lay = |ui: &Ui, buf: &dyn TextBuffer, _w: f32| -> Arc<egui::Galley> { var_line_galley(ui, buf.as_str(), vars, color, font) };
    let mut ro: &str = s.as_str();
    let resp = {
        let buf: &mut dyn TextBuffer = if read_only { &mut ro } else { &mut *s };
        let mut te = egui::TextEdit::singleline(buf)
            .id(id)
            // The padding goes in the frame: with a frame of its own, egui 0.38 ignores
            // `.margin()`, and the text sat right on the cell's edge and its focus outline.
            .frame(Frame::NONE.inner_margin(Margin::symmetric(8, 5)))
            .hint_text(hint)
            .desired_width(rect.width())
            .text_color(color)
            .font(TextStyle::Body);
        if mask {
            te = te.password(true);
        } else {
            te = te.layouter(&mut lay);
        }
        ui.put(rect, te)
    };
    if resp.changed() {
        changed = true;
    }
    if resp.has_focus() {
        ui.painter()
            .rect_stroke(rect.shrink(1.0), 0.0, Stroke::new(1.5, CYAN), StrokeKind::Inside);
        if !read_only && ac_post(ui, id, s, names, Some(rect.left_bottom() + Vec2::new(8.0, 0.0))) {
            changed = true;
        }
    }
    if let (Some(f), true) = (vars, resp.hovered() && !mask && s.contains("{{")) {
        let vs = lex::scan_vars(s);
        if let Some(v) = vs.first() {
            // show the first variable under the cursor, or the first one in the cell
            let name = v.name(s);
            let state = f(name);
            var_tooltip(ui.ctx(), resp.layer_id, id.with("vtip"), name, Some(&state));
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kv(k: &str, v: &str, en: bool) -> KV {
        KV {
            key: k.into(),
            value: v.into(),
            enabled: en,
            ..Default::default()
        }
    }

    #[test]
    fn bulk_roundtrip() {
        let rows = vec![
            kv("a", "1", true),
            kv("b", "", false),
            kv("c", "http://x:80/p", true),
            kv("", "v", true),
        ];
        let t = kv_to_bulk(&rows);
        assert_eq!(t, "a:1\n// b:\nc:http://x:80/p\n:v");
        assert_eq!(bulk_to_kv(&t), rows);
    }

    #[test]
    fn bulk_parse_leniently() {
        let rows = bulk_to_kv("\n  a : 1 \n//b:2\n//   c\nnocolon\n   \n:\n");
        assert_eq!(
            rows,
            vec![kv("a", "1", true), kv("b", "2", false), kv("c", "", false), kv("nocolon", "", true)]
        );
    }

    #[test]
    fn bulk_keeps_description_and_secret() {
        let prev = vec![
            KV {
                key: "x".into(),
                value: "1".into(),
                enabled: true,
                description: "d".into(),
                secret: true,
            },
            kv("y", "2", true),
        ];
        let out = bulk_to_kv_with("y:3\nx:9", &prev);
        assert_eq!(out[1].description, "d");
        assert!(out[1].secret);
        assert_eq!(out[1].value, "9");
        assert_eq!(out[0].description, "");
        // renamed key loses the extras
        assert_eq!(bulk_to_kv_with("z:1", &prev)[0].description, "");
    }
}
