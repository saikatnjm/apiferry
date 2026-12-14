//! The Collection Runner's engine (port of crates/web/src/runner.rs): which requests run and in
//! what order, and the run itself on a worker thread.
//!
//! A run copies everything it needs off the `State` first (a `Plan`), then goes through the
//! steps with the same pieces a normal Send uses: pre-request scripts, the HTTP engine, then the
//! post-response scripts. Variables set by one step are seen by the next. `setNextRequest`
//! (jump or stop) and `skipRequest` are honoured. Results go into a shared `Progress` that the
//! runner tab draws; the worker wakes the window once per finished request and never otherwise.
//! Closing the tab drops the `Runner`, which tells the worker to stop and frees the results.
use crate::script::{self, Phase, ScriptInfo, ScriptInput, ScriptOutput, TestResult, VarChanges};
use crate::state::{ConsoleLine, State, TabKind};
use apiferry_core::datafile::Row;
use apiferry_core::resolve::{build_request, Vars};
use apiferry_core::{Auth, ItemData, RequestData, SendRequest, SendResponse, KV};
use eframe::egui;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The most result rows one run keeps (a long run must not eat memory).
pub const MAX_ROWS: usize = 5000;
/// Bytes of each response body kept for the details view.
const BODY_KEPT: usize = 2048;
/// setNextRequest loops are allowed; endless ones are not.
const MAX_STEPS: usize = 100_000;
/// Request kinds the runner leaves out (not plain HTTP), as Postman's runner does.
const NOT_HTTP: [&str; 4] = ["WS", "SIO", "MQTT", "GRPC"];

/// One request of a run, copied off the state.
#[derive(Clone, Debug, Default)]
pub struct Step {
    /// The saved request's id.
    pub id: String,
    /// Its name (setNextRequest jumps by name or id).
    pub name: String,
    /// The request as saved.
    pub draft: RequestData,
    /// The auth it is sent with (its own or inherited).
    pub auth: Auth,
    /// Pre-request scripts in Postman's order (collection, folders, request).
    pub pre: Vec<(String, String)>,
    /// Post-response scripts in the same order.
    pub post: Vec<(String, String)>,
    /// Accept any TLS certificate.
    pub insecure: bool,
    /// Follow 3xx answers.
    pub follow_redirects: bool,
    /// Give up after this long.
    pub timeout_ms: u64,
}

/// Everything a run needs, owned by the worker thread.
#[derive(Clone, Debug, Default)]
pub struct Plan {
    /// The requests, in run order (only the ticked ones).
    pub steps: Vec<Step>,
    /// How many times the whole list runs (at least 1).
    pub iterations: usize,
    /// Pause between two requests.
    pub delay_ms: u64,
    /// Data file rows (pm.iterationData); iteration n uses row n (wrapping around).
    pub data: Vec<Row>,
    /// Stop at the first request that can't be sent, has a script error or a failed test.
    pub stop_on_failure: bool,
    /// The environment's variables, when one is used.
    pub env: Option<Vec<KV>>,
    /// The collection's variables.
    pub collection: Vec<KV>,
    /// The workspace's globals.
    pub globals: Vec<KV>,
    /// The local vault (`{{vault:name}}`, pm.vault).
    pub vault: Vec<KV>,
}

/// The outcome of one request in a run.
#[derive(Clone, Debug, Default)]
pub struct RunRow {
    /// 0-based iteration.
    pub iteration: usize,
    /// The request's name.
    pub name: String,
    /// HTTP method.
    pub method: String,
    /// The URL as sent (variables filled in).
    pub url: String,
    /// 0 when it couldn't be sent.
    pub status: u16,
    /// "OK", "Not Found"...
    pub status_text: String,
    /// Response time.
    pub time_ms: u64,
    /// Body size in bytes.
    pub size: u64,
    /// Test results of the post-response scripts.
    pub tests: Vec<TestResult>,
    /// Why sending failed, or the script errors.
    pub error: Option<String>,
    /// A pre-request script called skipRequest().
    pub skipped: bool,
    /// The headers that were sent.
    pub request_headers: Vec<(String, String)>,
    /// The headers that came back.
    pub response_headers: Vec<(String, String)>,
    /// The start of the response body (at most 2 KB).
    pub body: String,
}

impl RunRow {
    /// Something went wrong: not sent, a script error, or a failed test.
    pub fn failed(&self) -> bool {
        self.error.is_some() || self.tests.iter().any(|t| !t.passed && !t.skipped)
    }
}

/// What the runner tab shows while a run goes on (shared with the worker).
#[derive(Debug, Default)]
pub struct Progress {
    /// Finished requests, in the order they ran.
    pub rows: Vec<RunRow>,
    /// The worker is still going.
    pub running: bool,
    /// The request being sent now.
    pub current: String,
    /// When the run started.
    pub started: Option<Instant>,
    /// How long the run took, once finished.
    pub took_ms: u64,
    /// Why the run ended early, in plain words.
    pub stopped: Option<String>,
}

/// Totals for the summary row and the export.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Totals {
    /// Requests that ran (skipped ones included).
    pub requests: usize,
    /// Tests that passed.
    pub passed: usize,
    /// Tests that failed.
    pub failed: usize,
    /// Tests that were skipped.
    pub skipped: usize,
    /// Requests that couldn't be sent or had a script error.
    pub errors: usize,
    /// Average response time of the requests that got an answer.
    pub avg_ms: u64,
}

impl Progress {
    /// Count tests and errors over all rows.
    pub fn totals(&self) -> Totals {
        let mut t = Totals {
            requests: self.rows.len(),
            ..Default::default()
        };
        let (mut sum, mut answered) = (0u64, 0u64);
        for r in &self.rows {
            for x in &r.tests {
                match (x.skipped, x.passed) {
                    (true, _) => t.skipped += 1,
                    (false, true) => t.passed += 1,
                    (false, false) => t.failed += 1,
                }
            }
            if r.error.is_some() {
                t.errors += 1;
            }
            if r.status > 0 {
                sum += r.time_ms;
                answered += 1;
            }
        }
        t.avg_ms = sum.checked_div(answered).unwrap_or(0);
        t
    }

    /// The run's duration so far (or in total, once finished).
    pub fn duration_ms(&self) -> u64 {
        match (self.running, self.started) {
            (true, Some(s)) => s.elapsed().as_millis() as u64,
            _ => self.took_ms,
        }
    }
}

/// What the run hands back to the app when it ends: variable changes and Console lines.
pub struct Finished {
    /// Every set/unset the scripts made, in order.
    pub changes: VarChanges,
    /// Script output and one line per request, for the Console.
    pub console: Vec<ConsoleLine>,
}

/// Where the run goes after a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Flow {
    /// The step at this index.
    Go(usize),
    /// The end of this iteration (setNextRequest(null), or past the last step).
    Stop,
    /// setNextRequest named a request that isn't in this run.
    Missing(String),
}

/// After step `i`: the next one, or where setNextRequest points (by name, then by id).
pub fn next_step(steps: &[Step], i: usize, next: Option<Option<String>>) -> Flow {
    match next {
        None if i + 1 < steps.len() => Flow::Go(i + 1),
        None | Some(None) => Flow::Stop,
        Some(Some(target)) => steps
            .iter()
            .position(|s| s.name == target)
            .or_else(|| steps.iter().position(|s| s.id == target))
            .map(Flow::Go)
            .unwrap_or(Flow::Missing(target)),
    }
}

/// Every request under a collection (or one of its folders), in sidebar order, depth first.
pub fn requests_under(st: &State, collection: &str, folder: Option<&str>) -> Vec<String> {
    let root = folder.map(str::to_string).unwrap_or_else(|| format!("c:{collection}"));
    let mut out = vec![];
    walk(st, &root, &mut out, 0);
    out
}

fn walk(st: &State, key: &str, out: &mut Vec<String>, depth: usize) {
    if depth > 64 {
        return;
    }
    for &i in st.children.get(key).map(|v| v.as_slice()).unwrap_or(&[]) {
        let Some(it) = st.items.get(i) else { continue };
        match &it.data {
            ItemData::Folder(_) => walk(st, &it.id, out, depth + 1),
            ItemData::Request(r) if !NOT_HTTP.contains(&r.method.as_str()) => out.push(it.id.clone()),
            ItemData::Request(_) => {}
        }
    }
}

// ---------- the runner tab's state ----------

/// Which half of the runner tab is showing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// Run order and run settings.
    Setup,
    /// The results of the last (or current) run.
    Results,
}

/// Which results to list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    /// Every request.
    All,
    /// Requests with a passing test.
    Passed,
    /// Requests that failed (not sent, script error, failed test).
    Failed,
    /// Skipped requests or tests.
    Skipped,
}

/// One runner tab: its settings and its last run. Dropping it stops a run in progress.
pub struct Runner {
    /// The collection to run.
    pub collection: String,
    /// Only this folder of it, when set.
    pub folder: Option<String>,
    /// (request id, ticked), in run order.
    pub order: Vec<(String, bool)>,
    /// The environment the run uses (None: no environment).
    pub env: Option<String>,
    /// How many times to run the list.
    pub iterations: usize,
    /// Pause between requests, in ms.
    pub delay_ms: u64,
    /// The data file's rows.
    pub data: Vec<Row>,
    /// The data file's name ("" when none).
    pub data_name: String,
    /// Stop at the first failure.
    pub stop_on_failure: bool,
    /// Keep the variable values scripts set (as Postman does by default).
    pub keep_vars: bool,
    /// Which half is showing.
    pub page: Page,
    /// Which results are listed.
    pub filter: Filter,
    /// Result rows opened to show their details (by index).
    pub open: HashSet<usize>,
    /// The current (or last) run, shared with its worker.
    pub progress: Arc<Mutex<Progress>>,
    /// The environment's name when the run started (for the export).
    pub env_name: String,
    cancel: Arc<AtomicBool>,
}

impl Drop for Runner {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

impl Runner {
    /// A runner for a collection or a folder, every request ticked, using the active environment.
    pub fn new(st: &State, collection: String, folder: Option<String>) -> Runner {
        let order = requests_under(st, &collection, folder.as_deref())
            .into_iter()
            .map(|id| (id, true))
            .collect();
        Runner {
            collection,
            folder,
            order,
            env: st.active_env.clone(),
            iterations: 1,
            delay_ms: 0,
            data: vec![],
            data_name: String::new(),
            stop_on_failure: false,
            keep_vars: true,
            page: Page::Setup,
            filter: Filter::All,
            open: HashSet::new(),
            progress: Arc::default(),
            env_name: String::new(),
            cancel: Arc::default(),
        }
    }

    /// Lock the shared progress (a poisoned lock still holds usable data).
    pub fn progress(&self) -> MutexGuard<'_, Progress> {
        lock(&self.progress)
    }

    /// The run is going on.
    pub fn running(&self) -> bool {
        self.progress().running
    }

    /// Ask the worker to stop after the request it is on.
    pub fn stop(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    /// Put the run order back to sidebar order, all ticked.
    pub fn reset_order(&mut self, st: &State) {
        self.order = requests_under(st, &self.collection, self.folder.as_deref())
            .into_iter()
            .map(|id| (id, true))
            .collect();
    }
}

fn lock(m: &Mutex<Progress>) -> MutexGuard<'_, Progress> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Open a runner tab for a collection or folder (or show the one already open).
pub fn open(st: &mut State, collection: &str, folder: Option<&str>) {
    let found = st.tabs.iter().find(|t| {
        t.runner
            .as_ref()
            .is_some_and(|r| r.collection == collection && r.folder.as_deref() == folder)
    });
    if let Some(t) = found {
        st.active = Some(t.key);
        return;
    }
    let name = match folder.and_then(|f| st.item(f)) {
        Some(f) => f.name.clone(),
        None => match st.collection(collection) {
            Some(c) => c.name.clone(),
            None => return,
        },
    };
    let runner = Runner::new(st, collection.to_string(), folder.map(str::to_string));
    let mut tab = st.new_tab(TabKind::Runner, None, format!("Runner: {name}"), RequestData::default(), 0);
    tab.runner = Some(Box::new(runner));
    st.insert_tab(tab, false);
}

/// Copy what the run needs off the state. Err: nothing to run.
pub fn plan(st: &State, r: &Runner) -> Result<Plan, String> {
    let mut steps = vec![];
    for (id, on) in &r.order {
        if !on {
            continue;
        }
        let Some(it) = st.item(id) else { continue };
        let ItemData::Request(draft) = &it.data else { continue };
        let s = &draft.settings;
        steps.push(Step {
            id: it.id.clone(),
            name: it.name.clone(),
            auth: st.auth_for(Some(id), draft),
            pre: st.script_chain(Some(id), &draft.pre_request_script, true),
            post: st.script_chain(Some(id), &draft.test_script, false),
            insecure: !s.ssl_verify.unwrap_or(!st.settings.insecure),
            follow_redirects: s.follow_redirects.unwrap_or(st.settings.follow_redirects),
            timeout_ms: s.timeout_ms.unwrap_or(st.settings.timeout_ms),
            draft: draft.clone(),
        });
    }
    if steps.is_empty() {
        return Err("Tick at least one request to run.".into());
    }
    let env = r.env.as_ref().and_then(|id| st.env(id)).map(|e| st.effective_env(e));
    Ok(Plan {
        steps,
        iterations: r.iterations.max(1),
        delay_ms: r.delay_ms,
        data: r.data.clone(),
        stop_on_failure: r.stop_on_failure,
        env,
        collection: st.collection(&r.collection).map(|c| c.variables.clone()).unwrap_or_default(),
        globals: st.globals().to_vec(),
        vault: st.vault.clone(),
    })
}

/// Start the run of the runner in tab `key` on a worker thread. `ctx` is woken per request.
pub fn start(st: &mut State, key: u64, ctx: &egui::Context) {
    let Some(r) = st.tab(key).and_then(|t| t.runner.as_deref()) else {
        return;
    };
    if r.running() {
        return;
    }
    let plan = match plan(st, r) {
        Ok(p) => p,
        Err(e) => return st.error(e),
    };
    let env_name = r.env.as_ref().and_then(|id| st.env(id)).map(|e| e.name.clone()).unwrap_or_default();
    let first = plan.steps[0].id.clone();
    let (env_id, keep) = (r.env.clone(), r.keep_vars);
    let Some(r) = st.tab_mut(key).and_then(|t| t.runner.as_deref_mut()) else {
        return;
    };
    // a fresh run: new progress and stop flag (an old worker keeps its own, already stopped)
    r.cancel = Arc::default();
    r.progress = Arc::new(Mutex::new(Progress {
        running: true,
        started: Some(Instant::now()),
        ..Default::default()
    }));
    r.open.clear();
    r.page = Page::Results;
    r.env_name = env_name;
    let (progress, cancel, ctx) = (r.progress.clone(), r.cancel.clone(), ctx.clone());
    let hook = crate::prefs::SendHook::new(&st.settings.prefs, Some(st.extras.jar()));
    st.net.exec(
        move |rt| {
            let send = |q: SendRequest| hook.send(rt, q);
            let wake = || ctx.request_repaint();
            run_plan(plan, &send, &cancel, &progress, &wake)
        },
        move |st, fin| finished(st, fin, keep.then_some((env_id, first))),
    );
}

/// The run ended: its Console lines, and (when kept) the variables the scripts set.
fn finished(st: &mut State, fin: Finished, keep: Option<(Option<String>, String)>) {
    st.console.extend(fin.console);
    crate::ui::console::trim(&mut st.console);
    let Some((env_id, first_item)) = keep else { return };
    let mut ch = fin.changes;
    // environment values go to the run's environment, which may not be the active one
    let env_changes = std::mem::take(&mut ch.environment);
    if let Some(env) = env_id.filter(|e| st.env(e).is_some() && !env_changes.is_empty()) {
        let cur = st.local_vars.current.entry(env).or_default();
        for (k, v) in env_changes {
            match v {
                Some(v) => cur.insert(k, v),
                None => cur.remove(&k),
            };
        }
        st.local_vars.save();
    }
    if !ch.is_empty() {
        st.apply_script_changes(Some(&first_item), &ch);
    }
}

// ---------- the run itself (worker thread) ----------

/// The variable scopes as they change during a run.
struct Scopes {
    env: Vec<KV>,
    has_env: bool,
    collection: Vec<KV>,
    globals: Vec<KV>,
    vault: Vec<KV>,
}

impl Scopes {
    /// What `{{name}}` means for a step: globals < collection < environment < data < pm.variables.
    fn vars(&self, data: &Row, local: &[KV]) -> Vars {
        let mut v = Vars::new(self.has_env.then_some(self.env.as_slice()), &self.collection);
        for g in self.globals.iter().filter(|g| g.enabled && !g.key.is_empty()) {
            v.set_default(&g.key, &g.value);
        }
        v.set_vault(&self.vault);
        for (k, val) in data {
            v.set(k, val);
        }
        for l in local.iter().filter(|l| !l.key.is_empty()) {
            v.set(&l.key, &l.value);
        }
        v
    }

    /// Take the scopes a script run left behind.
    fn take(&mut self, o: &mut ScriptOutput) {
        self.env = std::mem::take(&mut o.environment);
        self.collection = std::mem::take(&mut o.collection_vars);
        self.globals = std::mem::take(&mut o.globals);
        self.vault = std::mem::take(&mut o.vault);
    }
}

/// The context of one step (which iteration, which data row).
struct Ctx<'a> {
    iteration: usize,
    iterations: usize,
    data: &'a Row,
}

/// Run a whole plan. Blocking: call on a worker thread. `send` sends one request; `wake`
/// redraws the window after each finished request.
pub fn run_plan(
    plan: Plan,
    send: &dyn Fn(SendRequest) -> Result<SendResponse, String>,
    cancel: &AtomicBool,
    progress: &Mutex<Progress>,
    wake: &dyn Fn(),
) -> Finished {
    let mut fin = Finished {
        changes: VarChanges::default(),
        console: vec![],
    };
    let mut sc = Scopes {
        has_env: plan.env.is_some(),
        env: plan.env.unwrap_or_default(),
        collection: plan.collection,
        globals: plan.globals,
        vault: plan.vault,
    };
    let empty = Row::new();
    let mut count = 0usize;
    let stopped = 'run: {
        for it in 0..plan.iterations.max(1) {
            let data = if plan.data.is_empty() {
                &empty
            } else {
                &plan.data[it % plan.data.len()]
            };
            let cx = Ctx {
                iteration: it,
                iterations: plan.iterations.max(1),
                data,
            };
            let mut i = 0;
            loop {
                if cancel.load(Ordering::SeqCst) {
                    break 'run Some("Stopped.".to_string());
                }
                if count >= MAX_STEPS || lock(progress).rows.len() >= MAX_ROWS {
                    break 'run Some(format!(
                        "Stopped after {} requests (the most one run keeps).",
                        lock(progress).rows.len()
                    ));
                }
                if count > 0 && plan.delay_ms > 0 && pause(plan.delay_ms, cancel) {
                    break 'run Some("Stopped.".to_string());
                }
                count += 1;
                let step = &plan.steps[i];
                lock(progress).current = step.name.clone();
                let (row, next) = run_step(step, &mut sc, &cx, send, &mut fin);
                let failed = row.failed();
                lock(progress).rows.push(row);
                wake();
                if failed && plan.stop_on_failure {
                    break 'run Some(format!("Stopped at \"{}\": it failed.", step.name));
                }
                match next_step(&plan.steps, i, next) {
                    Flow::Go(n) => i = n,
                    Flow::Stop => break,
                    Flow::Missing(name) => {
                        break 'run Some(format!(
                            "setNextRequest(\"{name}\"): there is no request with that name in this run."
                        ))
                    }
                }
            }
        }
        None
    };
    {
        let mut p = lock(progress);
        p.running = false;
        p.current.clear();
        p.took_ms = p.started.map(|s| s.elapsed().as_millis() as u64).unwrap_or(0);
        p.stopped = stopped;
    }
    wake();
    fin
}

/// Sleep `ms` in short slices so Stop is quick. True when the run was stopped meanwhile.
fn pause(ms: u64, cancel: &AtomicBool) -> bool {
    let end = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < end {
        if cancel.load(Ordering::SeqCst) {
            return true;
        }
        let left = end.saturating_duration_since(Instant::now());
        std::thread::sleep(left.min(Duration::from_millis(50)));
    }
    cancel.load(Ordering::SeqCst)
}

fn script_input(phase: Phase, scripts: Vec<(String, String)>, req: &SendRequest, sc: &Scopes, step: &Step, cx: &Ctx) -> ScriptInput {
    ScriptInput {
        phase,
        scripts,
        request: req.clone(),
        environment: sc.env.clone(),
        collection_vars: sc.collection.clone(),
        globals: sc.globals.clone(),
        vault: sc.vault.clone(),
        iteration_data: Some(Value::Object(
            cx.data.iter().map(|(k, v)| (k.clone(), Value::String(v.clone()))).collect(),
        )),
        info: ScriptInfo {
            request_name: step.name.clone(),
            request_id: step.id.clone(),
            iteration: cx.iteration,
            iteration_count: cx.iterations,
        },
        ..Default::default()
    }
}

/// Build the request with the current variables and the step's settings.
fn build(step: &Step, vars: &Vars) -> SendRequest {
    let mut req = build_request(&step.draft, &step.auth, vars);
    req.insecure = step.insecure;
    req.follow_redirects = step.follow_redirects;
    req.timeout_ms = step.timeout_ms;
    req
}

/// Keep a script run's console output, changes and errors.
fn absorb(o: &ScriptOutput, fin: &mut Finished, error: &mut Option<String>) {
    for l in &o.console {
        fin.console.push(ConsoleLine {
            method: l.level.clone(),
            url: l.text.clone(),
            status: 0,
            time_ms: 0,
            size: 0,
            error: None,
            script: true,
            detail: None,
        });
    }
    merge(&mut fin.changes, &o.changes);
    if let Some(e) = &o.error {
        *error = Some(match error.take() {
            Some(prev) => format!("{prev}\n{e}"),
            None => e.clone(),
        });
    }
}

fn merge(into: &mut VarChanges, from: &VarChanges) {
    into.environment.extend(from.environment.clone());
    into.collection.extend(from.collection.clone());
    into.globals.extend(from.globals.clone());
    into.vault.extend(from.vault.clone());
}

/// One request: pre-request scripts, send, post-response scripts. Returns its row and where
/// setNextRequest points (None: not called).
fn run_step(
    step: &Step,
    sc: &mut Scopes,
    cx: &Ctx,
    send: &dyn Fn(SendRequest) -> Result<SendResponse, String>,
    fin: &mut Finished,
) -> (RunRow, Option<Option<String>>) {
    let mut row = RunRow {
        iteration: cx.iteration,
        name: step.name.clone(),
        method: step.draft.method.clone(),
        ..Default::default()
    };
    let mut req = build(step, &sc.vars(cx.data, &[]));
    let mut local = vec![];
    let mut next = None;
    if !step.pre.is_empty() {
        let mut o = script::run(script_input(Phase::PreRequest, step.pre.clone(), &req, sc, step, cx), send);
        absorb(&o, fin, &mut row.error);
        sc.take(&mut o);
        local = std::mem::take(&mut o.local);
        next = o.next_request.take();
        if o.skip_request {
            row.skipped = true;
            row.url = req.url;
            return (row, next);
        }
        req = if o.request_changed {
            o.request
        } else {
            build(step, &sc.vars(cx.data, &local))
        };
    }
    row.url = req.url.clone();
    row.request_headers = req.headers.clone();
    let res = send(req.clone());
    match &res {
        Ok(r) => {
            row.status = r.status;
            row.status_text = r.status_text.clone();
            row.time_ms = r.time_ms;
            row.size = r.size;
            row.response_headers = r.headers.clone();
            row.body = if r.body_is_base64 {
                format!("(binary, {} bytes)", r.size)
            } else {
                cut(&r.body, BODY_KEPT)
            };
        }
        Err(e) => {
            row.error = Some(match row.error.take() {
                Some(prev) => format!("{e}\n{prev}"),
                None => e.clone(),
            })
        }
    }
    if let (Ok(resp), false) = (res, step.post.is_empty()) {
        let mut input = script_input(Phase::Test, step.post.clone(), &req, sc, step, cx);
        input.response = Some(resp);
        input.local = local;
        let mut o = script::run(input, send);
        absorb(&o, fin, &mut row.error);
        sc.take(&mut o);
        row.tests = std::mem::take(&mut o.tests);
        if o.next_request.is_some() {
            next = o.next_request.take();
        }
    }
    fin.console.push(ConsoleLine {
        method: row.method.clone(),
        url: row.url.clone(),
        status: row.status,
        time_ms: row.time_ms,
        size: row.size,
        error: if row.status == 0 { row.error.clone() } else { None },
        script: false,
        detail: Some(Box::new(crate::ui::console::Detail {
            request_headers: row.request_headers.clone(),
            request_body: String::new(),
            response_headers: row.response_headers.clone(),
            response_body: row.body.clone(),
        })),
    });
    (row, next)
}

/// At most `max` bytes of `s`, cut on a character boundary.
fn cut(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &s[..end])
}

/// The run's results as JSON (for "Export Results").
pub fn results_json(name: &str, env: &str, iterations: usize, p: &Progress) -> Value {
    let t = p.totals();
    json!({
        "collection": name,
        "environment": env,
        "iterations": iterations,
        "duration_ms": p.duration_ms(),
        "stopped": p.stopped,
        "totals": {
            "requests": t.requests,
            "tests_passed": t.passed,
            "tests_failed": t.failed,
            "tests_skipped": t.skipped,
            "errors": t.errors,
            "average_response_ms": t.avg_ms,
        },
        "results": p.rows.iter().map(|r| json!({
            "iteration": r.iteration + 1,
            "name": r.name,
            "method": r.method,
            "url": r.url,
            "status": r.status,
            "status_text": r.status_text,
            "time_ms": r.time_ms,
            "size": r.size,
            "skipped": r.skipped,
            "error": r.error,
            "tests": r.tests.iter().map(|x| json!({
                "name": x.name,
                "passed": x.passed,
                "skipped": x.skipped,
                "error": x.error,
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn step(name: &str, url: &str, pre: &str, post: &str) -> Step {
        Step {
            id: format!("id-{name}"),
            name: name.into(),
            draft: RequestData {
                method: "GET".into(),
                url: url.into(),
                ..Default::default()
            },
            auth: Auth::None,
            pre: if pre.is_empty() {
                vec![]
            } else {
                vec![(String::new(), pre.into())]
            },
            post: if post.is_empty() {
                vec![]
            } else {
                vec![(String::new(), post.into())]
            },
            timeout_ms: 1000,
            ..Default::default()
        }
    }

    fn ok(r: SendRequest) -> Result<SendResponse, String> {
        Ok(SendResponse {
            status: 200,
            status_text: "OK".into(),
            body: format!("{{\"url\":\"{}\"}}", r.url),
            size: 10,
            ..Default::default()
        })
    }

    /// Run a plan with a fake network; returns the URLs sent and the progress.
    fn run(plan: Plan) -> (Vec<String>, Progress, Finished) {
        let sent = RefCell::new(vec![]);
        let send = |r: SendRequest| {
            sent.borrow_mut().push(r.url.clone());
            ok(r)
        };
        let progress = Mutex::new(Progress {
            running: true,
            ..Default::default()
        });
        let fin = run_plan(plan, &send, &AtomicBool::new(false), &progress, &|| {});
        (sent.into_inner(), progress.into_inner().unwrap_or_default(), fin)
    }

    #[test]
    fn next_step_follows_order_and_jumps() {
        let steps = vec![step("A", "", "", ""), step("B", "", "", ""), step("C", "", "", "")];
        assert_eq!(next_step(&steps, 0, None), Flow::Go(1));
        assert_eq!(next_step(&steps, 2, None), Flow::Stop);
        assert_eq!(next_step(&steps, 2, Some(Some("A".into()))), Flow::Go(0));
        assert_eq!(next_step(&steps, 0, Some(Some("id-C".into()))), Flow::Go(2));
        assert_eq!(next_step(&steps, 0, Some(None)), Flow::Stop);
        assert_eq!(next_step(&steps, 0, Some(Some("Z".into()))), Flow::Missing("Z".into()));
    }

    #[test]
    fn runs_every_step_for_every_iteration_with_data() {
        let mut data = vec![];
        for id in ["1", "2"] {
            let mut r = Row::new();
            r.insert("id".into(), id.into());
            data.push(r);
        }
        let plan = Plan {
            steps: vec![step("A", "http://x/a/{{id}}", "", ""), step("B", "http://x/b", "", "")],
            iterations: 2,
            data,
            ..Default::default()
        };
        let (sent, p, _) = run(plan);
        assert_eq!(sent, ["http://x/a/1", "http://x/b", "http://x/a/2", "http://x/b"]);
        assert_eq!(p.rows.len(), 4);
        assert_eq!(p.rows[2].iteration, 1);
        assert!(!p.running);
    }

    #[test]
    fn set_next_request_loops_and_stops() {
        // A counts in a collection variable; B sends it back to A twice, then stops the run
        let a = step(
            "A",
            "http://x/a",
            "",
            "pm.collectionVariables.set('n', String(Number(pm.collectionVariables.get('n') || 0) + 1));",
        );
        let b = step(
            "B",
            "http://x/b",
            "",
            "if (Number(pm.collectionVariables.get('n')) < 3) pm.execution.setNextRequest('A'); else pm.execution.setNextRequest(null);",
        );
        let c = step("C", "http://x/c", "", "");
        let (sent, _, fin) = run(Plan {
            steps: vec![a, b, c],
            iterations: 1,
            ..Default::default()
        });
        assert_eq!(
            sent,
            ["http://x/a", "http://x/b", "http://x/a", "http://x/b", "http://x/a", "http://x/b"]
        );
        assert_eq!(fin.changes.collection.get("n"), Some(&Some("3".to_string())));
    }

    #[test]
    fn skip_request_and_variables_carry_over() {
        let a = step("A", "http://x/a", "pm.environment.set('tok', 'abc');", "");
        let b = step("B", "http://x/b/{{tok}}", "", "");
        let c = step("C", "http://x/c", "pm.execution.skipRequest();", "");
        let (sent, p, _) = run(Plan {
            steps: vec![a, b, c],
            iterations: 1,
            env: Some(vec![]),
            ..Default::default()
        });
        assert_eq!(sent, ["http://x/a", "http://x/b/abc"]);
        assert!(p.rows[2].skipped);
    }

    #[test]
    fn stop_on_failure_stops_at_a_failed_test() {
        let a = step("A", "http://x/a", "", "pm.test('fails', () => pm.expect(1).to.eql(2));");
        let b = step("B", "http://x/b", "", "");
        let (sent, p, _) = run(Plan {
            steps: vec![a, b],
            iterations: 3,
            stop_on_failure: true,
            ..Default::default()
        });
        assert_eq!(sent, ["http://x/a"]);
        let t = p.totals();
        assert_eq!((t.failed, t.passed), (1, 0));
        assert!(p.stopped.is_some());
    }

    #[test]
    fn missing_next_request_ends_the_run() {
        let a = step("A", "http://x/a", "pm.execution.setNextRequest('Nope');", "");
        let (sent, p, _) = run(Plan {
            steps: vec![a, step("B", "http://x/b", "", "")],
            iterations: 2,
            ..Default::default()
        });
        assert_eq!(sent, ["http://x/a"]);
        assert!(p.stopped.as_deref().is_some_and(|s| s.contains("Nope")));
    }

    #[test]
    fn results_export_counts_tests() {
        let a = step(
            "A",
            "http://x/a",
            "",
            "pm.test('ok', () => {}); pm.test('bad', () => { throw new Error('no') });",
        );
        let (_, p, _) = run(Plan {
            steps: vec![a],
            iterations: 1,
            ..Default::default()
        });
        let j = results_json("C", "", 1, &p);
        assert_eq!(j["totals"]["tests_passed"], 1);
        assert_eq!(j["totals"]["tests_failed"], 1);
        assert_eq!(j["results"][0]["status"], 200);
    }

    #[test]
    fn cut_keeps_whole_characters() {
        assert_eq!(cut("héllo", 2), "h…");
        assert_eq!(cut("abc", 5), "abc");
    }
}
