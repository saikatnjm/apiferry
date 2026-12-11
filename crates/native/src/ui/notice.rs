//! The banner under the header for a team update that just arrived over the live connection
//! ("Ann: the login request changed"), with a link to the request it is about and a close button.
use crate::state::State;
use crate::theme::{self, p};
use crate::ui;
use eframe::egui::{self, RichText, Ui};

/// Draw the banner of `st.notice` (call only when it is set).
pub fn show(ui: &mut Ui, st: &mut State) {
    let Some(n) = st.notice.as_ref() else { return };
    let (who, body, item, label) = (n.user_name.clone(), n.body.clone(), n.item_id.clone(), n.item_label.clone());
    let mut open = false;
    let mut close = false;
    ui.horizontal_centered(|ui| {
        ui::icon_at(
            ui,
            "bell",
            egui::Rect::from_center_size(
                egui::pos2(ui.cursor().min.x + 8.0, ui.max_rect().center().y),
                egui::vec2(14.0, 14.0),
            ),
            p().accent,
        );
        ui.add_space(20.0);
        ui.label(RichText::new(format!("{who}:")).strong().color(p().text));
        let shown: String = body.chars().take(240).collect();
        ui.label(RichText::new(shown.replace('\n', " ")).color(p().text));
        if item.is_some() {
            let text = if label.is_empty() {
                "Open the request".to_string()
            } else {
                format!("Open {label}")
            };
            open = ui::link(ui, &text).clicked();
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            close = ui::icon_button(ui, "close", "Dismiss").clicked();
        });
    });
    if open {
        if let Some(id) = item {
            if st.item(&id).is_some() {
                st.open_item(&id, false);
            } else {
                st.error("That request isn't in this workspace any more.");
            }
        }
        close = true;
    }
    if close {
        st.notice = None;
    }
}

/// The banner's frame: a light accent wash with an accent line.
pub fn frame() -> egui::Frame {
    egui::Frame::new()
        .fill(theme::mix(p().panel, p().accent, 0.12))
        .inner_margin(egui::Margin::symmetric(12, 4))
}
