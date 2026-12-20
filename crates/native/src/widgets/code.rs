//! Code editor with syntax colours, `{{variable}}` chips, line numbers, find, bracket matching, and a
//! fast read-only viewer for very large text.
//!
//! Lightness rules: the tokenised text and its laid-out galley are cached in egui memory and only rebuilt
//! when the text, theme, font, or a variable's value changes (an equality check against the stored copy,
//! no allocation). Nothing here asks for repaints; egui's own caret blink only runs while focused.
use super::lex::{self, Lang, Span, Tok, VarSpan};
use eframe::egui::{
    self,
    text::{CCursor, CCursorRange, LayoutJob, TextFormat},
    text_edit::TextEditState,
    Align, Align2, Color32, FontId, Frame, Galley, Id, Key, KeyboardShortcut, Margin, Modifiers, Pos2, Rect, Response, Sense, TextBuffer,
    TextStyle, Ui, Vec2,
};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

pub use lex::{beautify_json, minify_json};

/// What a variable lookup returns.
#[derive(Clone, Debug, PartialEq)]
pub enum VarState {
    Defined(apiferry_core::resolve::VarInfo),
    Undefined,
}

// ---------------------------------------------------------------------------------------------
// colours

#[derive(Clone, Copy)]
/// Colours for each token class (dark and light sets come from [`palette`]).
pub struct Palette {
    /// Ordinary text.
    pub plain: Color32,
    /// Object keys and named arguments.
    pub key: Color32,
    /// String literals.
    pub string: Color32,
    /// Numbers.
    pub number: Color32,
    /// Keywords and `true`/`false`/`null`.
    pub keyword: Color32,
    /// Brackets and separators.
    pub punct: Color32,
    /// Comments.
    pub comment: Color32,
    /// XML/HTML tags.
    pub tag: Color32,
    /// XML/HTML attributes and GraphQL `$variables`.
    pub attr: Color32,
    /// Function calls and GraphQL `@directives`.
    pub func: Color32,
    /// Type names.
    pub ty: Color32,
    /// A `{{variable}}` that has a value.
    pub var_ok: Color32,
    /// A `{{variable}}` that is not set.
    pub var_bad: Color32,
}

/// The colour set for the dark or light theme; `plain` is the normal text colour.
pub fn palette(dark: bool, plain: Color32) -> Palette {
    let c = |r, g, b| Color32::from_rgb(r, g, b);
    if dark {
        Palette {
            plain,
            key: c(0x67, 0xe8, 0xf9),
            string: c(0xa7, 0xf3, 0xd0),
            number: c(0xfc, 0xd3, 0x4d),
            keyword: c(0xa7, 0x8b, 0xfa),
            punct: c(0x94, 0xa3, 0xb8),
            comment: c(0x64, 0x74, 0x8b),
            tag: c(0x22, 0xd3, 0xee),
            attr: c(0xc4, 0xb5, 0xfd),
            func: c(0x93, 0xc5, 0xfd),
            ty: c(0x5e, 0xea, 0xd4),
            var_ok: c(0x34, 0xd3, 0x99),
            var_bad: c(0xf8, 0x71, 0x71),
        }
    } else {
        Palette {
            plain,
            key: c(0x0e, 0x74, 0x90),
            string: c(0x04, 0x78, 0x57),
            number: c(0xb4, 0x53, 0x09),
            keyword: c(0x6d, 0x28, 0xd9),
            punct: c(0x64, 0x74, 0x8b),
            comment: c(0x94, 0xa3, 0xb8),
            tag: c(0x0e, 0x74, 0x90),
            attr: c(0x7c, 0x3a, 0xed),
            func: c(0x1d, 0x4e, 0xd8),
            ty: c(0x0f, 0x76, 0x6e),
            var_ok: c(0x04, 0x78, 0x57),
            var_bad: c(0xb9, 0x1c, 0x1c),
        }
    }
}

impl Palette {
    fn fmt(&self, t: Tok, font: &FontId) -> TextFormat {
        let (color, bg) = match t {
            Tok::Plain => (self.plain, Color32::TRANSPARENT),
            Tok::Key => (self.key, Color32::TRANSPARENT),
            Tok::Str => (self.string, Color32::TRANSPARENT),
            Tok::Num => (self.number, Color32::TRANSPARENT),
            Tok::Kw => (self.keyword, Color32::TRANSPARENT),
            Tok::Punct => (self.punct, Color32::TRANSPARENT),
            Tok::Comment => (self.comment, Color32::TRANSPARENT),
            Tok::Tag => (self.tag, Color32::TRANSPARENT),
            Tok::Attr => (self.attr, Color32::TRANSPARENT),
            Tok::Func => (self.func, Color32::TRANSPARENT),
            Tok::Type => (self.ty, Color32::TRANSPARENT),
            Tok::VarOk => (self.var_ok, self.var_ok.gamma_multiply(0.16)),
            Tok::VarBad => (self.var_bad, self.var_bad.gamma_multiply(0.16)),
        };
        TextFormat {
            font_id: font.clone(),
            color,
            background: bg,
            ..Default::default()
        }
    }
}

/// Turn tokens into a coloured egui layout job.
pub fn build_job(text: &str, spans: &[Span], pal: &Palette, font: &FontId) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.text.reserve(text.len());
    for &(s, e, t) in spans {
        job.append(&text[s..e], 0.0, pal.fmt(t, font));
    }
    job
}

/// A one-line galley with `{{variables}}` as chips. For table cells and other short single-line inputs.
pub fn var_line_galley(ui: &Ui, text: &str, vars: Option<&dyn Fn(&str) -> VarState>, plain: Color32, font: &FontId) -> Arc<Galley> {
    let pal = palette(ui.visuals().dark_mode, plain);
    let mut spans = if text.is_empty() {
        vec![]
    } else {
        vec![(0, text.len(), Tok::Plain)]
    };
    if let Some(f) = vars {
        let list: Vec<(usize, usize, bool)> = lex::scan_vars(text)
            .iter()
            .map(|v| (v.start, v.end, matches!(f(v.name(text)), VarState::Defined(_))))
            .collect();
        spans = lex::overlay_vars(spans, &list);
    }
    let mut job = build_job(text, &spans, &pal, font);
    job.wrap.max_width = f32::INFINITY;
    ui.fonts_mut(|f| f.layout_job(job))
}

// ---------------------------------------------------------------------------------------------
// text helpers

pub(crate) fn byte_of_char(s: &str, ci: usize) -> usize {
    s.char_indices().nth(ci).map(|(b, _)| b).unwrap_or(s.len())
}
pub(crate) fn char_of_byte(s: &str, bi: usize) -> usize {
    s[..bi.min(s.len())].chars().count()
}

fn caret_range(ctx: &egui::Context, id: Id) -> Option<CCursorRange> {
    TextEditState::load(ctx, id)?.cursor.char_range()
}
fn set_selection(ctx: &egui::Context, id: Id, a: usize, b: usize) {
    let mut st = TextEditState::load(ctx, id).unwrap_or_default();
    st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(a), CCursor::new(b))));
    st.store(ctx, id);
}

// ---------------------------------------------------------------------------------------------
// {{ autocomplete (shared with the key/value table)

#[derive(Clone, Default)]
struct Ac {
    items: Vec<String>,
    sel: usize,
    start: usize,
    caret: usize,
    dismissed: Option<usize>,
}

fn accept(ctx: &egui::Context, text_id: Id, text: &mut String, ac: &Ac, idx: usize) {
    let Some(name) = ac.items.get(idx) else { return };
    if ac.start > text.len() || ac.caret > text.len() || ac.start > ac.caret {
        return;
    }
    let mut end = ac.caret;
    if text[end..].starts_with("}}") {
        end += 2;
    }
    let ins = format!("{name}}}}}");
    text.replace_range(ac.start..end, &ins);
    let c = char_of_byte(text, ac.start + ins.len());
    let mut st = TextEditState::load(ctx, text_id).unwrap_or_default();
    st.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(c))));
    st.store(ctx, text_id);
}

/// Call before showing the text edit. Handles Up/Down/Enter/Tab/Esc while the suggestion list is open.
/// Returns true if it changed the text.
pub(crate) fn ac_pre(ui: &Ui, text_id: Id, text: &mut String) -> bool {
    let key = text_id.with("ac");
    if !ui.memory(|m| m.has_focus(text_id)) {
        return false;
    }
    let Some(mut ac) = ui.data(|d| d.get_temp::<Ac>(key)) else {
        return false;
    };
    if ac.items.is_empty() {
        return false;
    }
    let (down, up, esc, enter, tab) = ui.input_mut(|i| {
        (
            i.consume_key(Modifiers::NONE, Key::ArrowDown),
            i.consume_key(Modifiers::NONE, Key::ArrowUp),
            i.consume_key(Modifiers::NONE, Key::Escape),
            i.consume_key(Modifiers::NONE, Key::Enter),
            i.consume_key(Modifiers::NONE, Key::Tab),
        )
    });
    let mut changed = false;
    if down {
        ac.sel = (ac.sel + 1) % ac.items.len();
    }
    if up {
        ac.sel = (ac.sel + ac.items.len() - 1) % ac.items.len();
    }
    if esc {
        ac.dismissed = Some(ac.start);
        ac.items.clear();
    }
    if enter || tab {
        accept(ui.ctx(), text_id, text, &ac, ac.sel);
        ac.items.clear();
        changed = true;
    }
    ui.data_mut(|d| d.insert_temp(key, ac));
    changed
}

/// Call after showing the text edit. Works out the suggestions at the caret and draws the list.
/// `caret_screen` is the bottom-left of the caret in screen coordinates.
pub(crate) fn ac_post(ui: &Ui, text_id: Id, text: &mut String, names: &[String], caret_screen: Option<Pos2>) -> bool {
    let key = text_id.with("ac");
    let mut ac = ui.data(|d| d.get_temp::<Ac>(key)).unwrap_or_default();
    let focused = ui.memory(|m| m.has_focus(text_id));
    let mut changed = false;
    let q = if focused && !names.is_empty() {
        caret_range(ui.ctx(), text_id).and_then(|r| {
            let caret = byte_of_char(text, r.primary.index.0);
            lex::var_query(text, caret).map(|(s, p)| (s, caret, p.to_owned()))
        })
    } else {
        None
    };
    match q {
        None => {
            if ac.items.is_empty() && ac.dismissed.is_none() {
                return false;
            }
            ui.data_mut(|d| d.remove::<Ac>(key));
            return false;
        }
        Some((start, caret, prefix)) => {
            if ac.dismissed != Some(start) {
                ac.dismissed = None;
                let items: Vec<String> = lex::var_matches(names, &prefix, 8).into_iter().map(str::to_owned).collect();
                if items != ac.items {
                    ac.sel = 0;
                }
                ac.items = items;
            }
            ac.start = start;
            ac.caret = caret;
        }
    }
    if !ac.items.is_empty() {
        if let Some(pos) = caret_screen {
            let mut clicked = None;
            egui::Area::new(text_id.with("ac_area"))
                .order(egui::Order::Foreground)
                .fixed_pos(pos + Vec2::new(0.0, 2.0))
                .show(ui.ctx(), |ui| {
                    Frame::popup(ui.style()).show(ui, |ui| {
                        ui.set_min_width(160.0);
                        for (i, it) in ac.items.iter().enumerate() {
                            let r = ui.selectable_label(i == ac.sel, egui::RichText::new(it).monospace());
                            if r.clicked() {
                                clicked = Some(i);
                            }
                        }
                    });
                });
            if let Some(i) = clicked {
                accept(ui.ctx(), text_id, text, &ac, i);
                ac.items.clear();
                changed = true;
            }
        }
    }
    ui.data_mut(|d| d.insert_temp(key, ac));
    changed
}

// ---------------------------------------------------------------------------------------------
// editor cache

#[derive(Default, Clone)]
struct Cache {
    text: String,
    lang: Option<Lang>,
    dark: bool,
    font_key: u32,
    version: u64,
    base: Vec<Span>,
    pairs: HashMap<usize, usize>,
    var_spans: Vec<VarSpan>,
    var_states: Vec<VarState>,
    job: Option<Arc<LayoutJob>>,
    galley: Option<(u32, u32, u64, Arc<Galley>)>,
    lines: usize,
}

impl Cache {
    /// Bring the cache up to date. Cheap when nothing changed: one string compare and one lookup per variable.
    fn ensure(&mut self, text: &str, lang: Lang, dark: bool, plain: Color32, font: &FontId, vars: Option<&dyn Fn(&str) -> VarState>) {
        let font_key = font.size.to_bits();
        let text_changed = self.text != text || self.lang != Some(lang);
        if text_changed {
            self.text.clear();
            self.text.push_str(text);
            self.lang = Some(lang);
            self.base = lex::tokenize(lang, text);
            self.pairs = if matches!(lang, Lang::Json | Lang::Js | Lang::GraphQl) {
                lex::bracket_pairs(&lex::brackets(text, &self.base))
            } else {
                HashMap::new()
            };
            self.var_spans = if text.contains("{{") { lex::scan_vars(text) } else { Vec::new() };
            self.lines = lex::line_count(text);
        }
        let states: Vec<VarState> = match vars {
            Some(f) => self.var_spans.iter().map(|v| f(v.name(text))).collect(),
            None => Vec::new(),
        };
        let states_changed = states != self.var_states;
        if text_changed || states_changed || self.dark != dark || self.font_key != font_key || self.job.is_none() {
            self.var_states = states;
            self.dark = dark;
            self.font_key = font_key;
            let list: Vec<(usize, usize, bool)> = if vars.is_some() {
                self.var_spans
                    .iter()
                    .zip(&self.var_states)
                    .map(|(v, s)| (v.start, v.end, matches!(s, VarState::Defined(_))))
                    .collect()
            } else {
                Vec::new()
            };
            let spans = lex::overlay_vars(self.base.clone(), &list);
            let pal = palette(dark, plain);
            self.job = Some(Arc::new(build_job(text, &spans, &pal, font)));
            self.version += 1;
        }
    }

    fn galley(&mut self, ui: &Ui, wrap: f32) -> Arc<Galley> {
        let key = (wrap.to_bits(), ui.pixels_per_point().to_bits(), self.version);
        if let Some((a, b, c, g)) = &self.galley {
            if (*a, *b, *c) == key {
                return g.clone();
            }
        }
        let mut job = self.job.as_deref().cloned().unwrap_or_default();
        job.wrap.max_width = wrap;
        let g = ui.fonts_mut(|f| f.layout_job(job));
        self.galley = Some((key.0, key.1, key.2, g.clone()));
        g
    }
}

#[derive(Clone, Default)]
struct EdState {
    init: bool,
    wrap: bool,
    find_open: bool,
    focus_find: bool,
    query: String,
    cur: usize,
    matches: Vec<usize>,
    match_chars: Vec<usize>,
    matches_for: (u64, String),
    goto: Option<usize>,
    hovered: bool,
    error: Option<String>,
}

// ---------------------------------------------------------------------------------------------
// the editor

/// A code editor with line numbers, colours, find and `{{variable}}` chips.
///
/// ```ignore
/// let lookup = |name: &str| match env.get(name) {
///     Some(v) => VarState::Defined(v.clone()),
///     None => VarState::Undefined,
/// };
/// let r = CodeEditor::new("body", &mut text).lang(Lang::Json).vars(&lookup).show(ui);
/// if r.changed() { /* save */ }
/// ```
pub struct CodeEditor<'a> {
    id: Id,
    text: &'a mut String,
    lang: Lang,
    read_only: bool,
    vars: Option<&'a dyn Fn(&str) -> VarState>,
    var_names: &'a [String],
    wrap: bool,
    toolbar: bool,
    height: Option<f32>,
    hint: &'a str,
}

impl<'a> CodeEditor<'a> {
    /// Start an editor. `id` must be unique and stable; `text` is edited in place.
    pub fn new(id: impl Hash + std::fmt::Debug, text: &'a mut String) -> Self {
        CodeEditor {
            id: Id::unique(id),
            text,
            lang: Lang::Text,
            read_only: false,
            vars: None,
            var_names: &[],
            wrap: true,
            toolbar: true,
            height: None,
            hint: "",
        }
    }
    /// Language used for colours and brackets.
    pub fn lang(mut self, lang: Lang) -> Self {
        self.lang = lang;
        self
    }
    /// Allow selecting and copying but not typing.
    pub fn read_only(mut self, ro: bool) -> Self {
        self.read_only = ro;
        self
    }
    /// Turns on `{{variable}}` chips; the closure says whether a name is set and its value.
    pub fn vars(mut self, f: &'a dyn Fn(&str) -> VarState) -> Self {
        self.vars = Some(f);
        self
    }
    /// Names offered when the user types `{{`.
    pub fn var_names(mut self, names: &'a [String]) -> Self {
        self.var_names = names;
        self
    }
    /// Initial state of "Wrap lines" (the user can toggle it; default on).
    pub fn wrap(mut self, wrap: bool) -> Self {
        self.wrap = wrap;
        self
    }
    /// Show the small bar with Format / Wrap lines / Find (default true). Ctrl+F still works without it.
    pub fn toolbar(mut self, on: bool) -> Self {
        self.toolbar = on;
        self
    }
    /// Total height. Default: fill the space that is left.
    pub fn height(mut self, h: f32) -> Self {
        self.height = Some(h);
        self
    }
    /// Grey text shown while the editor is empty.
    pub fn hint(mut self, hint: &'a str) -> Self {
        self.hint = hint;
        self
    }

    /// Draw the editor. The response reports `changed()` when the text was edited (typing, Format, completion).
    pub fn show(self, ui: &mut Ui) -> Response {
        let CodeEditor {
            id,
            text,
            lang,
            read_only,
            vars,
            var_names,
            wrap,
            toolbar,
            height,
            hint,
        } = self;
        let ctx = ui.ctx().clone();
        let dark = ui.visuals().dark_mode;
        let plain = ui.visuals().text_color();
        let font = TextStyle::Monospace.resolve(ui.style());
        let (row_h, char_w) = ui.fonts_mut(|f| (f.row_height(&font), f.glyph_width(&font, '0')));
        let text_id = id.with("text");
        let find_id = id.with("find");

        let mut st: EdState = ui.data_mut(|d| d.remove_temp(id)).unwrap_or_default();
        if !st.init {
            st.init = true;
            st.wrap = wrap;
        }
        let mut cache: Cache = ui.data_mut(|d| d.remove_temp(id.with("cache"))).unwrap_or_default();
        let mut changed = false;

        let focused = ui.memory(|m| m.has_focus(text_id) || m.has_focus(find_id));
        if (focused || st.hovered) && ui.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::F))) {
            st.find_open = true;
            st.focus_find = true;
        }

        let bg = ui.visuals().extreme_bg_color;
        let border = ui.visuals().widgets.noninteractive.bg_stroke;
        let total_h = height.unwrap_or_else(|| ui.available_height().max(120.0));
        let mut resp_out: Option<Response> = None;

        Frame::new().fill(bg).stroke(border).corner_radius(6).show(ui, |ui| {
            ui.set_height(total_h - 2.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            // toolbar
            if toolbar {
                ui.horizontal(|ui| {
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new(lang.label()).small().weak());
                    if let Some(e) = &st.error {
                        ui.label(egui::RichText::new(e).small().color(ui.visuals().error_fg_color));
                    }
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        ui.add_space(4.0);
                        if ui.add(egui::Button::new("Find").frame(false).selected(st.find_open)).clicked() {
                            st.find_open = !st.find_open;
                            st.focus_find = st.find_open;
                        }
                        if ui.add(egui::Button::new("Wrap lines").frame(false).selected(st.wrap)).clicked() {
                            st.wrap = !st.wrap;
                        }
                        if lang == Lang::Json
                            && !read_only
                            && ui
                                .add(egui::Button::new("Format").frame(false))
                                .on_hover_text("Tidy the indentation")
                                .clicked()
                        {
                            match beautify_json(text) {
                                Ok(s) => {
                                    if s != *text {
                                        *text = s;
                                        changed = true;
                                    }
                                    st.error = None;
                                }
                                Err(e) => st.error = Some(format!("Can't format: {e}")),
                            }
                        }
                    });
                });
            }
            // find bar
            if st.find_open {
                ui.horizontal(|ui| {
                    ui.add_space(6.0);
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut st.query)
                            .id(find_id)
                            .hint_text("Find in text")
                            .desired_width(180.0),
                    );
                    if st.focus_find {
                        r.request_focus();
                        st.focus_find = false;
                    }
                    let n = st.matches.len();
                    let label = if st.query.is_empty() {
                        String::new()
                    } else if n == 0 {
                        "No results".to_owned()
                    } else {
                        format!("{} of {}", st.cur.min(n - 1) + 1, n)
                    };
                    ui.label(egui::RichText::new(label).small().weak());
                    let shift = ui.input(|i| i.modifiers.shift);
                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    let prev = ui.add(egui::Button::new("Previous").frame(false)).clicked() || (enter && shift);
                    let next = ui.add(egui::Button::new("Next").frame(false)).clicked() || (enter && !shift);
                    if n > 0 && (prev || next) {
                        st.cur = if next { (st.cur + 1) % n } else { (st.cur + n - 1) % n };
                        st.goto = Some(st.cur);
                    }
                    if enter {
                        r.request_focus();
                    }
                    if r.has_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
                        st.find_open = false;
                    }
                    if ui.add(egui::Button::new("Close").frame(false)).clicked() {
                        st.find_open = false;
                    }
                });
            }

            // Tab key -> two spaces (before the edit sees it)
            if !read_only {
                if ac_pre(ui, text_id, text) {
                    changed = true;
                }
                if ui.memory(|m| m.has_focus(text_id)) && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Tab)) {
                    let (a, b) = match caret_range(&ctx, text_id) {
                        Some(r) => {
                            let [lo, hi] = r.sorted_cursors();
                            (lo.index.0, hi.index.0)
                        }
                        None => (char_of_byte(text, text.len()), char_of_byte(text, text.len())),
                    };
                    let (ba, bb) = (byte_of_char(text, a), byte_of_char(text, b));
                    text.replace_range(ba..bb, "  ");
                    let mut s = TextEditState::load(&ctx, text_id).unwrap_or_default();
                    s.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(a + 2))));
                    s.store(&ctx, text_id);
                    changed = true;
                }
            }

            let digits = cache.lines.max(1).to_string().len().max(2);
            let gutter_w = digits as f32 * char_w + 18.0;
            let inner_h = ui.available_height();
            let wrap_on = st.wrap;
            let sa = egui::ScrollArea::new([!wrap_on, true])
                .id_salt(id.with("scroll"))
                .auto_shrink([false, false])
                .max_height(inner_h);
            sa.show(ui, |ui| {
                // the editor's own sides: a scroll area that only scrolls up and down keeps its
                // parent's clip left and right, which in a dialog is the whole window
                let (left, right) = (ui.max_rect().min.x, ui.max_rect().max.x);
                let view = ui.clip_rect();
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                let text_w = if wrap_on {
                    (ui.available_width() - gutter_w).max(60.0)
                } else {
                    (view.width() - gutter_w).max(60.0)
                };
                let rows = ((inner_h / row_h) as usize).max(3);
                let out = ui
                    .horizontal_top(|ui| {
                        ui.add_space(gutter_w);
                        let mut lay = |ui: &Ui, buf: &dyn TextBuffer, wrap_w: f32| -> Arc<Galley> {
                            cache.ensure(buf.as_str(), lang, dark, plain, &font, vars);
                            cache.galley(ui, if wrap_on { wrap_w } else { f32::INFINITY })
                        };
                        let te = |buf: &mut dyn TextBuffer, lay: &mut dyn FnMut(&Ui, &dyn TextBuffer, f32) -> Arc<Galley>, ui: &mut Ui| {
                            egui::TextEdit::multiline(buf)
                                .id(text_id)
                                .font(TextStyle::Monospace)
                                // padding in the frame: egui 0.38 ignores `.margin()` once a frame is set
                                .frame(Frame::NONE.inner_margin(Margin::symmetric(4, 2)))
                                .desired_width(text_w)
                                .desired_rows(rows)
                                .hint_text(hint)
                                .lock_focus(true)
                                .layouter(lay)
                                .show(ui)
                        };
                        if read_only {
                            let mut r: &str = text.as_str();
                            te(&mut r, &mut lay, ui)
                        } else {
                            te(text, &mut lay, ui)
                        }
                    })
                    .inner;
                let galley = out.galley.clone();
                let gpos = out.galley_pos;
                if out.response.response.changed() {
                    changed = true;
                }
                // make sure the cache matches the final text even if the layouter was not re-run
                let mut clip = ui.clip_rect();
                clip.min.x = clip.min.x.max(left);
                clip.max.x = clip.max.x.min(right);
                let painter = ui.painter().clone();
                let to_screen = |r: Rect| r.translate(gpos.to_vec2());
                let cur_caret = out.cursor_range;

                // current line tint
                if !read_only && out.response.response.has_focus() {
                    if let Some(r) = cur_caret {
                        let rc = to_screen(galley.pos_from_cursor(r.primary));
                        let line = Rect::from_min_max(Pos2::new(clip.min.x + gutter_w, rc.min.y), Pos2::new(clip.max.x, rc.max.y));
                        painter.rect_filled(line, 0.0, ui.visuals().text_color().gamma_multiply(0.05));
                    }
                }
                // bracket matching
                if let Some(r) = cur_caret {
                    if !cache.pairs.is_empty() && r.is_empty() {
                        let cb = byte_of_char(&cache.text, r.primary.index.0);
                        if let Some((a, b)) = lex::match_at_caret(&cache.pairs, cb) {
                            for bi in [a, b] {
                                let ci = char_of_byte(&cache.text, bi);
                                let rc = to_screen(galley.pos_from_cursor(CCursor::new(ci)));
                                let box_ = Rect::from_min_size(rc.min, Vec2::new(char_w, rc.height()));
                                painter.rect_filled(box_, 2.0, Color32::from_rgb(0x22, 0xd3, 0xee).gamma_multiply(0.28));
                                painter.rect_stroke(
                                    box_,
                                    2.0,
                                    egui::Stroke::new(1.0, Color32::from_rgb(0x22, 0xd3, 0xee)),
                                    egui::StrokeKind::Inside,
                                );
                            }
                        }
                    }
                }
                // find: recompute, highlight visible matches, jump
                if st.find_open && !st.query.is_empty() {
                    if st.matches_for.0 != cache.version || st.matches_for.1 != st.query {
                        let first_time = st.matches_for.1 != st.query;
                        st.matches = lex::find_all(&cache.text, &st.query, 3000);
                        let mut chars = Vec::with_capacity(st.matches.len());
                        let (mut pb, mut pc) = (0usize, 0usize);
                        for &m in &st.matches {
                            pc += cache.text[pb..m].chars().count();
                            pb = m;
                            chars.push(pc);
                        }
                        st.match_chars = chars;
                        st.matches_for = (cache.version, st.query.clone());
                        if first_time {
                            st.cur = 0;
                            if !st.matches.is_empty() {
                                st.goto = Some(0);
                            }
                        }
                        st.cur = st.cur.min(st.matches.len().saturating_sub(1));
                    }
                    let qc = st.query.chars().count();
                    let lo = galley.cursor_from_pos(clip.min - gpos).index.0;
                    let hi = galley.cursor_from_pos(clip.max - gpos).index.0 + 1;
                    let first = st.match_chars.partition_point(|&c| c + qc < lo);
                    for (k, &c) in st.match_chars.iter().enumerate().skip(first) {
                        if c > hi {
                            break;
                        }
                        let rc = to_screen(galley.pos_from_cursor(CCursor::new(c)));
                        let box_ = Rect::from_min_size(rc.min, Vec2::new(char_w * qc as f32, rc.height()));
                        let col = if k == st.cur {
                            Color32::from_rgb(0xa7, 0x8b, 0xfa)
                        } else {
                            Color32::from_rgb(0xfc, 0xd3, 0x4d)
                        };
                        painter.rect_filled(box_, 2.0, col.gamma_multiply(if k == st.cur { 0.45 } else { 0.28 }));
                    }
                } else if st.find_open {
                    st.matches.clear();
                    st.match_chars.clear();
                    st.matches_for = (0, String::new());
                }
                if let Some(i) = st.goto.take() {
                    if let (Some(&c), Some(_)) = (st.match_chars.get(i), st.matches.get(i)) {
                        let qc = st.query.chars().count();
                        set_selection(&ctx, text_id, c, c + qc);
                        let rc = to_screen(galley.pos_from_cursor(CCursor::new(c)));
                        ui.scroll_to_rect(rc.expand2(Vec2::new(40.0, 20.0)), Some(Align::Center));
                        ctx.request_repaint();
                    }
                }

                // line numbers (sticky on the left), only the visible rows
                let gx = clip.min.x;
                let gbg = Rect::from_min_max(Pos2::new(gx, clip.min.y), Pos2::new(gx + gutter_w, clip.max.y));
                painter.rect_filled(gbg, 0.0, bg);
                painter.line_segment([gbg.right_top(), gbg.right_bottom()], border);
                let num_col = ui.visuals().weak_text_color();
                let mut line = 1usize;
                let mut at_start = true;
                for pr in &galley.rows {
                    let y = gpos.y + pr.pos.y;
                    if at_start && y + pr.row.size.y >= clip.min.y && y <= clip.max.y {
                        painter.text(
                            Pos2::new(gx + gutter_w - 10.0, y),
                            Align2::RIGHT_TOP,
                            line.to_string(),
                            font.clone(),
                            num_col,
                        );
                    }
                    if y > clip.max.y {
                        break;
                    }
                    at_start = pr.ends_with_newline;
                    if pr.ends_with_newline {
                        line += 1;
                    }
                }

                // variable tooltip
                if !cache.var_spans.is_empty() && out.response.response.hovered() {
                    if let Some(p) = ctx.pointer_hover_pos() {
                        let ci = galley.cursor_from_pos(p - gpos).index.0;
                        let bi = byte_of_char(&cache.text, ci);
                        if let Some((k, v)) = cache.var_spans.iter().enumerate().find(|(_, v)| bi >= v.start && bi < v.end) {
                            let a = to_screen(galley.pos_from_cursor(CCursor::new(char_of_byte(&cache.text, v.start))));
                            let z = to_screen(galley.pos_from_cursor(CCursor::new(char_of_byte(&cache.text, v.end))));
                            if (a.min.y - p.y).abs() < row_h && p.x >= a.min.x && (p.x <= z.min.x || z.min.y > a.min.y) {
                                var_tooltip(
                                    &ctx,
                                    ui.layer_id(),
                                    text_id.with("vtip"),
                                    v.name(&cache.text),
                                    cache.var_states.get(k),
                                );
                            }
                        }
                    }
                }
                // caret-anchored suggestions
                if !read_only && !var_names.is_empty() {
                    let caret = cur_caret.map(|r| to_screen(galley.pos_from_cursor(r.primary)).left_bottom());
                    if ac_post(ui, text_id, text, var_names, caret) {
                        changed = true;
                    }
                }
                st.hovered = out.response.response.hovered();
                resp_out = Some(out.response.response);
            });
        });
        ui.data_mut(|d| {
            d.insert_temp(id, st);
            d.insert_temp(id.with("cache"), cache);
        });
        let mut r = resp_out.unwrap_or_else(|| ui.allocate_response(Vec2::ZERO, Sense::hover()));
        if changed {
            r.mark_changed();
        }
        r
    }
}

/// The body of a variable's hover card: scope badge and name, value, scope, copy button.
fn var_card(ui: &mut Ui, name: &str, state: Option<&VarState>, copy: bool) {
    use apiferry_core::resolve::VarScope;
    let pal = crate::theme::p();
    ui.set_max_width(320.0);
    let (letter, scope, color) = match state {
        Some(VarState::Defined(i)) => match i.scope {
            VarScope::Environment => ("E", "Environment", pal.accent),
            VarScope::Collection => ("C", "Collection", pal.accent2),
            VarScope::Global => ("G", "Global", pal.warn),
            VarScope::Vault => ("V", "Vault", pal.warn),
            VarScope::Dynamic => ("D", "Dynamic (made up at send time)", pal.ok),
        },
        _ => ("?", "Not found", pal.err),
    };
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
        ui.painter().rect_filled(r, 4.0, color.gamma_multiply(0.25));
        ui.painter()
            .text(r.center(), egui::Align2::CENTER_CENTER, letter, FontId::proportional(11.0), color);
        ui.label(egui::RichText::new(name).monospace().strong());
    });
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("Scope").color(pal.text_weak).small());
        ui.label(
            egui::RichText::new(scope)
                .color(if letter == "?" { pal.err } else { pal.text })
                .small(),
        );
    });
    if let Some(VarState::Defined(i)) = state {
        // as in Postman: an environment variable shows its shared value and this device's one
        match &i.initial {
            Some(initial) => {
                value_row(ui, "Initial", initial, i.secret, "Shared with the team", copy);
                value_row(
                    ui,
                    "Current",
                    &i.value,
                    i.secret,
                    "On this device only; requests use this one",
                    copy,
                );
            }
            None => value_row(ui, "Value", &i.value, i.secret, "", copy),
        }
    }
}

/// One value line of the hover card: label, value (dots for a secret) and a copy button.
fn value_row(ui: &mut Ui, label: &str, value: &str, secret: bool, hint: &str, copy: bool) {
    let pal = crate::theme::p();
    let shown: String = if value.is_empty() {
        "(empty)".into()
    } else if secret {
        "\u{2022}".repeat(8)
    } else if value.chars().count() > 200 {
        format!("{}...", value.chars().take(200).collect::<String>())
    } else {
        value.to_string()
    };
    ui.horizontal(|ui| {
        let l = ui.add_sized(
            [52.0, 18.0],
            egui::Label::new(egui::RichText::new(label).color(pal.text_weak).small()),
        );
        if !hint.is_empty() {
            l.on_hover_text(hint);
        }
        ui.label(
            egui::RichText::new(shown)
                .monospace()
                .color(if value.is_empty() { pal.text_faint } else { pal.text }),
        );
        // a secret stays hidden on screen but can still be copied, as in Postman
        if copy && !value.is_empty() {
            crate::ui::copy_icon(ui, ("value", label), &format!("Copy the {} value", label.to_lowercase()), || {
                value.to_string()
            });
        }
    });
}

/// A short-lived hover card for a `{{variable}}` (read-only editors).
pub(crate) fn var_tooltip(ctx: &egui::Context, layer: egui::LayerId, id: Id, name: &str, state: Option<&VarState>) {
    egui::Tooltip::always_open(ctx.clone(), layer, id, egui::PopupAnchor::Pointer).show(|ui| var_card(ui, name, state, false));
}

/// Postman-style hover for the `{{variable}}` under the pointer in a single-line edit. The card
/// opens under the token and stays while the pointer is over the token or the card, so its copy
/// button can be clicked.
pub(crate) fn var_hover(ui: &Ui, out: &egui::text_edit::TextEditOutput, text: &str, vars: &dyn Fn(&str) -> VarState) {
    let ctx = ui.ctx();
    let id = out.response.id.with("var-hover");
    // (token rect on screen, name, card rect of the last frame)
    let prev: Option<(Rect, String, Rect)> = ctx.data(|d| d.get_temp::<Option<(Rect, String, Rect)>>(id)).flatten();
    let ptr = ctx.pointer_hover_pos();
    let hit = ptr.filter(|_| out.response.hovered()).and_then(|p| {
        let bi = byte_of_char(text, out.galley.cursor_from_pos(p - out.galley_pos).index.0);
        let (s, e, name) = apiferry_core::resolve::var_token_at(text, bi)?;
        let a = out.galley.pos_from_cursor(CCursor::new(char_of_byte(text, s)));
        let z = out.galley.pos_from_cursor(CCursor::new(char_of_byte(text, e)));
        let r = Rect::from_min_max(a.min, z.max).translate(out.galley_pos.to_vec2());
        // the cursor snaps to the nearest char: only count the pointer actually on the token
        r.expand2(Vec2::new(0.0, 2.0)).contains(p).then_some((r, name))
    });
    let keep = |p: Pos2, (tok, _, card): &(Rect, String, Rect)| tok.union(*card).expand(2.0).contains(p);
    let cur = match (hit, prev) {
        (Some((r, n)), old) => Some((r, n, old.map(|o| o.2).unwrap_or(Rect::NOTHING))),
        (None, Some(old)) if ptr.is_some_and(|p| keep(p, &old)) => Some(old),
        _ => None,
    };
    let Some((tok, name, _)) = cur else {
        ctx.data_mut(|d| d.insert_temp(id, None::<(Rect, String, Rect)>));
        return;
    };
    let state = vars(&name);
    let pal = crate::theme::p();
    let area = egui::Area::new(id.with("card"))
        .order(egui::Order::Tooltip)
        .fixed_pos(tok.left_bottom())
        .constrain(true)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style())
                .fill(pal.raised)
                .stroke(egui::Stroke::new(1.0, pal.border_strong))
                .show(ui, |ui| var_card(ui, &name, Some(&state), true));
        });
    ctx.data_mut(|d| d.insert_temp(id, Some((tok, name, area.response.rect))));
}

// ---------------------------------------------------------------------------------------------
// big read-only text

struct Seg {
    start: u32,
    end: u32,
    /// 1-based line number; `CONT` bit set when this row continues a very long line.
    line: u32,
}
const CONT: u32 = 1 << 31;
const CHUNK: usize = 1500;

struct LargeIndex {
    key: (usize, usize, u64, usize),
    segs: Vec<Seg>,
    max_cols: usize,
    lines: usize,
}

pub(crate) fn sample_hash(t: &str) -> u64 {
    let b = t.as_bytes();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    b.len().hash(&mut h);
    for off in [0, b.len() / 2, b.len().saturating_sub(256)] {
        b[off.min(b.len())..(off + 256).min(b.len())].hash(&mut h);
    }
    h.finish()
}

/// Split into display rows once. Lines longer than `CHUNK` bytes continue on extra rows so a
/// single minified 10 MB line stays cheap to draw. With `cols` > 0 (wrapping) lines break every
/// `cols` characters instead, so each row has the same height.
fn index_lines(text: &str, cols: usize) -> LargeIndex {
    let mut segs = Vec::with_capacity(text.len() / 40 + 1);
    let mut max_cols = 0;
    let mut lines = 0;
    let mut pos = 0;
    for l in text.split('\n') {
        lines += 1;
        let end_line = pos + l.len();
        let l_trim_end = if l.ends_with('\r') { end_line - 1 } else { end_line };
        let mut s = pos;
        let mut first = true;
        loop {
            let mut e = if cols > 0 {
                text[s..l_trim_end].char_indices().nth(cols).map_or(l_trim_end, |(o, _)| s + o)
            } else {
                (s + CHUNK).min(l_trim_end)
            };
            while e < l_trim_end && !text.is_char_boundary(e) {
                e -= 1;
            }
            segs.push(Seg {
                start: s as u32,
                end: e as u32,
                line: lines as u32 | if first { 0 } else { CONT },
            });
            max_cols = max_cols.max(e - s);
            first = false;
            s = e;
            if s >= l_trim_end {
                break;
            }
        }
        pos = end_line + 1;
    }
    LargeIndex {
        key: (text.as_ptr() as usize, text.len(), sample_hash(text), cols),
        segs,
        max_cols,
        lines,
    }
}

#[derive(Clone, Default)]
struct LargeSel {
    anchor: Option<u32>,
    range: Option<(u32, u32)>,
}

/// The find bar's state for [`view_large_with`]: the viewer fills `count` and obeys `jump`.
#[derive(Clone, Default)]
pub struct Find {
    pub open: bool,
    pub query: String,
    /// The current match (0-based).
    pub cur: usize,
    /// How many matches the last frame found.
    pub count: usize,
    /// Scroll to the current match on the next frame.
    pub jump: bool,
    /// Put the cursor in the box on the next frame.
    pub focus: bool,
}

type Hits = Arc<Vec<(u32, u32)>>;

/// Case-insensitive (ASCII) matches of `q` in `text`, as byte ranges; capped so a one-letter search
/// in a huge body stays cheap.
fn find_all(text: &str, q: &str) -> Vec<(u32, u32)> {
    if q.is_empty() {
        return vec![];
    }
    let (t, q) = (text.to_ascii_lowercase(), q.to_ascii_lowercase());
    t.match_indices(&q)
        .take(20_000)
        .map(|(i, m)| (i as u32, (i + m.len()) as u32))
        .collect()
}

/// Mark `hits` (byte ranges of the job's text; true = the current match) with a background by
/// splitting the layout sections they cross.
fn mark(job: &mut LayoutJob, hits: &[(usize, usize, bool)]) {
    let pal = crate::theme::p();
    let old = std::mem::take(&mut job.sections);
    for sec in old {
        let (a, b): (usize, usize) = (sec.byte_range.start.into(), sec.byte_range.end.into());
        let (mut at, mut lead) = (a, sec.leading_space);
        let mut put = |from: usize, to: usize, hit: Option<bool>| {
            if from >= to {
                return;
            }
            let mut format = sec.format.clone();
            match hit {
                Some(true) => (format.background, format.color) = (pal.accent, pal.on_accent),
                Some(false) => format.background = pal.accent.gamma_multiply(0.4),
                None => {}
            }
            job.sections.push(egui::text::LayoutSection {
                leading_space: std::mem::take(&mut lead),
                byte_range: from.into()..to.into(),
                format,
                ..sec.clone()
            });
        };
        for h in hits.iter().filter(|h| h.0 < b && h.1 > a) {
            let (hs, he) = (h.0.max(at), h.1.min(b));
            put(at, hs, None);
            put(hs, he, Some(h.2));
            at = he;
        }
        put(at, b, None);
    }
}

pub fn view_large(ui: &mut Ui, id: impl Hash + std::fmt::Debug, text: &str, lang: Lang) {
    view_large_with(ui, id, text, lang, false, None);
}

/// Read-only viewer for big text (responses up to many MB). Lines are indexed once per text; each
/// frame draws and colours only the visible rows. Text can be selected and copied with the mouse
/// (within what is on screen), click line numbers to select whole lines (Shift extends, Ctrl+C copies),
/// and "Copy all" copies everything.
///
/// ```ignore
/// view_large(ui, "resp-body", &response_text, Lang::Json);
/// ```
pub fn view_large_with(ui: &mut Ui, id: impl Hash + std::fmt::Debug, text: &str, lang: Lang, wrap: bool, mut find: Option<&mut Find>) {
    let id = Id::unique(id);
    let ctx = ui.ctx().clone();
    let dark = ui.visuals().dark_mode;
    let plain = ui.visuals().text_color();
    let font = TextStyle::Monospace.resolve(ui.style());
    let (row_h, char_w) = ui.fonts_mut(|f| (f.row_height(&font), f.glyph_width(&font, '0')));
    let pal = palette(dark, plain);

    let prev: Option<Arc<LargeIndex>> = ui.data(|d| d.get_temp(id));
    // wrapping: characters per row, from the gutter of the previous frame
    let cols = if wrap {
        let digits = prev.as_ref().map_or(3, |i| i.lines.to_string().len()).max(2);
        let w = ui.available_width() - digits as f32 * char_w - 18.0 - 6.0 - 30.0;
        ((w / char_w) as usize).max(10)
    } else {
        0
    };
    let key = (text.as_ptr() as usize, text.len(), sample_hash(text), cols);
    let idx: Arc<LargeIndex> = match prev {
        Some(i) if i.key == key => i,
        _ => {
            let i = Arc::new(index_lines(text, cols));
            ui.data_mut(|d| d.insert_temp(id, i.clone()));
            i
        }
    };
    let mut sel: LargeSel = ui.data(|d| d.get_temp(id.with("sel"))).unwrap_or_default();
    let hits: Hits = match find.as_deref().filter(|f| f.open && !f.query.is_empty()) {
        None => Hits::default(),
        Some(f) => {
            // text identity only: wrap width (cols) changes layout, not the matches
            let hk = (f.query.clone(), (key.0, key.1, key.2));
            match ui.data(|d| d.get_temp::<(Hits, (String, (usize, usize, u64)))>(id.with("hits"))) {
                Some((h, k)) if k == hk => h,
                _ => {
                    let h = Arc::new(find_all(text, &f.query));
                    ui.data_mut(|d| d.insert_temp(id.with("hits"), (h.clone(), hk)));
                    h
                }
            }
        }
    };
    let mut cur = 0;
    let mut scroll_to: Option<usize> = None;
    if let Some(f) = &mut find {
        f.count = hits.len();
        f.cur = f.cur.min(hits.len().saturating_sub(1));
        cur = f.cur;
        if f.jump && !hits.is_empty() {
            let m = hits[cur].0;
            scroll_to = Some(idx.segs.partition_point(|s| s.start <= m).saturating_sub(1));
        }
        f.jump = false;
    }

    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(format!("{} lines, {}", idx.lines, human_size(text.len())))
                .small()
                .weak(),
        );
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            if ui.add(egui::Button::new("Copy all").frame(false)).clicked() {
                ui.ctx().copy_text(text.to_owned());
            }
            // "Copied …" for a moment after a double-click or right-click copy
            if let Some((what, at)) = ui.data(|d| d.get_temp::<(String, f64)>(id.with("copied"))) {
                let now = ui.input(|i| i.time);
                if now - at < 2.0 {
                    ui.label(
                        egui::RichText::new(format!("Copied {what}"))
                            .small()
                            .color(ui.visuals().hyperlink_color),
                    );
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(300));
                }
            }
        });
    });
    let copied = |ctx: &egui::Context, value: String, what: String| {
        ctx.copy_text(value);
        let now = ctx.input(|i| i.time);
        ctx.data_mut(|d| d.insert_temp(id.with("copied"), (what, now)));
    };

    let digits = idx.lines.to_string().len().max(2);
    let gw = digits as f32 * char_w + 18.0;
    let total_w = if wrap { 0.0 } else { gw + idx.max_cols as f32 * char_w + 24.0 };
    let n = idx.segs.len();
    let mut gutter_clicked = false;
    let mut area = if wrap {
        egui::ScrollArea::vertical()
    } else {
        egui::ScrollArea::both()
    };
    area = area.id_salt(id.with("sa")).auto_shrink([false, false]);
    if let Some(r) = scroll_to {
        let seg = &idx.segs[r];
        let col = text[seg.start as usize..hits[cur].0 as usize].chars().count();
        area = area.vertical_scroll_offset((r as f32 * row_h - ui.available_height() / 2.0).max(0.0));
        if !wrap {
            area = area.horizontal_scroll_offset((col as f32 * char_w - ui.available_width() / 2.0).max(0.0));
        }
    }
    // show_rows works out which rows fit using row_h plus the item gap, so the gap must be 0
    // before it is called (setting it inside left a blank strip under the last visible line)
    let gap = ui.spacing().item_spacing.y;
    ui.spacing_mut().item_spacing.y = 0.0;
    let out = area.show_rows(ui, row_h, n, |ui, range| {
        let w = total_w.max(ui.available_width());
        let num_col = ui.visuals().weak_text_color();
        let sel_bg = Color32::from_rgb(0x22, 0xd3, 0xee).gamma_multiply(0.16);
        for i in range {
            let seg = &idx.segs[i];
            let (rect, _) = ui.allocate_exact_size(Vec2::new(w, row_h), Sense::hover());
            let lineno = seg.line & !CONT;
            let selected = sel.range.is_some_and(|(a, b)| lineno >= a && lineno <= b);
            if selected {
                ui.painter().rect_filled(rect, 0.0, sel_bg);
            }
            let g = Rect::from_min_size(rect.min, Vec2::new(gw, row_h));
            let gr = ui.interact(g, id.with(("g", i)), Sense::click());
            if seg.line & CONT == 0 {
                ui.painter().text(
                    Pos2::new(g.max.x - 10.0, g.min.y),
                    Align2::RIGHT_TOP,
                    lineno.to_string(),
                    font.clone(),
                    num_col,
                );
            }
            if gr.clicked() {
                gutter_clicked = true;
                let shift = ui.input(|i| i.modifiers.shift);
                match (shift, sel.anchor) {
                    (true, Some(a)) => sel.range = Some((a.min(lineno), a.max(lineno))),
                    _ => {
                        sel.anchor = Some(lineno);
                        sel.range = Some((lineno, lineno));
                    }
                }
            }
            if gr.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let slice = &text[seg.start as usize..seg.end as usize];
            let spans = lex::tokenize(lang, slice);
            let mut job = build_job(slice, &spans, &pal, &font);
            job.wrap.max_width = f32::INFINITY;
            if !hits.is_empty() {
                let first = hits.partition_point(|m| m.1 <= seg.start);
                let marks: Vec<_> = (first..hits.len())
                    .take_while(|&k| hits[k].0 < seg.end)
                    .map(|k| {
                        let (a, b) = (hits[k].0.max(seg.start), hits[k].1.min(seg.end));
                        ((a - seg.start) as usize, (b - seg.start) as usize, k == cur)
                    })
                    .collect();
                mark(&mut job, &marks);
            }
            let tr = Rect::from_min_max(Pos2::new(rect.min.x + gw + 6.0, rect.min.y), rect.max);
            // left-aligned in its row (`ui.put` would centre a short line in the panel)
            let row = egui::UiBuilder::new()
                .max_rect(tr)
                .layout(egui::Layout::left_to_right(egui::Align::Center));
            let galley = ui.fonts_mut(|f| f.layout_job(job));
            let lr = ui
                .scope_builder(row, |ui| ui.add(egui::Label::new(galley.clone()).selectable(true).extend()))
                .inner;
            // the JSON value under the pointer: a whole string (a token keeps its dots and dashes)
            let value_at = |pos: Option<Pos2>| -> Option<String> {
                let pos = pos?;
                let ci = galley.cursor_from_pos(pos - lr.rect.min).index.0;
                let local = slice.char_indices().nth(ci).map(|(b, _)| b).unwrap_or(slice.len());
                json_value_at(text, seg.start as usize + local)
            };
            if lr.double_clicked() && lang == Lang::Json {
                if let Some(v) = value_at(ctx.pointer_interact_pos()) {
                    let what = describe(&v);
                    copied(&ctx, v, what);
                }
            }
            if lr.secondary_clicked() {
                let v = if lang == Lang::Json {
                    value_at(ctx.pointer_interact_pos())
                } else {
                    None
                };
                ui.data_mut(|d| d.insert_temp(id.with("menu"), (i, v)));
            }
            lr.context_menu(|ui| {
                let (at, v) = ui
                    .data(|d| d.get_temp::<(usize, Option<String>)>(id.with("menu")))
                    .unwrap_or((i, None));
                if at != i {
                    return;
                }
                if let Some(v) = v {
                    if ui.button("Copy value").clicked() {
                        let what = describe(&v);
                        copied(ui.ctx(), v, what);
                        ui.close();
                    }
                }
                if ui.button("Copy line").clicked() {
                    let ls = text[..seg.start as usize].rfind('\n').map_or(0, |p| p + 1);
                    let le = text[seg.start as usize..].find('\n').map_or(text.len(), |p| p + seg.start as usize);
                    copied(ui.ctx(), text[ls..le].trim().to_owned(), "line".into());
                    ui.close();
                }
                if ui.button("Copy all").clicked() {
                    copied(ui.ctx(), text.to_owned(), "all".into());
                    ui.close();
                }
            });
        }
    });
    ui.spacing_mut().item_spacing.y = gap;
    // clicking in the text clears the line selection
    if !gutter_clicked && ctx.input(|i| i.pointer.any_pressed()) && ctx.pointer_interact_pos().is_some_and(|p| out.inner_rect.contains(p)) {
        sel = LargeSel::default();
    }
    if let Some((a, b)) = sel.range {
        if ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy))) {
            let first = idx.segs.partition_point(|s| (s.line & !CONT) < a);
            let last = idx.segs.partition_point(|s| (s.line & !CONT) <= b);
            if first < last {
                let s = idx.segs[first].start as usize;
                let e = idx.segs[last - 1].end as usize;
                ctx.copy_text(text[s..e].to_owned());
            }
        }
    }
    ui.data_mut(|d| d.insert_temp(id.with("sel"), sel));
}

/// "value (312 characters)" for the little note after a copy.
fn describe(v: &str) -> String {
    let n = v.chars().count();
    if n > 24 {
        format!("value ({n} characters)")
    } else {
        format!("\"{v}\"")
    }
}

/// The JSON value at byte `at` of `text`: the whole string it is in (without the quotes,
/// escapes undone), or the number / true / false / null there. Stays within the line, so it is
/// quick on any size of body. `None` on punctuation, keys' colons and empty space.
fn json_value_at(text: &str, at: usize) -> Option<String> {
    let at = at.min(text.len());
    let ls = text[..at].rfind('\n').map_or(0, |p| p + 1);
    let le = text[at..].find('\n').map_or(text.len(), |p| p + at);
    let line = &text[ls..le];
    let rel = at - ls;
    // strings on the line, as byte ranges including their quotes
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'"' {
            let start = i;
            i += 1;
            while i < b.len() && b[i] != b'"' {
                i += if b[i] == b'\\' { 2 } else { 1 };
            }
            let end = (i + 1).min(b.len());
            if rel >= start && rel < end {
                let lit = &line[start..end];
                return Some(serde_json::from_str::<String>(lit).unwrap_or_else(|_| lit.trim_matches('"').to_string()));
            }
        }
        i += 1;
    }
    // a bare value: digits, minus, dot, e, letters of true/false/null
    let is_part = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '+' | '.');
    let s = line[..rel].rfind(|c: char| !is_part(c)).map_or(0, |p| p + 1);
    let e = line[rel..].find(|c: char| !is_part(c)).map_or(line.len(), |p| p + rel);
    let word = &line[s..e];
    (!word.is_empty() && (word.parse::<f64>().is_ok() || matches!(word, "true" | "false" | "null"))).then(|| word.to_string())
}

fn human_size(n: usize) -> String {
    if n < 1024 {
        format!("{n} B")
    } else if n < 1024 * 1024 {
        format!("{:.1} KB", n as f64 / 1024.0)
    } else {
        format!("{:.1} MB", n as f64 / 1048576.0)
    }
}

#[cfg(test)]
mod value_tests {
    use super::json_value_at;

    #[test]
    fn whole_token_and_scalars() {
        let t = "{\n  \"access\": \"eyJh.bGci-Oi_J9.x\",\n  \"n\": -12.5e3,\n  \"ok\": true,\n  \"q\": \"a\\\"b\"\n}";
        let at = |needle: &str| t.find(needle).unwrap() + 1;
        assert_eq!(json_value_at(t, at("bGci")).as_deref(), Some("eyJh.bGci-Oi_J9.x"));
        assert_eq!(json_value_at(t, at("access")).as_deref(), Some("access"));
        assert_eq!(json_value_at(t, at("12.5")).as_deref(), Some("-12.5e3"));
        assert_eq!(json_value_at(t, at("true")).as_deref(), Some("true"));
        assert_eq!(json_value_at(t, at("a\\")).as_deref(), Some("a\"b"));
        assert_eq!(json_value_at(t, 0), None);
    }
}
