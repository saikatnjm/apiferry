//! Prototype: the Apiferry desktop UI drawn natively with egui, with no WebView, to measure how much
//! memory a native UI saves. It reuses apiferry-core for everything that isn't drawing: importers,
//! variables, auth, the HTTP engine and the no-code captures (e.g. a sign-in's token).
//!
//!   apiferry-native [file to import ...]    (default: examples/demo-collection.json + demo-environment.json)
//!
//! Not done here (it's a prototype): team sync, saving, scripts beyond `pm.environment.set` captures,
//! form-data and file bodies, GraphQL / WebSocket / gRPC.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use apiferry_core::capture;
use apiferry_core::import::{import_text, ImportedItem};
use apiferry_core::model::{Auth, Body, ItemData, KV, RequestData, SendResponse};
use apiferry_core::resolve::{build_request, Vars};
use eframe::egui::{self, Color32, RichText};
use std::sync::mpsc;

const METHODS: [&str; 7] = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];

/// One row of the collection tree, flattened. `parent` points at the folder or collection row.
struct Node {
    name: String,
    depth: usize,
    parent: Option<usize>,
    /// The collection this row belongs to (index into `App::collections`).
    col: usize,
    data: Option<ItemData>, // None: the collection row itself
}

struct Collection {
    auth: Auth,
    variables: Vec<KV>,
}

struct Env {
    name: String,
    vars: Vec<KV>,
}

struct App {
    nodes: Vec<Node>,
    collections: Vec<Collection>,
    envs: Vec<Env>,
    env: Option<usize>,
    open: Option<usize>,
    /// The open request, as edited (not written back: nothing is saved in the prototype).
    draft: Option<RequestData>,
    tab: Tab,
    sending: bool,
    result: Option<Result<SendResponse, String>>,
    pretty: String,
    rx: Option<mpsc::Receiver<Result<SendResponse, String>>>,
    import_path: String,
    notice: String,
    /// Benchmark mode (APIFERRY_BENCH_ROUNDS=n): send every request n times, then write
    /// "<count> sent" to APIFERRY_BENCH_OUT. Lets a script measure memory while the app is used.
    bench_left: usize,
    bench_next: usize,
    bench_sent: usize,
}

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Headers,
    Body,
    Auth,
}

fn method_color(m: &str) -> Color32 {
    match m {
        "GET" => Color32::from_rgb(52, 211, 153),
        "POST" => Color32::from_rgb(251, 191, 36),
        "PUT" | "PATCH" => Color32::from_rgb(96, 165, 250),
        "DELETE" => Color32::from_rgb(248, 113, 113),
        _ => Color32::GRAY,
    }
}

impl App {
    fn new(files: Vec<String>) -> Self {
        let mut app = App {
            nodes: vec![], collections: vec![], envs: vec![], env: None, open: None, draft: None, tab: Tab::Body,
            sending: false, result: None, pretty: String::new(), rx: None, import_path: String::new(), notice: String::new(),
            bench_left: std::env::var("APIFERRY_BENCH_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(0), bench_next: 0, bench_sent: 0,
        };
        for f in files {
            app.import_file(&f);
        }
        app
    }

    fn import_file(&mut self, path: &str) {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) => return self.notice = format!("{path}: {e}"),
        };
        match import_text(&text, None) {
            Ok(r) => {
                for c in r.collections {
                    let col = self.collections.len();
                    self.collections.push(Collection { auth: c.auth, variables: c.variables });
                    let root = self.nodes.len();
                    self.nodes.push(Node { name: c.name, depth: 0, parent: None, col, data: None });
                    self.add_items(c.items, root, 1, col);
                }
                for e in r.environments {
                    self.envs.push(Env { name: e.name, vars: e.variables });
                    if self.env.is_none() {
                        self.env = Some(self.envs.len() - 1);
                    }
                }
                self.notice = format!("Imported {path} ({})", r.format);
            }
            Err(e) => self.notice = format!("{path}: {e}"),
        }
    }

    fn add_items(&mut self, items: Vec<ImportedItem>, parent: usize, depth: usize, col: usize) {
        for it in items {
            let me = self.nodes.len();
            self.nodes.push(Node { name: it.name, depth, parent: Some(parent), col, data: Some(it.data) });
            self.add_items(it.children, me, depth + 1, col);
        }
    }

    /// The auth that applies to a request: its own, else the nearest folder's, else the collection's.
    fn effective_auth(&self, node: usize, own: &Auth) -> Auth {
        if !matches!(own, Auth::Inherit) {
            return own.clone();
        }
        let mut at = self.nodes[node].parent;
        while let Some(p) = at {
            if let Some(ItemData::Folder(f)) = &self.nodes[p].data {
                if !matches!(f.auth, Auth::Inherit) {
                    return f.auth.clone();
                }
            }
            at = self.nodes[p].parent;
        }
        let c = &self.collections[self.nodes[node].col].auth;
        if matches!(c, Auth::Inherit) { Auth::None } else { c.clone() }
    }

    fn vars(&self, node: usize) -> Vars {
        let env = self.env.map(|i| self.envs[i].vars.as_slice());
        Vars::new(env, &self.collections[self.nodes[node].col].variables)
    }

    fn send(&mut self, ctx: &egui::Context) {
        let (Some(node), Some(draft)) = (self.open, self.draft.clone()) else { return };
        let req = build_request(&draft, &self.effective_auth(node, &draft.auth), &self.vars(node));
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        // One short-lived thread per send: nothing runs between sends, so the app idles at 0% CPU.
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build();
            let out = match rt {
                Ok(rt) => rt.block_on(apiferry_core::engine::send(req)),
                Err(e) => Err(e.to_string()),
            };
            let _ = tx.send(out);
            ctx.request_repaint();
        });
        self.rx = Some(rx);
        self.sending = true;
    }

    fn received(&mut self, res: Result<SendResponse, String>) {
        self.sending = false;
        self.rx = None;
        if let (Ok(resp), Some(d)) = (&res, &self.draft) {
            // captures: the request's own, plus `pm.environment.set(...)` lines in its test script
            let mut caps = d.captures.clone();
            caps.extend(capture::from_script(&d.test_script));
            if let Some(env) = self.env {
                for c in caps.iter().filter(|c| c.enabled) {
                    if let Some(v) = capture::extract(resp, &c.from) {
                        let vars = &mut self.envs[env].vars;
                        match vars.iter_mut().find(|k| k.key == c.var) {
                            Some(k) => k.value = v,
                            None => vars.push(KV { key: c.var.clone(), value: v, enabled: true, ..Default::default() }),
                        }
                        self.notice = format!("Saved {{{{{}}}}} from the response", c.var);
                    }
                }
            }
            self.pretty = match serde_json::from_str::<serde_json::Value>(&resp.body) {
                Ok(v) if !resp.body_is_base64 => serde_json::to_string_pretty(&v).unwrap_or_else(|_| resp.body.clone()),
                _ => resp.body.clone(),
            };
        }
        self.result = Some(res);
    }

    fn bench_step(&mut self, ctx: &egui::Context) {
        let reqs: Vec<usize> = (0..self.nodes.len()).filter(|&i| matches!(self.nodes[i].data, Some(ItemData::Request(_)))).collect();
        if reqs.is_empty() {
            self.bench_left = 0;
            return;
        }
        if self.bench_next >= reqs.len() {
            self.bench_next = 0;
            self.bench_left -= 1;
            if self.bench_left == 0 {
                if let Ok(out) = std::env::var("APIFERRY_BENCH_OUT") {
                    let _ = std::fs::write(out, format!("{} sent", self.bench_sent));
                }
                return;
            }
        }
        self.open_node(reqs[self.bench_next]);
        self.bench_next += 1;
        self.bench_sent += 1;
        self.send(ctx);
    }

    fn open_node(&mut self, i: usize) {
        if let Some(ItemData::Request(r)) = &self.nodes[i].data {
            self.open = Some(i);
            self.draft = Some(r.clone());
            self.result = None;
            self.pretty.clear();
            self.tab = if matches!(r.body, Body::None) { Tab::Headers } else { Tab::Body };
        }
    }

    fn tree(&mut self, ui: &mut egui::Ui) {
        let mut clicked = None;
        let mut hidden_below: Option<usize> = None; // depth under a closed folder
        for (i, n) in self.nodes.iter().enumerate() {
            if let Some(d) = hidden_below {
                if n.depth > d {
                    continue;
                }
                hidden_below = None;
            }
            let indent = n.depth as f32 * 14.0;
            ui.horizontal(|ui| {
                ui.add_space(indent);
                match &n.data {
                    Some(ItemData::Request(r)) => {
                        let label = RichText::new(format!("{:<6}", r.method)).monospace().small().color(method_color(&r.method));
                        ui.label(label);
                        if ui.selectable_label(self.open == Some(i), &n.name).clicked() {
                            clicked = Some(i);
                        }
                    }
                    other => {
                        let id = ui.make_persistent_id(("node", i));
                        let mut open = ui.data_mut(|d| *d.get_persisted_mut_or(id, true));
                        let text = if other.is_none() { RichText::new(&n.name).strong() } else { RichText::new(&n.name) };
                        if ui.selectable_label(false, format!("{} ", if open { "▾" } else { "▸" })).clicked() | ui.label(text).clicked() {
                            open = !open;
                            ui.data_mut(|d| d.insert_persisted(id, open));
                        }
                        if !open {
                            hidden_below = Some(n.depth);
                        }
                    }
                }
            });
        }
        if let Some(i) = clicked {
            self.open_node(i);
        }
    }

    fn request_editor(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let sending = self.sending;
        let Some(d) = self.draft.as_mut() else {
            ui.centered_and_justified(|ui| ui.weak("Pick a request on the left"));
            return;
        };
        let mut send = false;
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("method").width(86.0).selected_text(RichText::new(&d.method).strong().color(method_color(&d.method)))
                .show_ui(ui, |ui| {
                    for m in METHODS {
                        ui.selectable_value(&mut d.method, m.to_string(), RichText::new(m).color(method_color(m)));
                    }
                });
            let url = ui.add(egui::TextEdit::singleline(&mut d.url).desired_width(ui.available_width() - 80.0).hint_text("Enter URL").font(egui::TextStyle::Monospace));
            if url.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                send = true;
            }
            if ui.add_enabled(!sending, egui::Button::new(RichText::new(if sending { "Sending" } else { "Send" }).strong())).clicked() {
                send = true;
            }
        });
        if ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Enter)) {
            send = true;
        }
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.tab, Tab::Headers, format!("Headers ({})", d.headers.iter().filter(|h| h.enabled && !h.key.is_empty()).count()));
            ui.selectable_value(&mut self.tab, Tab::Body, "Body");
            ui.selectable_value(&mut self.tab, Tab::Auth, "Auth");
        });
        ui.separator();
        match self.tab {
            Tab::Headers => {
                let mut remove = None;
                egui::Grid::new("headers").num_columns(4).striped(true).show(ui, |ui| {
                    for (i, h) in d.headers.iter_mut().enumerate() {
                        ui.checkbox(&mut h.enabled, "");
                        ui.add(egui::TextEdit::singleline(&mut h.key).desired_width(180.0).hint_text("Key"));
                        ui.add(egui::TextEdit::singleline(&mut h.value).desired_width(320.0).hint_text("Value"));
                        if ui.small_button("✕").clicked() {
                            remove = Some(i);
                        }
                        ui.end_row();
                    }
                });
                if let Some(i) = remove {
                    d.headers.remove(i);
                }
                if ui.button("+ Add header").clicked() {
                    d.headers.push(KV { enabled: true, ..Default::default() });
                }
            }
            Tab::Body => match &mut d.body {
                Body::Raw { text, lang } => {
                    ui.small(format!("raw · {lang}"));
                    egui::ScrollArea::vertical().id_salt("reqbody").max_height(220.0).show(ui, |ui| {
                        ui.add(egui::TextEdit::multiline(text).code_editor().desired_width(f32::INFINITY).desired_rows(8));
                    });
                }
                Body::None => {
                    ui.weak("This request has no body.");
                    if ui.button("Add a JSON body").clicked() {
                        d.body = Body::Raw { text: "{\n  \n}".into(), lang: "json".into() };
                    }
                }
                _ => {
                    ui.weak("This body type isn't editable in the prototype (it is still sent).");
                }
            },
            Tab::Auth => {
                ui.label(match &d.auth {
                    Auth::Inherit => "Inherit auth from parent".to_string(),
                    Auth::None => "No auth".to_string(),
                    Auth::Bearer { token } => format!("Bearer token: {token}"),
                    other => format!("{other:?}").chars().take(80).collect(),
                });
            }
        }
        if send && !sending {
            self.send(&ctx);
        }
    }

    fn response(&mut self, ui: &mut egui::Ui) {
        match &self.result {
            None if self.sending => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Sending request…");
                });
            }
            None => {
                ui.weak("Response: send a request to see it here.");
            }
            Some(Err(e)) => {
                ui.colored_label(Color32::from_rgb(248, 113, 113), format!("Could not send: {e}"));
            }
            Some(Ok(r)) => {
                let ok = (200..300).contains(&r.status);
                ui.horizontal(|ui| {
                    ui.strong("Response");
                    ui.add_space(12.0);
                    ui.colored_label(if ok { Color32::from_rgb(52, 211, 153) } else { Color32::from_rgb(248, 113, 113) }, format!("{} {}", r.status, r.status_text));
                    ui.label(format!("· {} ms · {} B", r.time_ms, r.size));
                });
                ui.collapsing(format!("Headers ({})", r.headers.len()), |ui| {
                    for (k, v) in &r.headers {
                        ui.horizontal_wrapped(|ui| {
                            ui.monospace(RichText::new(k).strong());
                            ui.monospace(v);
                        });
                    }
                });
                egui::ScrollArea::both().id_salt("respbody").auto_shrink(false).show(ui, |ui| {
                    // read-only, but selectable and copyable
                    ui.add(egui::TextEdit::multiline(&mut self.pretty.as_str()).code_editor().desired_width(f32::INFINITY));
                });
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if let Some(res) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.received(res);
        }
        if self.bench_left > 0 && !self.sending {
            self.bench_step(ui.ctx());
        }
        egui::Panel::top("bar").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong("Apiferry");
                ui.weak("native prototype");
                ui.separator();
                ui.add(egui::TextEdit::singleline(&mut self.import_path).hint_text("path to a collection or environment file").desired_width(300.0));
                if ui.button("Import").clicked() && !self.import_path.trim().is_empty() {
                    let p = std::mem::take(&mut self.import_path);
                    self.import_file(p.trim());
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let name = self.env.map(|i| self.envs[i].name.clone()).unwrap_or_else(|| "No environment".into());
                    egui::ComboBox::from_id_salt("env").selected_text(name).width(200.0).show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.env, None, "No environment");
                        for (i, e) in self.envs.iter().enumerate() {
                            ui.selectable_value(&mut self.env, Some(i), &e.name);
                        }
                    });
                });
            });
        });
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.small(if self.notice.is_empty() { "Ready" } else { &self.notice });
        });
        egui::Panel::left("tree").resizable(true).default_size(270.0).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("treescroll").show(ui, |ui| self.tree(ui));
        });
        egui::CentralPanel::default_margins().show(ui, |ui| {
            self.request_editor(ui);
            ui.add_space(8.0);
            ui.separator();
            self.response(ui);
        });
    }
}

fn main() -> eframe::Result {
    let mut files: Vec<String> = std::env::args().skip(1).collect();
    if files.is_empty() {
        files = ["examples/demo-collection.json", "examples/demo-environment.json"]
            .iter()
            .map(|s| s.to_string())
            .filter(|p| std::path::Path::new(p).exists())
            .collect();
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1280.0, 800.0]).with_title("Apiferry (native prototype)"),
        ..Default::default()
    };
    eframe::run_native("Apiferry (native prototype)", options, Box::new(|_cc| Ok(Box::new(App::new(files)))))
}
