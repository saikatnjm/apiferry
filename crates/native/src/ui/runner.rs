//! The Collection Runner tab, laid out like Postman's: the run order on the left (tick, drag to
//! reorder) and the run settings on the right (environment, iterations, delay, data file, stop
//! on failure); then the results: a summary, All / Passed / Failed / Skipped, and one row per
//! request that opens to show what was sent and what came back. The run itself is in
//! `crate::runner`.
use crate::runner::{self, Filter, Page, RunRow, Runner};
use crate::state::State;
use crate::theme::{self, p};
use crate::ui::{self, filepick};
use crate::widgets::{self, TabItem};
use eframe::egui::{self, pos2, vec2, Rect, RichText, Sense, Stroke, Ui};
use std::time::Duration;

/// Newest results listed (the summary counts all of them).
const SHOWN: usize = 500;

/// What the person asked for this frame; done after drawing.
enum Act {
    Run,
    ResetOrder,
    PickData,
    Export,
}

/// A run-order row being dragged (its index).
#[derive(Clone)]
struct OrderDrag(usize);

/// Draw the runner tab `key`.
pub fn show(ui: &mut Ui, st: &mut State, key: u64) {
    take_picked_files(ui, st, key);
    let Some(r) = st.tab(key).and_then(|t| t.runner.as_deref()) else {
        return;
    };
    let title = title(st, r);
    let mut act = None;
    match r.page {
        Page::Setup => {
            let rows = order_rows(st, r);
            let envs: Vec<(String, String)> = st.envs.iter().map(|e| (e.id.clone(), e.name.clone())).collect();
            let Some(r) = st.tab_mut(key).and_then(|t| t.runner.as_deref_mut()) else {
                return;
            };
            setup(ui, r, &title, &rows, &envs, &mut act);
        }
        Page::Results => {
            let Some(r) = st.tab_mut(key).and_then(|t| t.runner.as_deref_mut()) else {
                return;
            };
            results(ui, r, &title, &mut act);
        }
    }
    match act {
        Some(Act::Run) => runner::start(st, key, ui.ctx()),
        Some(Act::ResetOrder) => {
            if let Some(mut r) = st.tab_mut(key).and_then(|t| t.runner.take()) {
                r.reset_order(st);
                if let Some(t) = st.tab_mut(key) {
                    t.runner = Some(r);
                }
            }
        }
        Some(Act::PickData) => filepick::open(
            ui.ctx(),
            filepick::FilePick::open_file(filepick::Purpose::Field(data_id(key)), "Select a data file", &["csv", "json"]),
        ),
        Some(Act::Export) => {
            let name = format!(
                "{}-run-results.json",
                title.replace(|c: char| !c.is_alphanumeric() && c != '-', "_")
            );
            filepick::open(
                ui.ctx(),
                filepick::FilePick::save_file(filepick::Purpose::Field(export_id(key)), "Export the run results", &name),
            );
        }
        None => {}
    }
}

fn data_id(key: u64) -> egui::Id {
    egui::Id::unique(("runner-data", key))
}

fn export_id(key: u64) -> egui::Id {
    egui::Id::unique(("runner-export", key))
}

/// A data file or an export path picked in the file dialog.
fn take_picked_files(ui: &Ui, st: &mut State, key: u64) {
    if let Some(path) = filepick::take(ui.ctx(), data_id(key)) {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let parsed = std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|t| apiferry_core::datafile::parse(&t));
        match parsed {
            Ok(rows) => {
                if let Some(r) = st.tab_mut(key).and_then(|t| t.runner.as_deref_mut()) {
                    r.iterations = rows.len().max(1);
                    r.data = rows;
                    r.data_name = name;
                }
            }
            Err(e) => st.error(format!("{name}: {e}")),
        }
    }
    if let Some(path) = filepick::take(ui.ctx(), export_id(key)) {
        let Some(r) = st.tab(key).and_then(|t| t.runner.as_deref()) else {
            return;
        };
        let json = runner::results_json(&title(st, r), &r.env_name, r.iterations, &r.progress());
        match std::fs::write(&path, serde_json::to_string_pretty(&json).unwrap_or_default()) {
            Ok(()) => st.toast(format!("Exported to {}", path.display())),
            Err(e) => st.error(format!("Couldn't save the file: {e}")),
        }
    }
}

/// "Collection" or "Collection / Folder".
fn title(st: &State, r: &Runner) -> String {
    let col = st.collection(&r.collection).map(|c| c.name.clone()).unwrap_or_default();
    match r.folder.as_deref().and_then(|f| st.item(f)) {
        Some(f) => format!("{col} / {}", f.name),
        None => col,
    }
}

/// (method, name) of each run-order entry ("" when it was deleted).
fn order_rows(st: &State, r: &Runner) -> Vec<(String, String)> {
    r.order
        .iter()
        .map(|(id, _)| match st.item(id) {
            Some(it) => match &it.data {
                apiferry_core::ItemData::Request(d) => (d.method.clone(), it.name.clone()),
                apiferry_core::ItemData::Folder(_) => (String::new(), it.name.clone()),
            },
            None => (String::new(), "(deleted)".into()),
        })
        .collect()
}

fn head(ui: &mut Ui, title: &str) {
    ui.label(RichText::new("Runner").color(p().text_faint).small());
    ui.label(RichText::new(title).color(p().text).strong().size(17.0));
    ui.add_space(8.0);
}

// ---------- setup ----------

fn setup(ui: &mut Ui, r: &mut Runner, title: &str, rows: &[(String, String)], envs: &[(String, String)], act: &mut Option<Act>) {
    head(ui, title);
    let full = ui.available_rect_before_wrap();
    let split = (full.width() * 0.55).max(320.0).min(full.width() - 300.0);
    let left = Rect::from_min_max(full.min, pos2(full.min.x + split - 12.0, full.max.y));
    let right = Rect::from_min_max(pos2(full.min.x + split + 12.0, full.min.y), full.max);
    let mut lu = ui.new_child(egui::UiBuilder::new().max_rect(left).id_salt("run-order"));
    run_order(&mut lu, r, rows, act);
    ui.painter().vline(full.min.x + split, full.y_range(), Stroke::new(1.0, p().border));
    let mut ru = ui.new_child(egui::UiBuilder::new().max_rect(right).id_salt("run-settings"));
    egui::ScrollArea::vertical()
        .id_salt("run-settings-scroll")
        .auto_shrink(false)
        .show(&mut ru, |ui| settings(ui, r, title, envs, act));
}

fn run_order(ui: &mut Ui, r: &mut Runner, rows: &[(String, String)], act: &mut Option<Act>) {
    ui.horizontal(|ui| {
        let on = r.order.iter().filter(|x| x.1).count();
        ui.label(RichText::new("Run order").color(p().text).strong());
        ui.label(
            RichText::new(format!("{on} of {} selected", r.order.len()))
                .color(p().text_faint)
                .small(),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui::link(ui, "Reset")
                .on_hover_text("Back to the sidebar order, all selected")
                .clicked()
            {
                *act = Some(Act::ResetOrder);
            }
            if ui::link(ui, "Select all").clicked() {
                r.order.iter_mut().for_each(|x| x.1 = true);
            }
            if ui::link(ui, "Deselect all").clicked() {
                r.order.iter_mut().for_each(|x| x.1 = false);
            }
        });
    });
    ui.add_space(4.0);
    if r.order.is_empty() {
        ui::empty_state(ui, "runner", "Nothing to run", "There are no requests here yet.", None);
        return;
    }
    let mut moved = None;
    egui::ScrollArea::vertical()
        .id_salt("run-order-list")
        .auto_shrink(false)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (i, (method, name)) in rows.iter().enumerate() {
                let Some(entry) = r.order.get_mut(i) else { break };
                if let Some(m) = order_row(ui, i, &mut entry.1, method, name) {
                    moved = Some(m);
                }
            }
        });
    if let Some((from, to)) = moved {
        move_entry(&mut r.order, from, to);
    }
}

/// One run-order row. Returns (from, to) when a dragged row was dropped on it.
fn order_row(ui: &mut Ui, i: usize, on: &mut bool, method: &str, name: &str) -> Option<(usize, usize)> {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click_and_drag());
    resp.dnd_set_drag_payload(OrderDrag(i));
    if resp.hovered() {
        ui.painter().rect_filled(rect, theme::RADIUS_SM, p().raised);
    }
    ui::icon_at(
        ui,
        "drag-handle",
        Rect::from_center_size(pos2(rect.min.x + 10.0, rect.center().y), vec2(12.0, 12.0)),
        p().text_faint,
    );
    let mut cb = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(Rect::from_min_size(pos2(rect.min.x + 22.0, rect.min.y + 5.0), vec2(22.0, 20.0)))
            .id_salt(("run-tick", i)),
    );
    cb.checkbox(on, "");
    let color = if *on { p().text } else { p().text_faint };
    ui.painter().text(
        pos2(rect.min.x + 50.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        theme::method_short(method),
        theme::mono(10.5),
        theme::method_color(method),
    );
    ui.painter().text(
        pos2(rect.min.x + 92.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        name,
        theme::body(13.0),
        color,
    );
    if resp.clicked() {
        *on = !*on;
    }
    if resp.dnd_hover_payload::<OrderDrag>().is_some() {
        ui.painter().hline(rect.x_range(), rect.min.y, Stroke::new(2.0, p().accent));
    }
    resp.dnd_release_payload::<OrderDrag>().map(|d| (d.0, i))
}

/// Move an entry to where another one is (dropped above it).
fn move_entry<T>(v: &mut Vec<T>, from: usize, to: usize) {
    if from >= v.len() || to >= v.len() || from == to {
        return;
    }
    let x = v.remove(from);
    let to = if to > from { to - 1 } else { to };
    v.insert(to.min(v.len()), x);
}

fn settings(ui: &mut Ui, r: &mut Runner, title: &str, envs: &[(String, String)], act: &mut Option<Act>) {
    ui.label(RichText::new("Run configuration").color(p().text).strong());
    ui.add_space(8.0);
    egui::Grid::new("run-config").num_columns(2).spacing([16.0, 12.0]).show(ui, |ui| {
        ui.label(RichText::new("Environment").color(p().text_weak));
        let shown = r
            .env
            .as_ref()
            .and_then(|id| envs.iter().find(|e| &e.0 == id))
            .map(|e| e.1.clone())
            .unwrap_or_else(|| "No environment".into());
        egui::ComboBox::from_id_salt("run-env")
            .selected_text(shown)
            .width(200.0)
            .show_ui(ui, |ui| {
                if ui.selectable_label(r.env.is_none(), "No environment").clicked() {
                    r.env = None;
                }
                for (id, name) in envs {
                    if ui.selectable_label(r.env.as_ref() == Some(id), name).clicked() {
                        r.env = Some(id.clone());
                    }
                }
            });
        ui.end_row();
        ui.label(RichText::new("Iterations").color(p().text_weak));
        ui.add(egui::DragValue::new(&mut r.iterations).range(1..=10_000));
        ui.end_row();
        ui.label(RichText::new("Delay").color(p().text_weak));
        ui.add(egui::DragValue::new(&mut r.delay_ms).range(0..=600_000).speed(10).suffix(" ms"));
        ui.end_row();
        ui.label(RichText::new("Data").color(p().text_weak));
        ui.horizontal(|ui| {
            if ui::button(ui, "Select File").clicked() {
                *act = Some(Act::PickData);
            }
            if !r.data_name.is_empty() {
                ui.label(RichText::new(format!("{} · {} rows", r.data_name, r.data.len())).color(p().text_weak));
                if ui::icon_button(ui, "close", "Remove the data file").clicked() {
                    r.data.clear();
                    r.data_name.clear();
                }
            }
        });
        ui.end_row();
    });
    ui.label(
        RichText::new("CSV with a header row, or a JSON array of objects. Each row is one iteration: use {{column}} or pm.iterationData.get(\"column\").")
            .color(p().text_faint)
            .small(),
    );
    if let Some(first) = r.data.first() {
        let cols: Vec<&str> = first.keys().map(String::as_str).collect();
        ui.label(RichText::new(format!("Columns: {}", cols.join(", "))).color(p().text_weak).small());
    }
    ui.add_space(10.0);
    ui.checkbox(&mut r.stop_on_failure, "Stop the run if something fails");
    ui.label(
        RichText::new("A request that can't be sent, a script error or a failed test.")
            .color(p().text_faint)
            .small(),
    );
    ui.add_space(4.0);
    ui.checkbox(&mut r.keep_vars, "Keep variable values");
    ui.label(
        RichText::new("Values scripts set during the run stay afterwards, as when you send by hand.")
            .color(p().text_faint)
            .small(),
    );
    ui.add_space(14.0);
    let selected = r.order.iter().any(|x| x.1);
    let label = format!("Run {}", short(title, 40));
    let run = ui
        .add_enabled_ui(selected, |ui| ui::accent_button(ui, &label, ui.available_width().min(320.0)))
        .inner;
    if run.clicked() && selected {
        *act = Some(Act::Run);
    }
    if !r.progress().rows.is_empty() && ui::link(ui, "View last results").clicked() {
        r.page = Page::Results;
    }
}

fn short(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let cut: String = s.chars().take(max).collect();
    format!("{cut}…")
}

// ---------- results ----------

fn results(ui: &mut Ui, r: &mut Runner, title: &str, act: &mut Option<Act>) {
    let running = r.running();
    if running {
        // the duration counter ticks while a run goes on (and only then)
        ui.ctx().request_repaint_after(Duration::from_millis(500));
    }
    ui.horizontal(|ui| {
        ui.vertical(|ui| head(ui, &format!("{title} - Run results")));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if running {
                if ui::button(ui, "Stop").clicked() {
                    r.stop();
                }
            } else {
                if ui::accent_button(ui, "Run Again", 100.0).clicked() {
                    *act = Some(Act::Run);
                }
                if ui::button(ui, "New Run").on_hover_text("Change the run settings").clicked() {
                    r.page = Page::Setup;
                }
                if ui::button(ui, "Export Results").clicked() {
                    *act = Some(Act::Export);
                }
            }
        });
    });
    let progress = r.progress.clone();
    let pg = runner_lock(&progress);
    let totals = pg.totals();
    summary(ui, r.iterations, &pg, totals);
    if let Some(s) = &pg.stopped {
        ui.label(RichText::new(s).color(p().warn));
    }
    ui.add_space(6.0);
    let order = [Filter::All, Filter::Passed, Filter::Failed, Filter::Skipped];
    let mut sel = order.iter().position(|f| *f == r.filter).unwrap_or(0);
    let n = |f: Filter| pg.rows.iter().filter(|x| row_matches(x, f)).count();
    let items = [
        TabItem::new("All").count(pg.rows.len()),
        TabItem::new("Passed").count(n(Filter::Passed)),
        TabItem::new("Failed").count(n(Filter::Failed)),
        TabItem::new("Skipped").count(n(Filter::Skipped)),
    ];
    if widgets::sub_tabs(ui, &mut sel, &items).changed() {
        r.filter = order[sel];
    }
    ui.add_space(4.0);
    let filter = r.filter;
    let open = &mut r.open;
    egui::ScrollArea::vertical().id_salt("run-rows").auto_shrink(false).show(ui, |ui| {
        let first = pg.rows.len().saturating_sub(SHOWN);
        if first > 0 {
            ui.label(
                RichText::new(format!(
                    "Showing the newest {SHOWN} results ({first} earlier ones are counted above)."
                ))
                .color(p().text_faint)
                .small(),
            );
        }
        let mut last_iter = None;
        for (i, row) in pg.rows.iter().enumerate().skip(first) {
            if !row_matches(row, filter) {
                continue;
            }
            if last_iter != Some(row.iteration) {
                ui.add_space(8.0);
                ui.label(
                    RichText::new(format!("Iteration {}", row.iteration + 1))
                        .color(p().text_weak)
                        .strong(),
                );
                last_iter = Some(row.iteration);
            }
            result_row(ui, i, row, filter, open);
        }
        if pg.rows.is_empty() && !running {
            ui.add_space(20.0);
            ui.label(RichText::new("Nothing ran.").color(p().text_faint));
        }
    });
}

fn runner_lock(m: &std::sync::Mutex<runner::Progress>) -> std::sync::MutexGuard<'_, runner::Progress> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn summary(ui: &mut Ui, iterations: usize, pg: &runner::Progress, t: runner::Totals) {
    let ms = pg.duration_ms();
    let duration = if ms < 1000 {
        format!("{ms} ms")
    } else {
        format!("{:.1} s", ms as f64 / 1000.0)
    };
    ui.horizontal(|ui| {
        for (label, value, color) in [
            ("Iterations", iterations.to_string(), p().text),
            ("Duration", duration, p().text),
            ("Requests", t.requests.to_string(), p().text),
            ("Tests passed", t.passed.to_string(), p().ok),
            ("Tests failed", t.failed.to_string(), if t.failed > 0 { p().err } else { p().text }),
            ("Errors", t.errors.to_string(), if t.errors > 0 { p().err } else { p().text }),
            ("Avg. response time", format!("{} ms", t.avg_ms), p().text),
        ] {
            egui::Frame::new()
                .fill(p().raised)
                .corner_radius(theme::RADIUS)
                .inner_margin(egui::Margin::symmetric(12, 6))
                .show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(label).color(p().text_faint).small());
                        ui.label(RichText::new(value).color(color).font(theme::mono(15.0)).strong());
                    });
                });
        }
        if pg.running {
            ui.add(egui::Spinner::new().color(p().accent));
            ui.label(RichText::new(format!("Running {}…", pg.current)).color(p().text_weak));
        }
    });
}

/// Does a result row belong under this filter?
fn row_matches(r: &RunRow, f: Filter) -> bool {
    match f {
        Filter::All => true,
        Filter::Passed => r.tests.iter().any(|t| t.passed && !t.skipped),
        Filter::Failed => r.failed(),
        Filter::Skipped => r.skipped || r.tests.iter().any(|t| t.skipped),
    }
}

fn result_row(ui: &mut Ui, i: usize, row: &RunRow, filter: Filter, open: &mut std::collections::HashSet<usize>) {
    let is_open = open.contains(&i);
    let line = ui
        .horizontal(|ui| {
            ui.set_min_height(26.0);
            ui::icon_at(
                ui,
                if is_open { "chevron-down" } else { "chevron-right" },
                Rect::from_center_size(pos2(ui.cursor().min.x + 6.0, ui.cursor().center().y + 1.0), vec2(12.0, 12.0)),
                p().text_faint,
            );
            ui.add_space(16.0);
            ui.label(
                RichText::new(theme::method_short(&row.method))
                    .font(theme::mono(11.0))
                    .color(theme::method_color(&row.method)),
            );
            ui.label(RichText::new(&row.name).color(p().text));
            ui.label(RichText::new(short(&row.url, 80)).color(p().text_faint).small());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(14.0); // clear of the scroll bar
                if row.skipped {
                    ui.label(RichText::new("Skipped").color(p().text_faint));
                } else if row.status > 0 {
                    ui.label(RichText::new(ui::human_size(row.size)).font(theme::mono(12.0)).color(p().text_weak));
                    ui.label(
                        RichText::new(format!("{} ms", row.time_ms))
                            .font(theme::mono(12.0))
                            .color(p().text_weak),
                    );
                    widgets::status_pill(ui, row.status, &row.status_text);
                } else {
                    ui.label(RichText::new("Not sent").color(p().err));
                }
            });
        })
        .response;
    let click = ui.interact(line.rect, egui::Id::unique(("run-row", i)), Sense::click());
    if click.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !open.remove(&i) {
        open.insert(i);
    }
    ui.indent(("run-row-body", i), |ui| {
        if let Some(e) = &row.error {
            ui.label(RichText::new(e).color(p().err).font(theme::mono(12.0)));
        }
        for t in row.tests.iter().filter(|t| test_matches(t, filter)) {
            ui.horizontal(|ui| {
                let (label, color) = if t.skipped {
                    ("SKIPPED", p().text_faint)
                } else if t.passed {
                    ("PASS", p().ok)
                } else {
                    ("FAIL", p().err)
                };
                ui.label(RichText::new(label).font(theme::mono(11.0)).color(color).strong());
                ui.label(RichText::new(&t.name).color(p().text));
                if let Some(e) = &t.error {
                    ui.label(RichText::new(format!("| {e}")).color(p().text_weak));
                }
            });
        }
        if is_open {
            details(ui, i, row);
        }
    });
    ui.separator();
}

fn test_matches(t: &crate::script::TestResult, f: Filter) -> bool {
    match f {
        Filter::Passed => t.passed && !t.skipped,
        Filter::Failed => !t.passed && !t.skipped,
        Filter::Skipped => t.skipped,
        Filter::All => true,
    }
}

/// What was sent and what came back.
fn details(ui: &mut Ui, i: usize, row: &RunRow) {
    egui::Frame::new()
        .fill(p().surface)
        .stroke(Stroke::new(1.0, p().border))
        .corner_radius(theme::RADIUS)
        .inner_margin(8)
        .show(ui, |ui| {
            ui.label(RichText::new(&row.url).font(theme::mono(12.0)).color(p().text));
            for (label, list) in [
                ("Request headers", &row.request_headers),
                ("Response headers", &row.response_headers),
            ] {
                if list.is_empty() {
                    continue;
                }
                ui.add_space(4.0);
                ui.label(RichText::new(label).color(p().text_weak).small());
                egui::Grid::new(("run-hdr", i, label))
                    .num_columns(2)
                    .spacing([16.0, 2.0])
                    .show(ui, |ui| {
                        for (k, v) in list {
                            ui.label(RichText::new(k).font(theme::mono(11.5)).color(p().text));
                            ui.label(RichText::new(v).font(theme::mono(11.5)).color(p().text_weak));
                            ui.end_row();
                        }
                    });
            }
            if !row.body.is_empty() {
                ui.add_space(4.0);
                ui.label(RichText::new("Response body (start)").color(p().text_weak).small());
                ui.label(RichText::new(&row.body).font(theme::mono(11.5)).color(p().text_weak));
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::TestResult;

    #[test]
    fn dragging_moves_above_the_target() {
        let mut v = vec!["a", "b", "c", "d"];
        move_entry(&mut v, 0, 2);
        assert_eq!(v, ["b", "a", "c", "d"]);
        move_entry(&mut v, 3, 0);
        assert_eq!(v, ["d", "b", "a", "c"]);
        move_entry(&mut v, 9, 0);
        assert_eq!(v.len(), 4);
    }

    #[test]
    fn filters_pick_rows() {
        let pass = TestResult {
            name: "ok".into(),
            passed: true,
            ..Default::default()
        };
        let fail = TestResult {
            name: "bad".into(),
            ..Default::default()
        };
        let a = RunRow {
            tests: vec![pass.clone()],
            ..Default::default()
        };
        let b = RunRow {
            tests: vec![pass, fail],
            ..Default::default()
        };
        let c = RunRow {
            skipped: true,
            ..Default::default()
        };
        let d = RunRow {
            error: Some("refused".into()),
            ..Default::default()
        };
        let rows = [a, b, c, d];
        let count = |f| rows.iter().filter(|r| row_matches(r, f)).count();
        assert_eq!(
            (
                count(Filter::All),
                count(Filter::Passed),
                count(Filter::Failed),
                count(Filter::Skipped)
            ),
            (4, 2, 2, 1)
        );
    }
}
