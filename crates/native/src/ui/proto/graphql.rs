//! The GraphQL body editor, as in Postman: the query (fields and arguments suggested from the
//! schema as you type; Ctrl+Space shows every suggestion), the variables (JSON), and the schema
//! explorer beside them: types and fields as a tree, searchable, where a click on a field puts
//! it into the query (a whole query when the editor is empty).
use crate::proto::graphql::{self as gq, GqlState, Row};
use crate::theme::{self, p};
use crate::ui;
use crate::widgets::{CodeEditor, Lang, VarState};
use apiferry_core::graphql::Schema;
use eframe::egui::{
    self,
    text::{CCursor, CCursorRange},
    text_edit::TextEditState,
    vec2, Key, Modifiers, Rect, RichText, Sense, Ui,
};

/// The query editor's text id (the code editor's own id for `("gql", key)`).
fn query_id(key: u64) -> egui::Id {
    egui::Id::unique(("gql", key)).with("text")
}

fn caret(ctx: &egui::Context, id: egui::Id) -> Option<usize> {
    TextEditState::load(ctx, id)?.cursor.char_range().map(|r| r.primary.index.0)
}

fn set_caret(ctx: &egui::Context, id: egui::Id, at: usize) {
    let mut s = TextEditState::load(ctx, id).unwrap_or_default();
    s.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(at))));
    s.store(ctx, id);
    ctx.memory_mut(|m| m.request_focus(id));
}

/// Draw the editor. True when the query or the variables changed.
pub fn editor(
    ui: &mut Ui,
    key: u64,
    query: &mut String,
    variables: &mut String,
    g: &mut GqlState,
    lookup: &dyn Fn(&str) -> VarState,
    names: &[String],
) -> bool {
    let mut changed = false;
    let area = ui.available_rect_before_wrap();
    let explorer_w = if g.explorer_hidden {
        0.0
    } else {
        (area.width() * 0.34).clamp(220.0, 360.0)
    };
    let left = Rect::from_min_max(
        area.min,
        egui::pos2(area.max.x - explorer_w - if explorer_w > 0.0 { 10.0 } else { 0.0 }, area.max.y),
    );
    let mut lu = ui.new_child(egui::UiBuilder::new().max_rect(left).id_salt(("gql-left", key)));
    // keep the editors' full-width paint (the current line) out of the explorer
    lu.set_clip_rect(left.intersect(ui.clip_rect()));
    lu.horizontal(|ui| {
        ui.label(RichText::new("Query").color(p().text_weak).small());
        schema_status(ui, g);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let tip = if g.explorer_hidden { "Show the schema" } else { "Hide the schema" };
            if ui::icon_button(ui, "pane-right", tip).clicked() {
                g.explorer_hidden = !g.explorer_hidden;
            }
        });
    });
    let qh = ((left.height() - 60.0) * 0.62).max(120.0);
    let qid = query_id(key);
    if let Some((text, at)) = g.pending_insert.take() {
        *query = text;
        set_caret(lu.ctx(), qid, at);
        changed = true;
    }
    changed |= keys_before(&lu, qid, query, g);
    let forced = lu.memory(|m| m.has_focus(qid)) && lu.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Space));
    let r = CodeEditor::new(("gql", key), query)
        .lang(Lang::GraphQl)
        .vars(lookup)
        .var_names(names)
        .height(qh)
        .hint("query {\n  ...\n}")
        .show(&mut lu);
    changed |= r.changed();
    let focused = lu.memory(|m| m.has_focus(qid));
    g.got_focus |= focused && !g.had_focus;
    g.had_focus = focused;
    suggestions_after(&lu, qid, query, g, r.changed(), forced, &mut changed);
    lu.add_space(6.0);
    lu.label(RichText::new("GraphQL Variables").color(p().text_weak).small());
    changed |= CodeEditor::new(("gqlvars", key), variables)
        .lang(Lang::Json)
        .vars(lookup)
        .var_names(names)
        .hint("{ \"id\": 1 }")
        .show(&mut lu)
        .changed();
    if explorer_w > 0.0 {
        let right = Rect::from_min_max(egui::pos2(area.max.x - explorer_w, area.min.y), area.max);
        let mut ru = ui.new_child(egui::UiBuilder::new().max_rect(right).id_salt(("gql-right", key)));
        ui.painter()
            .vline(right.min.x - 5.0, right.y_range(), egui::Stroke::new(1.0, p().border));
        if let Some((text, at)) = explorer(&mut ru, key, g, query, qid) {
            *query = text;
            set_caret(ui.ctx(), qid, at);
            changed = true;
        }
    }
    ui.allocate_rect(area, Sense::hover());
    changed
}

fn schema_status(ui: &mut Ui, g: &mut GqlState) {
    if g.loading {
        ui.label(RichText::new("Reading the schema…").color(p().text_faint).small());
    } else if !g.error.is_empty() {
        ui.label(RichText::new("Schema not available").color(p().err).small())
            .on_hover_text(&g.error);
        if ui::link(ui, "Try again").clicked() {
            g.want_fetch = true;
        }
    } else if let Some(s) = &g.schema {
        ui.label(
            RichText::new(format!("Schema: {} types", s.types.len()))
                .color(p().text_faint)
                .small(),
        );
        if ui::link(ui, "Refresh").on_hover_text("Fetch the schema again").clicked() {
            g.want_fetch = true;
        }
    } else if ui::link(ui, "Fetch schema")
        .on_hover_text("Ask the server for its schema (introspection)")
        .clicked()
    {
        g.want_fetch = true;
    }
}

/// While the suggestion list is open: arrows move, Enter or Tab take one, Escape closes it.
/// Runs before the editor so it doesn't see these keys.
fn keys_before(ui: &Ui, qid: egui::Id, query: &mut String, g: &mut GqlState) -> bool {
    if !g.suggest.open || g.suggest.items.is_empty() || !ui.memory(|m| m.has_focus(qid)) {
        return false;
    }
    let (down, up, esc, take) = ui.input_mut(|i| {
        (
            i.consume_key(Modifiers::NONE, Key::ArrowDown),
            i.consume_key(Modifiers::NONE, Key::ArrowUp),
            i.consume_key(Modifiers::NONE, Key::Escape),
            i.consume_key(Modifiers::NONE, Key::Enter) | i.consume_key(Modifiers::NONE, Key::Tab),
        )
    });
    let n = g.suggest.items.len();
    if down {
        g.suggest.sel = (g.suggest.sel + 1) % n;
    }
    if up {
        g.suggest.sel = (g.suggest.sel + n - 1) % n;
    }
    if esc {
        g.suggest.open = false;
    }
    if take {
        return accept(ui.ctx(), qid, query, g, g.suggest.sel);
    }
    false
}

fn accept(ctx: &egui::Context, qid: egui::Id, query: &mut String, g: &mut GqlState, i: usize) -> bool {
    let Some(item) = g.suggest.items.get(i) else { return false };
    let at = caret(ctx, qid).unwrap_or_else(|| query.chars().count());
    let (text, c) = gq::accept(query, at, g.suggest.word, &item.label);
    *query = text;
    set_caret(ctx, qid, c);
    g.suggest.open = false;
    true
}

/// Work out the suggestions after typing, and draw the list under the caret.
fn suggestions_after(ui: &Ui, qid: egui::Id, query: &mut String, g: &mut GqlState, typed: bool, forced: bool, changed: &mut bool) {
    let ctx = ui.ctx().clone();
    let popup_id = qid.with("suggest-rect");
    let focused = ui.memory(|m| m.has_focus(qid));
    let over_popup = ctx
        .data(|d| d.get_temp::<Rect>(popup_id))
        .zip(ctx.pointer_latest_pos())
        .is_some_and(|(r, pos)| r.contains(pos));
    if !focused && !over_popup {
        g.suggest.open = false;
    }
    if focused && (typed || forced) {
        refresh(&ctx, qid, query, g, forced);
    }
    if !g.suggest.open || g.suggest.items.is_empty() {
        ctx.data_mut(|d| d.remove::<Rect>(popup_id));
        return;
    }
    let anchor = ctx
        .output(|o| o.ime.as_ref().map(|i| i.cursor_rect))
        .map(|r| r.left_bottom())
        .unwrap_or_else(|| ui.min_rect().left_bottom());
    let mut picked = None;
    let area = egui::Area::new(qid.with("suggest"))
        .order(egui::Order::Foreground)
        .fixed_pos(anchor + vec2(0.0, 4.0))
        .show(&ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_min_width(240.0);
                egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                    for (i, s) in g.suggest.items.iter().enumerate() {
                        let sel = i == g.suggest.sel;
                        let r = ui.horizontal(|ui| {
                            let l = ui.selectable_label(sel, RichText::new(&s.label).font(theme::mono(12.5)).color(p().text));
                            ui.label(RichText::new(&s.detail).font(theme::mono(11.5)).color(p().text_faint));
                            l
                        });
                        if sel {
                            r.inner.scroll_to_me(None);
                        }
                        if r.inner.clicked() {
                            picked = Some(i);
                        }
                    }
                });
            });
        });
    ctx.data_mut(|d| d.insert_temp(popup_id, area.response.rect));
    if let Some(i) = picked {
        *changed |= accept(&ctx, qid, query, g, i);
    }
}

fn refresh(ctx: &egui::Context, qid: egui::Id, query: &str, g: &mut GqlState, forced: bool) {
    let Some(schema) = g.schema.clone() else {
        g.suggest.open = false;
        return;
    };
    let at = caret(ctx, qid).unwrap_or_else(|| query.chars().count());
    let byte = query.char_indices().nth(at).map(|(i, _)| i).unwrap_or(query.len());
    let before = &query[..byte];
    if crate::widgets::lex::var_query(query, byte).is_some() {
        g.suggest.open = false; // typing a {{variable}}: the editor suggests those
        return;
    }
    let (word, items) = schema.complete(before);
    let trigger = word > 0 || matches!(before.trim_end().chars().last(), Some('{' | '(' | ','));
    g.suggest.open = !items.is_empty() && (forced || trigger);
    g.suggest.items = items;
    g.suggest.word = word;
    g.suggest.sel = 0;
}

/// The schema tree. Returns the new query text and caret when a field was clicked.
fn explorer(ui: &mut Ui, key: u64, g: &mut GqlState, query: &str, qid: egui::Id) -> Option<(String, usize)> {
    ui.horizontal(|ui| {
        ui.label(RichText::new("Schema").color(p().text).strong());
        ui.add(
            egui::TextEdit::singleline(&mut g.filter)
                .hint_text("Search fields")
                .desired_width(f32::INFINITY),
        );
    });
    ui.add_space(4.0);
    let Some(schema) = g.schema.clone() else {
        ui.add_space(12.0);
        let (title, hint) = if g.loading {
            ("Reading the schema…", "")
        } else if !g.error.is_empty() {
            ("The schema could not be read", g.error.as_str())
        } else {
            ("No schema yet", "Enter the endpoint's URL; the schema is asked for by itself.")
        };
        let action = (!g.loading).then_some("Fetch schema");
        if ui::empty_state(ui, "share", title, hint, action) {
            g.want_fetch = true;
        }
        return None;
    };
    let rows = gq::tree_rows(&schema, &g.expanded, &g.filter);
    if rows.len() <= gq::roots(&schema).len() && !g.filter.is_empty() {
        ui.label(RichText::new("No fields match.").color(p().text_faint));
    }
    let mut toggle = None;
    let mut insert = None;
    egui::ScrollArea::vertical()
        .id_salt(("gql-tree", key))
        .auto_shrink(false)
        .show_rows(ui, 22.0, rows.len(), |ui, range| {
            for row in &rows[range] {
                let (t, i) = tree_row(ui, row, &schema);
                if t {
                    toggle = Some(row.path.clone());
                }
                if i {
                    insert = Some(row.clone());
                }
            }
        });
    if let Some(p) = toggle {
        if !g.expanded.remove(&p) {
            g.expanded.insert(p);
        }
    }
    let row = insert?;
    if query.trim().is_empty() {
        return Some(gq::query_for(&row));
    }
    let at = caret(ui.ctx(), qid).unwrap_or_else(|| query.chars().count());
    let (snip, c) = gq::field_snippet(&row);
    Some(gq::insert_at(query, at, &snip, c))
}

/// One row: (toggle clicked, name clicked).
fn tree_row(ui: &mut Ui, row: &Row, schema: &Schema) -> (bool, bool) {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click());
    if !ui.is_rect_visible(rect) {
        return (false, false);
    }
    let painter = ui.painter();
    if resp.hovered() {
        painter.rect_filled(rect, theme::RADIUS_SM, p().raised);
    }
    let x = rect.min.x + 4.0 + row.depth as f32 * 14.0;
    let cy = rect.center().y;
    if row.expandable {
        let icon = if row.open { "chevron-down" } else { "chevron-right" };
        ui::icon_at(
            ui,
            icon,
            Rect::from_center_size(egui::pos2(x + 6.0, cy), vec2(11.0, 11.0)),
            p().text_weak,
        );
    }
    let name_color = if row.depth == 0 { p().accent2 } else { p().text };
    let g = painter.layout_no_wrap(row.name.clone(), theme::mono(12.5), name_color);
    let name_x = x + 16.0;
    let name_w = g.size().x;
    painter.galley(egui::pos2(name_x, cy - g.size().y / 2.0), g, name_color);
    painter.with_clip_rect(rect).text(
        egui::pos2(name_x + name_w + 8.0, cy),
        egui::Align2::LEFT_CENTER,
        &row.ty,
        theme::mono(11.5),
        p().text_faint,
    );
    let on_chevron = resp.interact_pointer_pos().is_some_and(|pos| pos.x < name_x - 2.0);
    let clicked = resp.clicked();
    let toggle = clicked && row.expandable && (on_chevron || row.depth == 0);
    let insert = clicked && !toggle;
    let mut tip = if row.depth == 0 {
        format!(
            "{} operations ({} fields)",
            row.ty,
            schema.types.get(&row.name).map(|f| f.len()).unwrap_or(0)
        )
    } else {
        format!("{}: {}\nClick to add it to the query", row.name, row.ty)
    };
    if !row.required.is_empty() {
        let args: Vec<String> = row.required.iter().map(|(n, t)| format!("{n}: {t}")).collect();
        tip.push_str(&format!("\nNeeds: {}", args.join(", ")));
    }
    resp.on_hover_text(tip);
    (toggle, insert)
}
