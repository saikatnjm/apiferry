//! Dialogs: rename, confirm, save as, new collection, settings, keyboard shortcuts, and
//! "Under the hood" (what the app is built from, and its live numbers).
use crate::state::{Modal, State};
use crate::theme::{self, p, ThemeKind};
use crate::ui;
use apiferry_core::ItemData;
use eframe::egui::{self, RichText, Ui};

/// What a dialog asks the app to do once it is closed.
type Action = Box<dyn FnOnce(&mut State)>;

/// Draw the open dialog, if any.
pub fn show(ctx: &egui::Context, st: &mut State, mem_mb: Option<u64>, started_s: Option<f32>) {
    let Some(mut m) = st.modal.clone() else { return };
    let mut close = false;
    let mut act: Option<Action> = None;
    let resp = egui::Modal::new(egui::Id::unique("modal"))
        .backdrop_color(egui::Color32::from_black_alpha(140))
        .show(ctx, |ui| {
            ui.set_width(match m {
                Modal::UnderTheHood | Modal::Settings | Modal::Shortcuts => 520.0,
                _ => 400.0,
            });
            match &mut m {
                Modal::Rename { kind, id, name } => {
                    title(ui, "Rename");
                    let r = ui.add(egui::TextEdit::singleline(name).desired_width(f32::INFINITY));
                    r.request_focus();
                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if buttons(ui, "Rename", &mut close) || enter {
                        let (k, id, n) = (*kind, id.clone(), name.clone());
                        act = Some(Box::new(move |st| st.rename(k, id, n)));
                    }
                }
                Modal::NewCollection { name } => {
                    title(ui, "New collection");
                    let r = ui.add(egui::TextEdit::singleline(name).desired_width(f32::INFINITY));
                    r.request_focus();
                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if buttons(ui, "Create", &mut close) || enter {
                        let n = name.clone();
                        act = Some(Box::new(move |st| st.create_collection(n)));
                    }
                }
                Modal::Confirm { title: t, body, action } => {
                    title(ui, t);
                    ui.label(RichText::new(body.as_str()).color(p().text_weak));
                    ui.add_space(8.0);
                    let label = if matches!(action, crate::state::ConfirmAction::CloseDirtyTab(_)) {
                        "Close without saving"
                    } else {
                        "Delete"
                    };
                    if buttons(ui, label, &mut close) {
                        let a = action.clone();
                        act = Some(Box::new(move |st| st.confirm(a)));
                    }
                }
                Modal::SaveAs {
                    tab,
                    name,
                    collection,
                    parent,
                } => {
                    if let Some(a) = save_as(ui, st, *tab, name, collection, parent, &mut close) {
                        act = Some(a);
                    }
                }
                Modal::Settings => settings(ui, st, &mut close),
                Modal::Shortcuts => shortcuts(ui, &mut close),
                Modal::UnderTheHood => under_the_hood(ui, mem_mb, started_s, &mut close),
            }
        });
    if resp.should_close() {
        close = true;
    }
    if close {
        st.modal = None;
    } else if st.modal.is_some() {
        st.modal = Some(m);
    }
    if let Some(a) = act {
        a(st);
    }
}

fn title(ui: &mut Ui, t: &str) {
    ui.label(RichText::new(t).size(16.0).strong().color(p().text));
    ui.add_space(8.0);
}

/// Cancel and the main action, right-aligned. True when the action was clicked.
fn buttons(ui: &mut Ui, label: &str, close: &mut bool) -> bool {
    let mut go = false;
    ui.add_space(10.0);
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        go = ui::accent_button(ui, label, 90.0).clicked();
        if ui::button(ui, "Cancel").clicked() {
            *close = true;
        }
    });
    go
}

#[allow(clippy::too_many_arguments)]
fn save_as(
    ui: &mut Ui,
    st: &State,
    tab: u64,
    name: &mut String,
    collection: &mut Option<String>,
    parent: &mut Option<String>,
    close: &mut bool,
) -> Option<Action> {
    title(ui, "Save request");
    ui.label(RichText::new("Request name").color(p().text_weak).small());
    ui.add(egui::TextEdit::singleline(name).desired_width(f32::INFINITY));
    ui.add_space(8.0);
    if st.collections.is_empty() {
        ui.label(RichText::new("There is no collection yet. Create one in the sidebar first.").color(p().warn));
        buttons(ui, "Save", close);
        return None;
    }
    ui.label(RichText::new("Save to").color(p().text_weak).small());
    let col_name = collection
        .as_ref()
        .and_then(|c| st.collection(c))
        .map(|c| c.name.clone())
        .unwrap_or_else(|| "Pick a collection".into());
    egui::ComboBox::from_id_salt("saveas-col")
        .selected_text(col_name)
        .width(360.0)
        .show_ui(ui, |ui| {
            for c in &st.collections {
                if ui.selectable_label(collection.as_deref() == Some(c.id.as_str()), &c.name).clicked() {
                    *collection = Some(c.id.clone());
                    *parent = None;
                }
            }
        });
    if let Some(cid) = collection.clone() {
        let folders: Vec<(String, String)> = st
            .items
            .iter()
            .filter(|i| i.collection_id == cid && matches!(i.data, ItemData::Folder(_)))
            .map(|i| {
                (
                    i.id.clone(),
                    st.path_of(&i.id)
                        .into_iter()
                        .skip(1)
                        .chain([i.name.clone()])
                        .collect::<Vec<_>>()
                        .join(" / "),
                )
            })
            .collect();
        if !folders.is_empty() {
            let shown = parent
                .as_ref()
                .and_then(|p| folders.iter().find(|f| &f.0 == p))
                .map(|f| f.1.clone())
                .unwrap_or_else(|| "(top of the collection)".into());
            egui::ComboBox::from_id_salt("saveas-folder")
                .selected_text(shown)
                .width(360.0)
                .show_ui(ui, |ui| {
                    if ui.selectable_label(parent.is_none(), "(top of the collection)").clicked() {
                        *parent = None;
                    }
                    for (id, label) in &folders {
                        if ui.selectable_label(parent.as_deref() == Some(id.as_str()), label).clicked() {
                            *parent = Some(id.clone());
                        }
                    }
                });
        }
    }
    if buttons(ui, "Save", close) {
        if let Some(cid) = collection.clone() {
            let (p, n) = (parent.clone(), name.trim().to_string());
            return Some(Box::new(move |st| {
                st.save_as(tab, cid, p, if n.is_empty() { "New Request".into() } else { n })
            }));
        }
    }
    None
}

fn settings(ui: &mut Ui, st: &mut State, close: &mut bool) {
    title(ui, "Settings");
    let s = &mut st.settings;
    let before = s.clone();
    egui::Grid::new("settings-grid")
        .num_columns(2)
        .spacing([24.0, 12.0])
        .show(ui, |ui| {
            ui.label("Theme");
            ui.horizontal(|ui| {
                for k in [ThemeKind::Dark, ThemeKind::Light, ThemeKind::Ferrous] {
                    if ui.selectable_label(s.theme == k, k.label()).clicked() {
                        s.theme = k;
                        theme::apply(ui.ctx(), k);
                    }
                }
            });
            ui.end_row();
            ui.label("Check SSL certificates");
            let mut verify = !s.insecure;
            if ui.checkbox(&mut verify, "").changed() {
                s.insecure = !verify;
            }
            ui.end_row();
            ui.label("Follow redirects");
            ui.checkbox(&mut s.follow_redirects, "");
            ui.end_row();
            ui.label("Request timeout");
            ui.add(
                egui::DragValue::new(&mut s.timeout_ms)
                    .range(1000..=3_600_000)
                    .suffix(" ms")
                    .speed(100),
            );
            ui.end_row();
            ui.label("Response beside the request");
            ui.checkbox(&mut s.two_pane, "");
            ui.end_row();
        });
    if *s != before {
        s.save();
    }
    ui.add_space(10.0);
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if ui::button(ui, "Done").clicked() {
            *close = true;
        }
    });
}

const SHORTCUTS: [(&str, &str); 14] = [
    ("Ctrl+Enter", "Send"),
    ("Ctrl+S", "Save"),
    ("Ctrl+Shift+S", "Save as"),
    ("Ctrl+T", "New tab"),
    ("Ctrl+W", "Close tab"),
    ("Ctrl+Tab", "Next tab"),
    ("Ctrl+Shift+Tab", "Previous tab"),
    ("Ctrl+K", "Search"),
    ("Ctrl+L", "Go to the URL bar"),
    ("Ctrl+\\", "Show or hide the sidebar"),
    ("Ctrl+Alt+C", "Console"),
    ("Ctrl+Alt+V", "Response beside or below"),
    ("Ctrl+,", "Settings"),
    ("Middle click on a tab", "Close it"),
];

fn shortcuts(ui: &mut Ui, close: &mut bool) {
    title(ui, "Keyboard shortcuts");
    egui::Grid::new("keys")
        .num_columns(2)
        .striped(true)
        .spacing([24.0, 6.0])
        .show(ui, |ui| {
            for (k, what) in SHORTCUTS {
                ui.label(RichText::new(k).font(theme::mono(12.0)).color(p().accent));
                ui.label(what);
                ui.end_row();
            }
        });
    ui.add_space(10.0);
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if ui::button(ui, "Done").clicked() {
            *close = true;
        }
    });
}

fn under_the_hood(ui: &mut Ui, mem_mb: Option<u64>, started_s: Option<f32>, close: &mut bool) {
    title(ui, "Under the hood");
    ui.label(RichText::new("Apiferry is a native Rust app. No Electron, no WebView, no garbage collector: the window is drawn directly on the graphics card, and the app sleeps when nothing changes.").color(p().text));
    ui.add_space(10.0);
    egui::Grid::new("hood-stack").num_columns(2).spacing([24.0, 6.0]).show(ui, |ui| {
        for (what, crate_name) in [
            ("Drawing", "egui + eframe (OpenGL)"),
            ("Network", "tokio, reqwest, rustls"),
            ("Live sync", "tokio-tungstenite"),
            ("Scripts", "QuickJS (rquickjs)"),
            ("This computer", "the built-in Apiferry server, SQLite"),
        ] {
            ui.label(RichText::new(what).color(p().text_weak));
            ui.label(RichText::new(crate_name).font(theme::mono(12.0)));
            ui.end_row();
        }
    });
    ui.add_space(12.0);
    egui::Grid::new("hood-numbers")
        .num_columns(3)
        .striped(true)
        .spacing([24.0, 6.0])
        .show(ui, |ui| {
            ui.label("");
            ui.label(RichText::new("Apiferry").strong().color(p().accent));
            ui.label(RichText::new("Typical Electron client").strong().color(p().text_weak));
            ui.end_row();
            ui.label("Memory");
            ui.label(RichText::new(mem_mb.map(|m| format!("{m} MB")).unwrap_or_else(|| "-".into())).font(theme::mono(12.0)));
            ui.label(RichText::new("400 to 900 MB").font(theme::mono(12.0)).color(p().text_weak));
            ui.end_row();
            ui.label("Start-up");
            ui.label(RichText::new(started_s.map(|s| format!("{s:.2} s")).unwrap_or_else(|| "-".into())).font(theme::mono(12.0)));
            ui.label(RichText::new("3 to 10 s").font(theme::mono(12.0)).color(p().text_weak));
            ui.end_row();
            ui.label("Processes");
            ui.label(RichText::new("1").font(theme::mono(12.0)));
            ui.label(RichText::new("4 to 8").font(theme::mono(12.0)).color(p().text_weak));
            ui.end_row();
        });
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.hyperlink_to(
            "How we measure",
            "https://github.com/saikatnjm/apiferry/blob/main/docs/native-ui.md",
        );
        ui.label(RichText::new("·").color(p().text_faint));
        ui.hyperlink_to("Buy me a coffee", "https://buymeacoffee.com/njmsaikat");
    });
    ui.add_space(10.0);
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if ui::button(ui, "Close").clicked() {
            *close = true;
        }
    });
}
