//! The tab strip over the workbench: one tab per open request or environment (italic while it
//! is a preview, a dot when unsaved, middle-click closes, drag to reorder), "+" for a new
//! request, and the environment dropdown with its quick-look (eye) button on the right.
use crate::state::{State, TabKind};
use crate::theme::{self, p};
use crate::ui;
use eframe::egui::{self, pos2, vec2, CornerRadius, Rect, RichText, Sense, Stroke, Ui};

/// A tab being dragged in the strip (its key).
#[derive(Clone, Copy)]
struct DragTab(u64);

const TAB_W: f32 = 180.0;
const ENV_W: f32 = 250.0;

enum Act {
    Activate(u64),
    Close(u64),
    CloseOthers(u64),
    Move(u64, usize),
    Pin(u64),
    New,
    NewKind(ui::proto::NewItem),
}

/// Draw the strip.
pub fn show(ui: &mut Ui, st: &mut State) {
    let mut acts = vec![];
    let h = 38.0;
    ui.horizontal(|ui| {
        ui.set_height(h);
        ui.spacing_mut().item_spacing.x = 0.0;
        let strip_w = (ui.available_width() - ENV_W - 12.0).max(120.0);
        ui.allocate_ui(vec2(strip_w, h), |ui| {
            egui::ScrollArea::horizontal()
                .id_salt("tab-strip")
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        for (i, t) in st.tabs.iter().enumerate() {
                            tab(ui, st, i, t, &mut acts);
                        }
                        let plus = ui::icon_button(ui, "plus", "New request (Ctrl+T)");
                        if plus.clicked() {
                            acts.push(Act::New);
                        }
                        let kinds = ui::icon_button(ui, "chevron-down", "New WebSocket, GraphQL, gRPC...");
                        egui::Popup::menu(&kinds).show(|ui| {
                            if let Some(n) = ui::proto::new_menu(ui) {
                                acts.push(Act::NewKind(n));
                            }
                        });
                        // dropping past the last tab moves it to the end
                        if let Some(d) = plus.dnd_release_payload::<DragTab>() {
                            acts.push(Act::Move(d.0, st.tabs.len()));
                        }
                    });
                });
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(8.0);
            quick_look(ui, st);
            ui.add_space(4.0);
            env_picker(ui, st);
        });
    });
    for a in acts {
        match a {
            Act::Activate(k) => {
                st.active = Some(k);
                st.selected = st.tab(k).and_then(|t| t.item_id.clone());
            }
            Act::Close(k) => st.close_tab(k),
            Act::CloseOthers(k) => st.close_other_tabs(k),
            Act::Move(k, to) => st.move_tab(k, to),
            Act::Pin(k) => {
                if let Some(t) = st.tab_mut(k) {
                    t.preview = false;
                }
            }
            Act::New => st.new_request_tab(),
            Act::NewKind(n) => ui::proto::open_new(st, n),
        }
    }
}

fn tab(ui: &mut Ui, st: &State, i: usize, t: &crate::state::Tab, acts: &mut Vec<Act>) {
    let active = st.active == Some(t.key);
    let (rect, resp) = ui.allocate_exact_size(vec2(TAB_W, 38.0), Sense::click_and_drag());
    resp.dnd_set_drag_payload(DragTab(t.key));
    let painter = ui.painter();
    if active {
        painter.rect_filled(
            rect,
            CornerRadius {
                nw: 6,
                ne: 6,
                sw: 0,
                se: 0,
            },
            p().surface,
        );
        ui::paint_gradient(
            painter,
            Rect::from_min_size(rect.min, vec2(rect.width(), 2.0)),
            CornerRadius::ZERO,
            false,
        );
    } else if resp.hovered() {
        painter.rect_filled(
            rect,
            CornerRadius {
                nw: 6,
                ne: 6,
                sw: 0,
                se: 0,
            },
            p().raised,
        );
    }
    painter.vline(rect.max.x, rect.y_range().shrink(9.0), Stroke::new(1.0, p().border));
    let mut x = rect.min.x + 10.0;
    match &t.kind {
        TabKind::Request => {
            let m = theme::method_short(&t.draft.method);
            let g = painter.layout_no_wrap(m.to_string(), theme::mono(10.5), theme::method_color(&t.draft.method));
            painter.galley(
                pos2(x, rect.center().y - g.size().y / 2.0),
                g.clone(),
                theme::method_color(&t.draft.method),
            );
            x += g.size().x + 6.0;
        }
        TabKind::Environment(_) | TabKind::Globals | TabKind::Runner => {
            let icon = match t.kind {
                TabKind::Runner => "runner",
                TabKind::Globals => "globe",
                _ => "env",
            };
            ui::icon_at(
                ui,
                icon,
                Rect::from_center_size(pos2(x + 6.0, rect.center().y), vec2(13.0, 13.0)),
                p().text_weak,
            );
            x += 18.0;
        }
    }
    let mut font = theme::body(12.5);
    if t.preview {
        font.size = 12.0;
    }
    let color = if active { p().text } else { p().text_weak };
    let mut job = egui::text::LayoutJob::single_section(
        t.name.clone(),
        egui::TextFormat {
            font_id: font,
            color,
            italics: t.preview,
            ..Default::default()
        },
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.max.x - x - 26.0);
    let g = ui.fonts_mut(|f| f.layout_job(job));
    ui.painter().galley(pos2(x, rect.center().y - g.size().y / 2.0), g, color);
    // the close button, or the unsaved dot (which turns into the close button on hover)
    let close_rect = Rect::from_center_size(pos2(rect.max.x - 14.0, rect.center().y), vec2(18.0, 18.0));
    let close = ui.interact(close_rect, egui::Id::unique(("tab-close", t.key)), Sense::click());
    if close.hovered() || (resp.hovered() || active) && !t.dirty {
        if close.hovered() {
            ui.painter().rect_filled(close_rect, CornerRadius::same(4), p().border);
        }
        ui::icon_at(ui, "close", close_rect.shrink(4.0), p().text_weak);
    } else if t.dirty {
        ui.painter().circle_filled(close_rect.center(), 3.5, p().accent);
    }
    if close.clicked() || resp.middle_clicked() {
        acts.push(Act::Close(t.key));
    } else if resp.double_clicked() {
        acts.push(Act::Pin(t.key));
    } else if resp.clicked() {
        acts.push(Act::Activate(t.key));
    }
    if let Some(d) = resp.dnd_hover_payload::<DragTab>() {
        if d.0 != t.key {
            ui.painter().vline(rect.min.x, rect.y_range(), Stroke::new(2.0, p().accent));
        }
    }
    if let Some(d) = resp.dnd_release_payload::<DragTab>() {
        acts.push(Act::Move(d.0, i));
    }
    let name = t.name.clone();
    let key = t.key;
    resp.on_hover_text(name).context_menu(|ui| {
        if ui::menu_item(ui, "close", "Close tab") {
            acts.push(Act::Close(key));
        }
        if ui::menu_item(ui, "close", "Close other tabs") {
            acts.push(Act::CloseOthers(key));
        }
    });
}

fn env_picker(ui: &mut Ui, st: &mut State) {
    let current = st.active_env.as_ref().and_then(|id| st.env(id)).map(|e| e.name.clone());
    let shown = current.clone().unwrap_or_else(|| "No environment".into());
    let mut pick: Option<Option<String>> = None;
    egui::ComboBox::from_id_salt("env-picker")
        .selected_text(RichText::new(shown).color(if current.is_some() { p().text } else { p().text_weak }))
        .width(ENV_W - 44.0)
        .show_ui(ui, |ui| {
            if ui.selectable_label(current.is_none(), "No environment").clicked() {
                pick = Some(None);
            }
            for e in &st.envs {
                if ui
                    .selectable_label(st.active_env.as_deref() == Some(e.id.as_str()), &e.name)
                    .clicked()
                {
                    pick = Some(Some(e.id.clone()));
                }
            }
        });
    if let Some(p) = pick {
        st.set_env(p);
    }
}

/// The eye button: the active environment's and the global variables at a glance.
fn quick_look(ui: &mut Ui, st: &mut State) {
    let btn = ui::icon_button(ui, "eye", "Environment quick look");
    let mut open_env = None;
    egui::Popup::from_toggle_button_response(&btn)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .width(380.0)
        .show(|ui| {
            ui.set_min_width(360.0);
            match st.active_env.as_ref().and_then(|id| st.env(id)) {
                Some(e) => {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&e.name).strong().color(p().text));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui::link(ui, "Edit").clicked() {
                                open_env = Some(e.id.clone());
                            }
                        });
                    });
                    vars_grid(ui, "ql-env", &st.effective_env(e));
                }
                None => {
                    ui.label(RichText::new("No environment selected").color(p().text_weak));
                }
            }
            ui.separator();
            ui.label(RichText::new("Globals").strong().color(p().text));
            if st.globals().is_empty() {
                ui.label(RichText::new("No global variables").color(p().text_faint).small());
            } else {
                vars_grid(ui, "ql-glob", st.globals());
            }
        });
    if let Some(id) = open_env {
        st.open_env_tab(&id);
    }
}

fn vars_grid(ui: &mut Ui, id: &str, vars: &[apiferry_core::KV]) {
    egui::Grid::new(id)
        .num_columns(2)
        .striped(true)
        .spacing([20.0, 4.0])
        .show(ui, |ui| {
            ui.label(RichText::new("Variable").color(p().text_faint).small());
            ui.label(RichText::new("Value").color(p().text_faint).small());
            ui.end_row();
            for v in vars.iter().filter(|v| !v.key.is_empty()) {
                ui.label(
                    RichText::new(&v.key)
                        .font(theme::mono(12.0))
                        .color(if v.enabled { p().text } else { p().text_faint }),
                );
                let shown = if v.secret {
                    "••••••".to_string()
                } else {
                    v.value.clone()
                };
                ui.label(RichText::new(shown).font(theme::mono(12.0)).color(p().text_weak));
                ui.end_row();
            }
        });
}
