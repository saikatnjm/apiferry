//! The right bar's own panels on request tabs, as in Postman: Documentation (the request's
//! description, written in Markdown) and Code snippet (`</>`: the request as cURL, Python,
//! Go, Rust... with variables filled in or kept, and a Copy button). Their buttons sit above the
//! team buttons (Info, Comments, Changelog); one panel is open at a time.
use crate::codegen;
use crate::extras::RightPanel;
use crate::state::{State, TabKind};
use crate::theme::{self, p};
use crate::ui;
use crate::widgets::Lang;
use apiferry_core::RequestData;
use eframe::egui::{self, vec2, Rect, Response, RichText, Sense, Stroke, Ui};

/// The snippet last made, kept while the panel is open so frames don't rebuild it.
pub struct CodeCache {
    key: u64,
    lang: String,
    keep: bool,
    env: Option<String>,
    draft: RequestData,
    /// The code shown.
    pub text: String,
}

/// The Docs and Code buttons for the right bar's icon column.
pub fn buttons(ui: &mut Ui, st: &mut State) {
    for kind in [RightPanel::Docs, RightPanel::Code] {
        let on = st.extras.right == Some(kind);
        let tip = match kind {
            RightPanel::Docs => "Documentation",
            RightPanel::Code => "Code snippet",
        };
        if tool_button(ui, kind, on).on_hover_text(tip).clicked() {
            toggle(st, kind);
        }
        ui.add_space(4.0);
    }
}

/// Open or close a panel (closing the team panel, which shares the space).
pub fn toggle(st: &mut State, kind: RightPanel) {
    if st.extras.right == Some(kind) {
        st.extras.right = None;
        st.extras.code = None;
    } else {
        st.extras.right = Some(kind);
        st.team.side = None;
    }
}

/// A 28 px button drawn like the icon buttons: `</>` for code, a page for docs.
fn tool_button(ui: &mut Ui, kind: RightPanel, on: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
    let color = if on {
        p().accent
    } else if resp.hovered() {
        p().text
    } else {
        p().text_weak
    };
    if on || resp.hovered() {
        ui.painter()
            .rect_filled(rect, 5.0, if on { theme::alpha(p().accent, 0.16) } else { p().raised });
    }
    match kind {
        RightPanel::Code => {
            ui.painter()
                .text(rect.center(), egui::Align2::CENTER_CENTER, "</>", theme::mono(11.5), color);
        }
        RightPanel::Docs => {
            let page = Rect::from_center_size(rect.center(), vec2(11.0, 14.0));
            let s = Stroke::new(1.4, color);
            ui.painter().rect_stroke(page, 1.5, s, egui::StrokeKind::Middle);
            for i in 0..3 {
                let y = page.min.y + 4.0 + i as f32 * 3.0;
                ui.painter().hline(page.min.x + 2.5..=page.max.x - 2.5, y, s);
            }
        }
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Draw the open panel. False when none is open for this tab.
pub fn panel(ui: &mut Ui, st: &mut State) -> bool {
    let Some(kind) = st.extras.right else { return false };
    let Some(key) = st.active.filter(|k| st.tab(*k).is_some_and(|t| t.kind == TabKind::Request)) else {
        return false;
    };
    let frame = egui::Frame::new().fill(p().panel).inner_margin(egui::Margin {
        left: 12,
        right: 10,
        top: 8,
        bottom: 8,
    });
    egui::Panel::right("tools-side")
        .resizable(true)
        .default_size(380.0)
        .size_range(280.0..=720.0)
        .frame(frame)
        .show(ui, |ui| match kind {
            RightPanel::Code => code(ui, st, key),
            RightPanel::Docs => docs(ui, st, key),
        });
    true
}

fn head(ui: &mut Ui, st: &mut State, title: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).strong().size(14.0).color(p().text));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui::icon_button(ui, "close", "Close").clicked() {
                st.extras.right = None;
                st.extras.code = None;
            }
        });
    });
    ui.add_space(4.0);
}

fn lang_of(id: &str) -> Lang {
    match id {
        "fetch" | "axios" => Lang::Js,
        _ => Lang::Text,
    }
}

/// Make (or reuse) the snippet for the tab.
fn snippet(st: &mut State, key: u64) -> Option<String> {
    let t = st.tab(key)?;
    let (lang, keep) = (st.settings.prefs.code_lang.clone(), st.settings.prefs.code_keep_vars);
    if let Some(c) = st.extras.code.as_deref() {
        if c.key == key && c.lang == lang && c.keep == keep && c.env == st.active_env && c.draft == t.draft {
            return Some(c.text.clone());
        }
    }
    let item = t.item_id.as_deref();
    let auth = st.auth_for(item, &t.draft);
    let vars = (!keep).then(|| st.vars_for(item));
    let req = codegen::snippet_request(&t.draft, &auth, vars.as_ref());
    let text = codegen::generate(&lang, &req);
    st.extras.code = Some(Box::new(CodeCache {
        key,
        lang,
        keep,
        env: st.active_env.clone(),
        draft: t.draft.clone(),
        text: text.clone(),
    }));
    Some(text)
}

fn code(ui: &mut Ui, st: &mut State, key: u64) {
    head(ui, st, "Code snippet");
    let prefs = &mut st.settings.prefs;
    let before = (prefs.code_lang.clone(), prefs.code_keep_vars);
    let copy_id = egui::Id::unique("copy-code-snippet");
    let mut copy = None;
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt("code-lang")
            .selected_text(codegen::label(&prefs.code_lang))
            .width(200.0)
            .show_ui(ui, |ui| {
                for (id, label) in codegen::LANGS {
                    ui.selectable_value(&mut prefs.code_lang, id.to_string(), *label);
                }
            });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            copy = Some(ui::copy_icon_at(ui, copy_id, "Copy to clipboard"));
        });
    });
    ui.checkbox(&mut prefs.code_keep_vars, "Keep {{variables}} as they are")
        .on_hover_text("Off: values come from the selected environment, the collection and globals.");
    if (prefs.code_lang.clone(), prefs.code_keep_vars) != before {
        st.settings.save();
    }
    ui.add_space(6.0);
    let Some(text) = snippet(st, key) else { return };
    if let Some(r) = &copy {
        ui::copy_clicked(ui, copy_id, r, || text.clone());
    }
    let lang = lang_of(&st.settings.prefs.code_lang);
    egui::Frame::new()
        .fill(p().surface)
        .stroke(Stroke::new(1.0, p().border))
        .corner_radius(theme::RADIUS)
        .inner_margin(6)
        .show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            crate::widgets::view_large(ui, ("snippet", key), &text, lang);
        });
}

fn docs(ui: &mut Ui, st: &mut State, key: u64) {
    head(ui, st, "Documentation");
    let can_edit = st.can_edit();
    let id = egui::Id::unique(("docs-edit", key));
    let mut editing = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    let Some(t) = st.tab_mut(key) else { return };
    ui.horizontal(|ui| {
        ui.label(RichText::new(&t.name).color(p().text_weak));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if can_edit {
                let label = if editing { "Done" } else { "Edit" };
                if ui::button(ui, label).clicked() {
                    editing = !editing;
                }
            }
        });
    });
    ui.add_space(6.0);
    if editing {
        let r = ui.add(
            egui::TextEdit::multiline(&mut t.draft.description)
                .hint_text("Describe what this request does, its parameters and what it returns. Markdown works: # headings, - lists, **bold**, `code`.")
                .desired_rows(16)
                .desired_width(f32::INFINITY),
        );
        if r.changed() {
            t.edited();
        }
        ui.label(
            RichText::new("Save the request (Ctrl+S) to keep the description.")
                .color(p().text_faint)
                .small(),
        );
    } else if t.draft.description.trim().is_empty() {
        ui::empty_state(
            ui,
            "info",
            "No description yet",
            if can_edit {
                "Click Edit to describe this request for your team."
            } else {
                ""
            },
            None,
        );
    } else {
        egui::ScrollArea::vertical()
            .id_salt(("docs", key))
            .auto_shrink(false)
            .show(ui, |ui| ui::markdown::show(ui, &t.draft.description));
    }
    ui.data_mut(|d| d.insert_temp(id, editing));
}
