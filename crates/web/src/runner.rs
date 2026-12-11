//! The Collection Runner, laid out like Postman's: run order on the left, run configuration on
//! the right (iterations, delay, data file); then the run results with All / Passed / Failed.
//! Each step goes through `Store::execute`, so scripts, auth and variables work as on Send.
use crate::scripts::TestResult;
use crate::store::*;
use crate::util::{ev_fn, rx, fmt_size, method_class, method_short};
use apiferry_core::datafile::Row;
use apiferry_core::*;
use leptos::prelude::*;
use leptos::task::spawn_local;

#[derive(Clone, Debug, PartialEq)]
pub struct RunRow {
    pub iteration: usize,
    pub name: String,
    pub method: String,
    pub url: String,
    /// 0: failed to send
    pub status: u16,
    pub status_text: String,
    pub time: u64,
    pub size: u64,
    pub tests: Vec<TestResult>,
    pub error: Option<String>,
    pub skipped: bool,
}

/// One runner tab's state. Kept with the tab, so a run goes on while you look elsewhere.
#[derive(Clone, Copy)]
pub struct Runner {
    pub collection: StoredValue<String>,
    pub folder: StoredValue<Option<String>>,
    /// (item id, included)
    pub order: RwSignal<Vec<(String, bool)>>,
    pub iterations: RwSignal<usize>,
    pub delay: RwSignal<u32>,
    pub data: RwSignal<Vec<Row>>,
    pub data_name: RwSignal<String>,
    /// Postman's "Stop run if an error occurs" (a failed send or a script error).
    pub stop_on_error: RwSignal<bool>,
    pub results: RwSignal<Vec<RunRow>>,
    pub running: RwSignal<bool>,
    pub stop: RwSignal<bool>,
    /// (started, finished) ms
    pub times: RwSignal<(f64, f64)>,
    /// "config" | "results"
    pub page: RwSignal<&'static str>,
}

impl Runner {
    pub fn new(s: &Store, collection: String, folder: Option<String>) -> Runner {
        let r = Runner {
            collection: StoredValue::new(collection),
            folder: StoredValue::new(folder),
            order: RwSignal::new(vec![]),
            iterations: RwSignal::new(1),
            delay: RwSignal::new(0),
            data: RwSignal::new(vec![]),
            data_name: RwSignal::new(String::new()),
            stop_on_error: RwSignal::new(false),
            results: RwSignal::new(vec![]),
            running: RwSignal::new(false),
            stop: RwSignal::new(false),
            times: RwSignal::new((0.0, 0.0)),
            page: RwSignal::new("config"),
        };
        r.reset_order(s);
        // the tab closed: a run in progress stops (its signals go with the tab)
        on_cleanup(move || {
            r.stop.try_set(true);
        });
        r
    }

    /// Every request under the collection or folder, in sidebar order (depth first).
    fn requests(&self, s: &Store) -> Vec<String> {
        let children = s.children.get_untracked();
        let root = match self.folder.get_value() {
            Some(f) => f,
            None => format!("c:{}", self.collection.get_value()),
        };
        let mut out = vec![];
        // depth-first walk that keeps sidebar order
        fn walk(key: &str, children: &std::collections::HashMap<String, Vec<String>>, s: &Store, out: &mut Vec<String>, depth: usize) {
            if depth > 64 {
                return;
            }
            for id in children.get(key).map(|v| v.as_slice()).unwrap_or(&[]) {
                match s.item(id) {
                    Some(it) if it.data.is_folder() => walk(id, children, s, out, depth + 1),
                    Some(_) => out.push(id.clone()),
                    None => {}
                }
            }
        }
        walk(&root, &children, s, &mut out, 0);
        out
    }

    pub fn reset_order(&self, s: &Store) {
        self.order.set(self.requests(s).into_iter().map(|id| (id, true)).collect());
    }

    pub fn start(&self, s: Store) {
        if self.running.get_untracked() {
            return;
        }
        let steps: Vec<String> = self.order.with_untracked(|o| o.iter().filter(|x| x.1).map(|x| x.0.clone()).collect());
        if steps.is_empty() {
            return s.error("Select at least one request to run.");
        }
        let r = *self;
        r.results.set(vec![]);
        r.stop.set(false);
        r.running.set(true);
        r.page.set("results");
        let now = crate::api::now_ms();
        r.times.set((now, 0.0));
        spawn_local(async move {
            let data = r.data.get_untracked();
            let iterations = r.iterations.get_untracked().max(1);
            let delay = r.delay.get_untracked();
            let names: Vec<String> = steps.iter().map(|id| s.item(id).map(|i| i.name).unwrap_or_default()).collect();
            'run: for it in 0..iterations {
                let row = if data.is_empty() { Row::new() } else { data[it % data.len()].clone() };
                let mut i = 0;
                let mut guard = 0;
                while i < steps.len() {
                    guard += 1;
                    // setNextRequest loops are allowed, endless ones are not
                    if r.stop.try_get_untracked().unwrap_or(true) || guard > 10_000 {
                        break 'run;
                    }
                    let Some(item) = s.item(&steps[i]) else {
                        i += 1;
                        continue;
                    };
                    // WebSocket and Socket.IO requests aren't run by the Runner (Postman's doesn't either)
                    let ItemData::Request(draft) = item.data.clone() else {
                        i += 1;
                        continue;
                    };
                    if crate::wsreq::is_socket(&draft.method) || draft.method == crate::grpcreq::METHOD {
                        i += 1;
                        continue;
                    }
                    if delay > 0 && !(it == 0 && i == 0) {
                        sleep(delay).await;
                    }
                    let method = draft.method.clone();
                    let x = s.execute(Exec { item_id: Some(item.id.clone()), name: item.name.clone(), draft, data: row.clone(), iteration: it, iterations, quiet: true }).await;
                    let mut row_out = RunRow {
                        iteration: it,
                        name: item.name.clone(),
                        method,
                        url: x.url.clone(),
                        status: 0,
                        status_text: String::new(),
                        time: 0,
                        size: 0,
                        tests: x.tests.clone().unwrap_or_default(),
                        error: x.script_error.clone(),
                        skipped: x.skipped,
                    };
                    match &x.response {
                        Some(Ok(resp)) => {
                            row_out.status = resp.status;
                            row_out.status_text = resp.status_text.clone();
                            row_out.time = resp.time_ms;
                            row_out.size = resp.size;
                        }
                        Some(Err(e)) => row_out.error = Some(e.clone()),
                        None => {}
                    }
                    let errored = row_out.error.is_some();
                    // results are capped: a long run must not eat memory
                    let full = r.results.try_update(|v| {
                        v.push(row_out);
                        v.len() >= MAX_ROWS
                    });
                    match full {
                        None => break 'run,
                        Some(true) => {
                            s.log("warn", format!("Runner: stopped after {MAX_ROWS} requests (the most one run keeps)."), 0);
                            break 'run;
                        }
                        Some(false) => {}
                    }
                    if errored && r.stop_on_error.get_untracked() {
                        break 'run;
                    }
                    match x.next {
                        Some(None) => break 'run,
                        Some(Some(name)) => match names.iter().position(|n| *n == name) {
                            Some(p) => i = p,
                            None => {
                                s.log("warn", format!("setNextRequest(\"{name}\"): no request with that name in this run; stopping."), 0);
                                break 'run;
                            }
                        },
                        None => i += 1,
                    }
                }
            }
            r.times.try_update(|t| t.1 = crate::api::now_ms());
            r.running.try_set(false);
        });
    }
}

const MAX_ROWS: usize = 5000;
const SHOWN: usize = 500;

async fn sleep(ms: u32) {
    let p = js_sys::Promise::new(&mut |res, _| {
        let _ = window().set_timeout_with_callback_and_timeout_and_arguments_0(&res, ms as i32);
    });
    let _ = wasm_bindgen_futures::JsFuture::from(p).await;
}

#[component]
pub fn RunnerView(tab: Tab) -> impl IntoView {
    let Some(r) = tab.runner else { return view! { <div class="empty">"Runner unavailable"</div> }.into_any() };
    view! {
        <div class="runner">
            {move || if r.page.get() == "results" { view! { <RunResults r=r /> }.into_any() } else { view! { <RunConfig r=r /> }.into_any() }}
        </div>
    }
    .into_any()
}

#[component]
fn RunConfig(r: Runner) -> impl IntoView {
    let s = store();
    let title = move || {
        let col = s.collection(&r.collection.get_value()).map(|c| c.name).unwrap_or_default();
        match r.folder.get_value().and_then(|f| s.item(&f)) {
            Some(f) => format!("{col} / {}", f.name),
            None => col,
        }
    };
    let drag = RwSignal::new(None::<usize>);
    let read_data = move |files: web_sys::FileList| {
        let Some(f) = files.get(0) else { return };
        let name = f.name();
        spawn_local(async move {
            let text = wasm_bindgen_futures::JsFuture::from(f.text()).await.ok().and_then(|v| v.as_string()).unwrap_or_default();
            match apiferry_core::datafile::parse(&text) {
                Ok(rows) => {
                    r.iterations.set(rows.len().max(1));
                    r.data.set(rows);
                    r.data_name.set(name);
                }
                Err(e) => s.error(format!("{name}: {e}")),
            }
        });
    };
    let selected = move || r.order.with(|o| o.iter().filter(|x| x.1).count());
    view! {
        <div class="run-config">
            <div class="run-order">
                <div class="run-head">
                    <div>
                        <div class="muted small">"Runner"</div>
                        <h2>{title}</h2>
                    </div>
                </div>
                <div class="run-order-bar">
                    <b>"Run order"</b>
                    <span class="spacer"></span>
                    <button class="link small" on:click=ev_fn(leptos::ev::click, move |_| r.order.update(|o| o.iter_mut().for_each(|x| x.1 = false)))>"Deselect all"</button>
                    <button class="link small" on:click=ev_fn(leptos::ev::click, move |_| r.order.update(|o| o.iter_mut().for_each(|x| x.1 = true)))>"Select all"</button>
                    <button class="link small" on:click=ev_fn(leptos::ev::click, move |_| r.reset_order(&s))>"Reset"</button>
                </div>
                <ul class="run-list">
                    {move || {
                        let order = r.order.get();
                        if order.is_empty() {
                            return view! { <li class="muted small pad">"No requests here yet."</li> }.into_any();
                        }
                        order.into_iter().enumerate().map(|(i, (id, on))| {
                            let it = s.item(&id);
                            let (name, method) = match &it {
                                Some(Item { name, data: ItemData::Request(d), .. }) => (name.clone(), d.method.clone()),
                                _ => (id.clone(), String::new()),
                            };
                            view! {
                                <li draggable="true" class:off=!on class:drag-over=rx(move || drag.get() == Some(i))
                                    on:dragstart=ev_fn(leptos::ev::dragstart, move |ev| { if let Some(dt) = ev.data_transfer() { let _ = dt.set_data("text/plain", &i.to_string()); } })
                                    on:dragover=ev_fn(leptos::ev::dragover, move |ev| { ev.prevent_default(); drag.set(Some(i)) })
                                    on:dragleave=ev_fn(leptos::ev::dragleave, move |_| drag.set(None))
                                    on:drop=ev_fn(leptos::ev::drop, move |ev| {
                                        ev.prevent_default();
                                        drag.set(None);
                                        let from = ev.data_transfer().and_then(|d| d.get_data("text/plain").ok()).and_then(|t| t.parse::<usize>().ok());
                                        if let Some(from) = from {
                                            r.order.update(|o| if from < o.len() { let x = o.remove(from); o.insert(i.min(o.len()), x); });
                                        }
                                    })>
                                    <span class="grip">"⋮⋮"</span>
                                    <input type="checkbox" prop:checked=on on:change=ev_fn(leptos::ev::change, move |_| r.order.update(|o| if let Some(x) = o.get_mut(i) { x.1 = !x.1 })) />
                                    <span class=format!("mbadge {}", method_class(&method))>{method_short(&method)}</span>
                                    <span class="name">{name}</span>
                                </li>
                            }
                        }).collect_view().into_any()
                    }}
                </ul>
            </div>
            <div class="run-settings">
                <h3>"Run configuration"</h3>
                <label class="field"><span>"Iterations"</span>
                    <input type="number" min="1" max="10000" prop:value=rx(move || r.iterations.get().to_string())
                        on:input=ev_fn(leptos::ev::input, move |ev| r.iterations.set(event_target_value(&ev).parse::<usize>().unwrap_or(1).clamp(1, 10_000))) /></label>
                <label class="field"><span>"Delay"</span>
                    <div class="with-unit"><input type="number" min="0" max="600000" prop:value=rx(move || r.delay.get().to_string())
                        on:input=ev_fn(leptos::ev::input, move |ev| r.delay.set(event_target_value(&ev).parse::<u32>().unwrap_or(0).min(600_000))) /><span class="muted">"ms"</span></div></label>
                <div class="field"><span>"Data"</span>
                    <div class="inline">
                        <label class="btn small">"Select File"
                            <input type="file" accept=".csv,.json,text/csv,application/json" hidden
                                on:change=ev_fn(leptos::ev::change, move |ev| {
                                    use wasm_bindgen::JsCast;
                                    if let Some(input) = ev.target().and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok()) {
                                        if let Some(files) = input.files() { read_data(files) }
                                        input.set_value("");
                                    }
                                }) /></label>
                        {move || (!r.data_name.get().is_empty()).then(|| view! {
                            <span class="muted small">{move || format!("{} · {} rows", r.data_name.get(), r.data.with(|d| d.len()))}</span>
                            <button class="icon-btn" title="Remove data file" on:click=ev_fn(leptos::ev::click, move |_| { r.data.set(vec![]); r.data_name.set(String::new()) })>"×"</button>
                        })}
                    </div>
                    <p class="muted small">"CSV with a header row, or a JSON array of objects. Use values as {{column}} or pm.iterationData.get(\"column\")."</p>
                </div>
                <label class="run-check"><input type="checkbox" prop:checked=rx(move || r.stop_on_error.get()) on:change=ev_fn(leptos::ev::change, move |_| r.stop_on_error.update(|x| *x = !*x)) />" Stop run if an error occurs"</label>
                <p class="muted small">{move || match s.active_env.get().and_then(|id| s.envs.with(|es| es.iter().find(|e| e.id == id).map(|e| e.name.clone()))) {
                    Some(n) => format!("Environment: {n}"),
                    None => "Environment: none (select one at the top right)".to_string(),
                }}</p>
                <button class="btn send run-btn" disabled=rx(move || selected() == 0) on:click=ev_fn(leptos::ev::click, move |_| r.start(s))>
                    {move || format!("Run {}", s.collection(&r.collection.get_value()).map(|c| c.name).unwrap_or_default())}
                </button>
                {move || (!r.results.with(|x| x.is_empty())).then(|| view! {
                    <button class="link small" on:click=ev_fn(leptos::ev::click, move |_| r.page.set("results"))>"View last results"</button>
                })}
            </div>
        </div>
    }
}

#[component]
fn RunResults(r: Runner) -> impl IntoView {
    let s = store();
    let filter = RwSignal::new("all");
    let stats = Memo::new(move |_| {
        r.results.with(|rows| {
            let tests: Vec<&TestResult> = rows.iter().flat_map(|x| x.tests.iter()).collect();
            let passed = tests.iter().filter(|t| t.passed && !t.skipped).count();
            let failed = tests.iter().filter(|t| !t.passed).count();
            let skipped = tests.iter().filter(|t| t.skipped).count();
            let sent: Vec<&RunRow> = rows.iter().filter(|x| x.status > 0).collect();
            let avg = if sent.is_empty() { 0 } else { sent.iter().map(|x| x.time).sum::<u64>() / sent.len() as u64 };
            (passed, failed, skipped, avg, rows.iter().filter(|x| x.error.is_some()).count())
        })
    });
    let duration = move || {
        let (a, b) = r.times.get();
        let end = if b > 0.0 { b } else { crate::api::now_ms() };
        let ms = (end - a).max(0.0);
        if ms < 1000.0 { format!("{ms:.0} ms") } else { format!("{:.1} s", ms / 1000.0) }
    };
    let name = move || s.collection(&r.collection.get_value()).map(|c| c.name).unwrap_or_default();
    view! {
        <div class="run-results">
            <div class="run-head">
                <div>
                    <div class="muted small">"Runner"</div>
                    <h2>{move || format!("{} - Run results", name())}</h2>
                </div>
                <span class="spacer"></span>
                {move || if r.running.get() {
                    view! { <button class="btn" on:click=ev_fn(leptos::ev::click, move |_| r.stop.set(true))>"Stop"</button> }.into_any()
                } else {
                    view! {
                        <button class="btn" on:click=ev_fn(leptos::ev::click, move |_| r.page.set("config"))>"New Run"</button>
                        <button class="btn primary" on:click=ev_fn(leptos::ev::click, move |_| r.start(s))>"Run Again"</button>
                    }.into_any()
                }}
            </div>
            <div class="run-summary">
                <div><span class="muted small">"Iterations"</span><b>{move || r.iterations.get()}</b></div>
                <div><span class="muted small">"Duration"</span><b>{duration}</b></div>
                <div><span class="muted small">"All tests"</span><b>{move || { let (p, f, sk, _, _) = stats.get(); p + f + sk }}</b></div>
                <div><span class="muted small">"Avg. Resp. Time"</span><b>{move || format!("{} ms", stats.get().3)}</b></div>
                {move || r.running.get().then(|| view! { <div class="running"><span class="spinner"></span>"Running…"</div> })}
            </div>
            <div class="subtabs">
                {[("all", "All Tests"), ("passed", "Passed"), ("failed", "Failed"), ("skipped", "Skipped")].into_iter().map(|(k, label)| view! {
                    <button class="subtab" class:active=rx(move || filter.get() == k) on:click=ev_fn(leptos::ev::click, move |_| filter.set(k))>
                        {label}
                        <span class="count">{move || { let (p, f, sk, _, _) = stats.get(); match k { "passed" => p, "failed" => f, "skipped" => sk, _ => p + f + sk } }}</span>
                    </button>
                }).collect_view()}
            </div>
            <div class="run-rows">
                {move || {
                    let f = filter.get();
                    // a long run shows its newest rows; the summary counts all of them
                    let rows: Vec<RunRow> = r.results.with(|v| v[v.len().saturating_sub(SHOWN)..].to_vec());
                    let hidden = r.results.with(|v| v.len().saturating_sub(SHOWN));
                    let first = rows.first().map(|x| x.iteration).unwrap_or(0);
                    let iterations = rows.last().map(|x| x.iteration + 1).unwrap_or(0);
                    let note = (hidden > 0).then(|| view! { <p class="muted small pad">{format!("Showing the newest {SHOWN} results ({hidden} earlier ones are counted above).")}</p> });
                    let groups = (first..iterations).map(|it| {
                        let rows: Vec<RunRow> = rows.iter().filter(|x| x.iteration == it).cloned().collect();
                        view! {
                            <div class="iter-head">{format!("Iteration {}", it + 1)}</div>
                            {rows.into_iter().filter(|x| match f {
                                "passed" => x.tests.iter().any(|t| t.passed && !t.skipped),
                                "failed" => x.tests.iter().any(|t| !t.passed) || x.error.is_some(),
                                "skipped" => x.skipped || x.tests.iter().any(|t| t.skipped),
                                _ => true,
                            }).map(|x| {
                                let status_cls = if x.status == 0 { "bad" } else if x.status < 400 { "ok" } else { "bad" };
                                let tests: Vec<TestResult> = x.tests.iter().filter(|t| match f {
                                    "passed" => t.passed && !t.skipped,
                                    "failed" => !t.passed,
                                    "skipped" => t.skipped,
                                    _ => true,
                                }).cloned().collect();
                                view! {
                                    <div class="run-row">
                                        <div class="line1">
                                            <span class=format!("mbadge {}", method_class(&x.method))>{method_short(&x.method)}</span>
                                            <span class="name">{x.name.clone()}</span>
                                            <span class="url muted">{x.url.clone()}</span>
                                            <span class="spacer"></span>
                                            {if x.skipped {
                                                view! { <span class="muted small">"Skipped"</span> }.into_any()
                                            } else if x.status > 0 {
                                                view! {
                                                    <span class=format!("st {status_cls}")>{format!("{} {}", x.status, x.status_text)}</span>
                                                    <span class="muted small">{format!("{} ms", x.time)}</span>
                                                    <span class="muted small">{fmt_size(x.size)}</span>
                                                }.into_any()
                                            } else {
                                                view! { <span class="st bad">"Error"</span> }.into_any()
                                            }}
                                        </div>
                                        {x.error.clone().map(|e| view! { <div class="run-err">{e}</div> })}
                                        <ul class="test-list">
                                            {tests.into_iter().map(|t| {
                                                let (cls, tag) = if t.skipped { ("skip", "SKIPPED") } else if t.passed { ("pass", "PASS") } else { ("fail", "FAIL") };
                                                view! { <li class=format!("test {cls}")><span class="tag">{tag}</span><span class="name">{t.name}</span>{t.error.map(|e| view! { <span class="err">{format!("| {e}")}</span> })}</li> }
                                            }).collect_view()}
                                        </ul>
                                    </div>
                                }
                            }).collect_view()}
                        }
                    }).collect_view();
                    view! { {note} {groups} }
                }}
                {move || (r.results.with(|x| x.is_empty()) && !r.running.get()).then(|| view! { <p class="muted small pad">"Nothing ran."</p> })}
            </div>
        </div>
    }
}
