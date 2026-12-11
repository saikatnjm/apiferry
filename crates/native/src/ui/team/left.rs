//! The Mock servers and Monitors lists in the left sidebar: one row per
//! collection of the workspace with its mock server or monitor, and the rail icons that open
//! them. The server keeps one of each per collection, so the list asks each collection once
//! when it opens (and again after a dialog changed it); closing the list drops it.
use super::{hint, Act};
use crate::state::State;
use crate::team::{self, LeftKind, Load};
use crate::theme::{self, p};
use crate::ui;
use eframe::egui::{self, pos2, vec2, Align2, CornerRadius, Rect, RichText, Sense, Ui};

/// The rail entries under Collections, Environments and History.
pub fn rail(ui: &mut Ui, st: &mut State) {
    ui.vertical_centered(|ui| {
        for (kind, icon, label) in [(LeftKind::Mocks, "mock", "Mocks"), (LeftKind::Monitors, "monitor", "Monitors")] {
            let on = st.team.left.as_ref().is_some_and(|l| l.kind == kind) && !st.settings.sidebar_hidden;
            let (rect, resp) = ui.allocate_exact_size(vec2(theme::RAIL_W - 6.0, 50.0), Sense::click());
            if on || resp.hovered() {
                ui.painter().rect_filled(
                    rect.shrink2(vec2(4.0, 2.0)),
                    CornerRadius::same(theme::RADIUS),
                    if on { p().raised } else { p().surface },
                );
            }
            if on {
                ui.painter().rect_filled(
                    Rect::from_min_size(pos2(rect.min.x, rect.min.y + 12.0), vec2(2.0, 26.0)),
                    1.0,
                    p().accent,
                );
            }
            let color = if on { p().accent } else { p().text_weak };
            ui::icon_at(
                ui,
                icon,
                Rect::from_center_size(pos2(rect.center().x, rect.min.y + 18.0), vec2(18.0, 18.0)),
                color,
            );
            ui.painter().text(
                pos2(rect.center().x, rect.min.y + 38.0),
                Align2::CENTER_CENTER,
                label,
                theme::body(9.5),
                color,
            );
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                team::toggle_left(st, kind);
            }
        }
    });
}

/// Draw the open list in the sidebar panel. False when none is open (the sidebar draws its own).
pub fn left_panel(ui: &mut Ui, st: &mut State) -> bool {
    let Some(kind) = st.team.left.as_ref().map(|l| l.kind) else {
        return false;
    };
    team::sync_left(st);
    let mut act = None;
    ui.horizontal(|ui| {
        ui.set_min_height(28.0);
        let title = match kind {
            LeftKind::Mocks => "Mock servers",
            LeftKind::Monitors => "Monitors",
        };
        ui.label(RichText::new(title).color(p().text).strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui::icon_button(ui, "refresh", "Check again").clicked() {
                if let Some(l) = st.team.left.as_mut() {
                    l.mocks.clear();
                    l.monitors.clear();
                }
            }
        });
    });
    hint(
        ui,
        match kind {
            LeftKind::Mocks => "A mock server answers a collection's requests with their saved examples. Pick a collection to make or change its mock server.",
            LeftKind::Monitors => "A monitor runs a collection on a schedule on the server and keeps the last result. Pick a collection to set one up.",
        },
    );
    ui.add_space(6.0);
    egui::ScrollArea::vertical().id_salt("team-left").auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        if st.collections.is_empty() {
            ui::empty_state(ui, "collection", "No collections yet", "Create a collection first.", None);
            return;
        }
        for c in &st.collections {
            let (status, good) = status(st, kind, &c.id);
            if row(ui, &c.name, &status, good) {
                act = Some(match kind {
                    LeftKind::Mocks => Act::Mock(c.id.clone()),
                    LeftKind::Monitors => Act::Monitor(c.id.clone()),
                });
            }
        }
    });
    if let Some(a) = act {
        super::run(st, a);
    }
    true
}

/// A collection's line under its name, and whether it is set up (and passing).
fn status(st: &State, kind: LeftKind, id: &str) -> (String, Option<bool>) {
    let Some(l) = st.team.left.as_ref() else {
        return (String::new(), None);
    };
    match kind {
        LeftKind::Mocks => match l.mocks.get(id) {
            Some(Load::Ready(Some(t))) => (team::link(st, "mock", t), Some(true)),
            Some(Load::Ready(None)) => ("No mock server".into(), None),
            Some(Load::Failed(e)) => (e.clone(), Some(false)),
            _ => ("Checking…".into(), None),
        },
        LeftKind::Monitors => match l.monitors.get(id) {
            Some(Load::Ready(Some(m))) => {
                let mut s = team::every_label(m.every_min).to_string();
                if !m.enabled {
                    s = format!("Paused ({})", s.to_lowercase());
                }
                if m.last_run > 0 {
                    let res = if m.last_ok { "passed" } else { "failed" };
                    s = format!("{s} · {res} {}", team::ago(m.last_run, team::now_s()));
                    return (s, Some(m.last_ok));
                }
                (format!("{s} · not run yet"), None)
            }
            Some(Load::Ready(None)) => ("No monitor".into(), None),
            Some(Load::Failed(e)) => (e.clone(), Some(false)),
            _ => ("Checking…".into(), None),
        },
    }
}

/// A two-line row; true when clicked.
fn row(ui: &mut Ui, name: &str, status: &str, good: Option<bool>) -> bool {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 40.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), p().raised);
    }
    let dot = match good {
        Some(true) => p().ok,
        Some(false) => p().err,
        None => p().text_faint,
    };
    ui.painter().circle_filled(pos2(rect.min.x + 10.0, rect.min.y + 13.0), 3.5, dot);
    let painter = ui.painter().with_clip_rect(rect.shrink2(vec2(4.0, 0.0)));
    painter.text(
        pos2(rect.min.x + 22.0, rect.min.y + 13.0),
        Align2::LEFT_CENTER,
        name,
        theme::body(13.0),
        p().text,
    );
    painter.text(
        pos2(rect.min.x + 22.0, rect.min.y + 30.0),
        Align2::LEFT_CENTER,
        status,
        theme::body(11.0),
        p().text_faint,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}
