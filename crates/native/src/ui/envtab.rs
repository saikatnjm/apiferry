//! An environment tab: its variables (shared with the team when saved), whether it is the
//! active one, and the values this device uses instead (current values, never shared).
use crate::state::{State, TabKind};
use crate::theme::p;
use crate::ui;
use crate::widgets::KvTable;
use eframe::egui::{self, RichText, Ui};

/// Draw the environment tab `key`.
pub fn show(ui: &mut Ui, st: &mut State, key: u64) {
    let Some(TabKind::Environment(env_id)) = st.tab(key).map(|t| t.kind.clone()) else {
        return;
    };
    let active = st.active_env.as_deref() == Some(env_id.as_str());
    let can_edit = st.can_edit();
    let mut save = false;
    let mut set_active = None;
    let mut reset_current = false;
    let current = st.local_vars.current.get(&env_id).cloned().unwrap_or_default();
    let Some(t) = st.tab_mut(key) else { return };
    ui.horizontal(|ui| {
        ui.set_min_height(30.0);
        ui.label(RichText::new(&t.name).color(p().text).strong().size(15.0));
        if active {
            ui.label(RichText::new("Active").color(p().ok).small());
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if can_edit && ui::button(ui, if t.dirty { "Save" } else { "Saved" }).clicked() {
                save = true;
            }
            if active {
                if ui::button(ui, "Stop using").clicked() {
                    set_active = Some(None);
                }
            } else if ui::button(ui, "Use this environment").clicked() {
                set_active = Some(Some(env_id.clone()));
            }
        });
    });
    ui.label(
        RichText::new("Variables are shared with everyone in the workspace when you save. Secret values are hidden on screen.")
            .color(p().text_weak),
    );
    ui.add_space(6.0);
    if KvTable::new(("env", key), &mut t.env_draft)
        .secrets(true)
        .read_only(!can_edit)
        .placeholder_key("Variable")
        .placeholder_value("Value")
        .show(ui)
        .changed()
    {
        t.edited();
    }
    if !current.is_empty() {
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Values on this device").color(p().text).strong());
            ui.label(
                RichText::new("set by scripts and responses; they win over the values above and are never shared")
                    .color(p().text_faint)
                    .small(),
            );
            if ui::link(ui, "Reset").clicked() {
                reset_current = true;
            }
        });
        egui::Grid::new(("env-current", key))
            .num_columns(2)
            .striped(true)
            .spacing([24.0, 4.0])
            .show(ui, |ui| {
                for (k, v) in &current {
                    ui.label(RichText::new(k).monospace());
                    ui.label(RichText::new(v).monospace().color(p().text_weak));
                    ui.end_row();
                }
            });
    }
    if save {
        st.save(key, false);
    }
    if let Some(a) = set_active {
        st.set_env(a);
    }
    if reset_current {
        st.local_vars.current.remove(&env_id);
        st.local_vars.save();
    }
}

/// Open the Globals tab (or show it): the workspace's global variables, kept on this device.
pub fn open_globals(st: &mut State) {
    if let Some(t) = st.tabs.iter().find(|t| t.kind == TabKind::Globals) {
        st.active = Some(t.key);
        return;
    }
    if st.workspace_id.is_none() {
        return;
    }
    let vars = st.globals().to_vec();
    let mut tab = st.new_tab(TabKind::Globals, None, "Globals".into(), Default::default(), 0);
    tab.env_draft = vars.clone();
    tab.env_saved = vars;
    st.insert_tab(tab, false);
}

/// Draw the Globals tab `key`.
pub fn globals(ui: &mut Ui, st: &mut State, key: u64) {
    let mut save = false;
    let current = st.globals().to_vec();
    let Some(t) = st.tab_mut(key) else { return };
    // scripts may have changed the globals: an unedited tab follows
    if !t.dirty && t.env_saved != current {
        t.env_draft = current.clone();
        t.env_saved = current;
    }
    ui.horizontal(|ui| {
        ui.set_min_height(30.0);
        ui.label(RichText::new("Globals").color(p().text).strong().size(15.0));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui::button(ui, if t.dirty { "Save" } else { "Saved" }).clicked() {
                save = true;
            }
        });
    });
    ui.label(
        RichText::new(
            "Used as {{name}} in every request of this workspace and by pm.globals in scripts. Environment and collection variables with the same name win. Kept on this device only.",
        )
        .color(p().text_weak),
    );
    ui.add_space(6.0);
    if KvTable::new(("globals", key), &mut t.env_draft)
        .secrets(true)
        .placeholder_key("Variable")
        .placeholder_value("Value")
        .show(ui)
        .changed()
    {
        t.edited();
    }
    if save {
        save_globals(st, key);
    }
}

/// Keep the Globals tab's variables for this workspace (blank rows dropped).
pub fn save_globals(st: &mut State, key: u64) {
    let Some(w) = st.workspace_id.clone() else { return };
    let Some(t) = st.tab_mut(key) else { return };
    t.env_draft.retain(|v| !v.is_blank());
    t.env_saved = t.env_draft.clone();
    t.edited();
    let vars = t.env_draft.clone();
    st.local_vars.globals.insert(w, vars);
    st.local_vars.save();
    st.toast("Saved");
}
