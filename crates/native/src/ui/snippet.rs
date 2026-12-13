//! Text snippets on screen: "Create snippet" (title, language, the text in the code editor, a
//! message to go with it), the whole snippet read only with Copy, and the card in a chat message
//! showing its first lines. Logic and data: `crate::snippet`.
use crate::snippet::{self, LANGS, MAX, PREVIEW_LINES};
use crate::state::State;
use crate::team::Load;
use crate::theme::{self, p};
use crate::ui;
use crate::widgets::code::{self as code, CodeEditor};
use crate::widgets::lex;
use apiferry_core::{ChatCard, Snippet};
use eframe::egui::{self, vec2, Align2, CornerRadius, RichText, Sense, Stroke, Ui};

fn heading(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(16.0).strong().color(p().text));
    ui.add_space(8.0);
}

fn field_label(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).small().strong().color(p().text_weak));
}

/// "12 lines · 1.4 KB".
fn size_line(body: &str) -> String {
    let lines = body.lines().count().max(1);
    format!(
        "{lines} line{} · {}",
        if lines == 1 { "" } else { "s" },
        crate::chat::size_label(body.len() as i64)
    )
}

/// The "Create snippet" dialog.
pub fn create(ui: &mut Ui, st: &mut State, close: &mut bool) {
    let Some(mut d) = st.extras.snippets.draft.take() else {
        *close = true;
        return;
    };
    let mut go = false;
    heading(ui, "Create snippet");
    ui.horizontal(|ui| {
        let w = ui.available_width();
        ui.vertical(|ui| {
            ui.set_width(w - 200.0);
            field_label(ui, "Title (optional)");
            ui.add(
                egui::TextEdit::singleline(&mut d.title)
                    .hint_text("snippet.txt")
                    .desired_width(f32::INFINITY),
            );
        });
        ui.vertical(|ui| {
            field_label(ui, "Type");
            let shown = if d.lang == "auto" && !d.body.trim().is_empty() {
                format!("Auto: {}", snippet::label(snippet::detect(&d.body)))
            } else {
                snippet::label(&d.lang).to_string()
            };
            egui::ComboBox::from_id_salt("snippet-lang")
                .width(180.0)
                .selected_text(shown)
                .height(320.0)
                .show_ui(ui, |ui| {
                    for (c, n) in LANGS {
                        ui.selectable_value(&mut d.lang, c.to_string(), *n);
                    }
                });
        });
    });
    ui.add_space(8.0);
    field_label(ui, "Content");
    let lang = snippet::lang(if d.lang == "auto" { snippet::detect(&d.body) } else { &d.lang });
    CodeEditor::new("snippet-body", &mut d.body)
        .lang(lang)
        .height(260.0)
        .hint("Paste or type code, a log, a response…")
        .show(ui);
    let too_big = d.body.len() > MAX;
    ui.horizontal(|ui| {
        let note = if too_big {
            RichText::new(format!("{} — snippets can be up to 256 KB", size_line(&d.body))).color(p().err)
        } else {
            RichText::new(size_line(&d.body)).color(p().text_faint)
        };
        ui.label(note.small());
    });
    ui.add_space(8.0);
    field_label(ui, "Message (optional)");
    ui.add(
        egui::TextEdit::multiline(&mut d.message)
            .hint_text("Add a message, if you'd like.")
            .desired_rows(2)
            .desired_width(f32::INFINITY),
    );
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        crate::icons::icon(ui, "comment", 14.0, p().text_faint);
        ui.label(RichText::new(format!("Shared in {}", d.to)).color(p().text_weak));
        ui::right_row(ui, |ui| {
            let can = !d.body.trim().is_empty() && !too_big && !d.busy;
            ui.add_enabled_ui(can, |ui| {
                let label = if d.busy { "Sharing…" } else { "Create snippet" };
                if ui::accent_button(ui, label, 120.0).clicked() {
                    go = true;
                }
            });
            if ui::button(ui, "Cancel").clicked() {
                *close = true;
            }
        });
    });
    if !*close {
        st.extras.snippets.draft = Some(d);
    }
    if go {
        snippet::create(st);
    }
}

/// A snippet whole, read only, with Copy.
pub fn view(ui: &mut Ui, st: &mut State, id: &str, close: &mut bool) {
    let s = match st.extras.snippets.cache.get(id) {
        Some(Load::Ready(s)) => s.clone(),
        Some(Load::Failed(e)) => {
            heading(ui, "Snippet");
            ui.label(RichText::new(e).color(p().err));
            if ui::button(ui, "Close").clicked() {
                *close = true;
            }
            return;
        }
        _ => {
            heading(ui, "Snippet");
            ui.spinner();
            return;
        }
    };
    ui.horizontal(|ui| {
        crate::icons::icon(ui, "code", 18.0, p().accent);
        ui.label(RichText::new(&s.title).size(16.0).strong().color(p().text));
    });
    ui.label(
        RichText::new(format!(
            "{} · {} · shared by {} {}",
            snippet::label(&s.lang),
            size_line(&s.body),
            s.user_name,
            crate::localtime::day_name(s.at, crate::team::now_s()).to_lowercase(),
        ))
        .small()
        .color(p().text_faint),
    );
    ui.add_space(8.0);
    let mut body = s.body.clone();
    CodeEditor::new(("snippet-view", id), &mut body)
        .lang(snippet::lang(&s.lang))
        .read_only(true)
        .height(420.0)
        .show(ui);
    ui.add_space(8.0);
    ui::right_row(ui, |ui| {
        if ui::accent_button(ui, "Copy", 90.0).clicked() {
            ui.ctx().copy_text(s.body.clone());
            st.toast("Snippet copied");
        }
        if ui::button(ui, "Close").clicked() {
            *close = true;
        }
    });
}

/// What was clicked on a snippet card.
pub enum CardAct {
    Open,
    Copy(String),
}

/// A snippet in a chat message: title, language and size, then its first lines coloured.
/// `s`: the snippet when fetched (until then the card shows its title and a spinner).
pub fn card(ui: &mut Ui, c: &ChatCard, s: Option<&Load<Snippet>>, width: f32) -> Option<CardAct> {
    let mut act = None;
    egui::Frame::new()
        .fill(p().panel)
        .stroke(Stroke::new(1.0, p().border))
        .corner_radius(CornerRadius::same(theme::RADIUS))
        .show(ui, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 0.0;
            // header: icon, title, "JSON · 24 lines", Copy
            egui::Frame::new()
                .inner_margin(egui::Margin {
                    left: 10,
                    right: 6,
                    top: 6,
                    bottom: 6,
                })
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        crate::icons::icon(ui, "code", 15.0, p().accent);
                        ui.vertical(|ui| {
                            ui.label(RichText::new(&c.name).strong().color(p().text));
                            ui.label(
                                RichText::new(format!(
                                    "{} · {} line{}",
                                    snippet::label(&c.mime),
                                    c.size,
                                    if c.size == 1 { "" } else { "s" }
                                ))
                                .small()
                                .color(p().text_faint),
                            );
                        });
                        if let Some(Load::Ready(s)) = s {
                            ui::right_row(ui, |ui| {
                                if ui::icon_button(ui, "copy", "Copy").clicked() {
                                    act = Some(CardAct::Copy(s.body.clone()));
                                }
                            });
                        }
                    });
                });
            let (rect, _) = ui.allocate_exact_size(vec2(width, 1.0), Sense::hover());
            ui.painter().rect_filled(rect, 0.0, p().border);
            // the first lines
            egui::Frame::new()
                .fill(p().bg)
                .inner_margin(egui::Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.set_width(width - 20.0);
                    match s {
                        Some(Load::Ready(s)) => {
                            let first: String = s.body.lines().take(PREVIEW_LINES).collect::<Vec<_>>().join("\n");
                            let lang = snippet::lang(&s.lang);
                            let pal = code::palette(p().dark, p().text);
                            let font = theme::mono(12.0);
                            let mut job = code::build_job(&first, &lex::tokenize(lang, &first), &pal, &font);
                            job.wrap.max_width = f32::INFINITY;
                            let g = ui.painter().layout_job(job);
                            let h = g.size().y;
                            let (r, _) = ui.allocate_exact_size(vec2(width - 20.0, h), Sense::hover());
                            ui.painter().with_clip_rect(r).galley(r.min, g, p().text);
                        }
                        Some(Load::Failed(e)) => {
                            ui.label(RichText::new(e.as_str()).small().color(p().err));
                        }
                        _ => {
                            ui.spinner();
                        }
                    }
                });
            // footer: show it all
            let more = c.size as usize > PREVIEW_LINES;
            let (r, resp) = ui.allocate_exact_size(vec2(width, 28.0), Sense::click());
            let text = if more {
                format!("Show all {} lines", c.size)
            } else {
                "Open".to_string()
            };
            if resp.hovered() {
                ui.painter().rect_filled(
                    r,
                    CornerRadius {
                        nw: 0,
                        ne: 0,
                        sw: theme::RADIUS,
                        se: theme::RADIUS,
                    },
                    p().surface,
                );
            }
            ui.painter()
                .text(r.center(), Align2::CENTER_CENTER, text, theme::body(12.0), p().accent);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                act = Some(CardAct::Open);
            }
        });
    act
}
