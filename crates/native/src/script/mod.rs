//! pm.* scripts (Postman's pre-request and test scripts) on QuickJS.
//!
//! The sandbox (sandbox.js, adapted from crates/web/assets/sandbox.js) is the same Postman API
//! the web app runs in a Web Worker. Each run gets a fresh QuickJS runtime + context, a memory
//! limit and a time limit, and both are dropped when the run ends: an app with no scripts pays
//! nothing. `run` is synchronous; call it on a worker thread.
//!
//! Order (the caller builds `scripts`): collection, folders (outermost first), then the request.
//! They share variables; an error in one doesn't stop the next. Promises, pm.sendRequest and
//! timers of a script finish before the next script starts, as in Postman.

pub(crate) mod hash;

use apiferry_core::{SendBody, SendRequest, SendResponse, KV};
use rquickjs::{function::Opt, Context, Ctx, Function, Object, Runtime, Value};
use serde_json::{json, Map, Value as Json};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Wall-clock limit of one run when `ScriptInput::timeout_ms` is 0. Time spent in
/// pm.sendRequest (the network) does not count.
pub const DEFAULT_TIMEOUT_MS: u64 = 5_000;
/// Heap limit of one run.
pub const MEMORY_LIMIT: usize = 32 << 20;
const STACK_LIMIT: usize = 512 << 10;
const SANDBOX: &str = include_str!("sandbox.js");

/// Which script runs: before sending, or after the response.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    /// Pre-request scripts.
    #[default]
    PreRequest,
    /// Postman's "Post-response" (tests).
    Test,
}

/// pm.info
#[derive(Clone, Debug, Default)]
pub struct ScriptInfo {
    /// The request's name in the sidebar.
    pub request_name: String,
    /// The saved request's id ("" for an unsaved tab).
    pub request_id: String,
    /// 0-based (Collection Runner)
    pub iteration: usize,
    /// 0 is taken as 1
    pub iteration_count: usize,
}

/// Everything one run needs.
#[derive(Clone, Debug, Default)]
pub struct ScriptInput {
    /// Pre-request or test.
    pub phase: Phase,
    /// (label, code), run in order. The label prefixes errors, e.g. `Folder "Auth"`; "" for the request.
    pub scripts: Vec<(String, String)>,
    /// The request; pre-request scripts may change url, method, headers and body.
    pub request: SendRequest,
    /// Test phase: the response.
    pub response: Option<SendResponse>,
    /// The active environment (pm.environment).
    pub environment: Vec<KV>,
    /// The collection's variables (pm.collectionVariables).
    pub collection_vars: Vec<KV>,
    /// Workspace globals (pm.globals).
    pub globals: Vec<KV>,
    /// pm.vault (local secrets)
    pub vault: Vec<KV>,
    /// pm.variables set earlier in this run (pass the pre-request output's `local` to the tests).
    pub local: Vec<KV>,
    /// pm.iterationData: the Runner's data-file row (an object).
    pub iteration_data: Option<Json>,
    /// pm.info
    pub info: ScriptInfo,
    /// pm.require: workspace packages (name, code that fills module.exports).
    pub packages: Vec<(String, String)>,
    /// 0 = DEFAULT_TIMEOUT_MS
    pub timeout_ms: u64,
    /// pm.cookies.jar(): the cookies of the domains scripts may use (Settings > Cookies).
    pub cookies: JarAccess,
}

/// What pm.cookies.jar() may see: the allowed domains and their cookies.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct JarAccess {
    /// Domains (and their subdomains) scripts may read and change.
    pub allowed: Vec<String>,
    /// The cookies of those domains.
    pub cookies: Vec<crate::cookiejar::Cookie>,
}

/// A change pm.cookies.jar() made, applied to the cookie jar after the run.
#[derive(Clone, Debug, PartialEq)]
pub enum JarOp {
    /// set(url, name, value): a cookie for the URL's host.
    Set { host: String, name: String, value: String },
    /// unset(url, name)
    Unset { host: String, name: String },
    /// clear(url): every cookie of the host.
    Clear { host: String },
}

/// One pm.test (or legacy tests["..."]) result.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TestResult {
    /// The name given to pm.test.
    pub name: String,
    /// False when the test threw (or a legacy test was falsy).
    pub passed: bool,
    /// Why it failed.
    pub error: Option<String>,
    /// pm.test.skip, or pm.test without a function.
    pub skipped: bool,
}

/// One console.* call.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ConsoleLine {
    /// log, info, warn, error, debug
    pub level: String,
    /// The arguments, formatted and joined by spaces.
    pub text: String,
}

/// pm.visualizer.set(template, data): the template, its data, and the page rendered with the
/// sandbox's Handlebars subset (with `pm.getData` defined, as in Postman).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Visualizer {
    /// The Handlebars template as given.
    pub template: String,
    /// The data given with it.
    pub data: Json,
    /// The rendered page.
    pub html: String,
}

/// What scripts changed, per scope: a value, or None for "unset". Useful to persist only diffs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VarChanges {
    /// pm.environment
    pub environment: BTreeMap<String, Option<String>>,
    /// pm.collectionVariables
    pub collection: BTreeMap<String, Option<String>>,
    /// pm.globals
    pub globals: BTreeMap<String, Option<String>>,
    /// pm.variables (this run only)
    pub local: BTreeMap<String, Option<String>>,
    /// pm.vault
    pub vault: BTreeMap<String, Option<String>>,
}

impl VarChanges {
    /// Nothing to save (pm.variables are per-run and not counted).
    pub fn is_empty(&self) -> bool {
        self.environment.is_empty() && self.collection.is_empty() && self.globals.is_empty() && self.vault.is_empty()
    }
}

/// What a run produced.
#[derive(Clone, Debug, Default)]
pub struct ScriptOutput {
    /// The request after pre-request scripts (unchanged when `request_changed` is false).
    pub request: SendRequest,
    /// A pre-request script changed the url, method, headers or body.
    pub request_changed: bool,
    /// The scopes after the scripts' set/unset (order, descriptions and secret flags kept).
    pub environment: Vec<KV>,
    /// The collection variables after the scripts.
    pub collection_vars: Vec<KV>,
    /// The globals after the scripts.
    pub globals: Vec<KV>,
    /// The vault after the scripts.
    pub vault: Vec<KV>,
    /// pm.variables after the scripts: pass them on to the test phase.
    pub local: Vec<KV>,
    /// Only what changed, per scope.
    pub changes: VarChanges,
    /// Test results, in the order they were declared.
    pub tests: Vec<TestResult>,
    /// console.* output (at most 500 lines of 20 000 characters).
    pub console: Vec<ConsoleLine>,
    /// pm.visualizer.set
    pub visualizer: Option<Visualizer>,
    /// pm.execution.setNextRequest / postman.setNextRequest: None = not called,
    /// Some(None) = setNextRequest(null), i.e. stop the run, Some(Some(name)) = jump.
    pub next_request: Option<Option<String>>,
    /// pm.execution.skipRequest()
    pub skip_request: bool,
    /// Script errors, one line each (`label: TypeError: x is not a function (line 3)`), or a timeout.
    pub error: Option<String>,
    /// The run hit its time limit.
    pub timed_out: bool,
    /// pm.cookies.jar() changes, in order.
    pub jar_ops: Vec<JarOp>,
}

/// Run the scripts. `send` backs pm.sendRequest (it is called on this thread, synchronously).
pub fn run(input: ScriptInput, send: &dyn Fn(SendRequest) -> Result<SendResponse, String>) -> ScriptOutput {
    let mut out = ScriptOutput {
        request: input.request.clone(),
        environment: input.environment.clone(),
        collection_vars: input.collection_vars.clone(),
        globals: input.globals.clone(),
        vault: input.vault.clone(),
        local: input.local.clone(),
        ..Default::default()
    };
    if input.scripts.iter().all(|(_, c)| c.trim().is_empty()) {
        return out; // no runtime at all
    }
    let ex = execute(&input, send);
    out.timed_out = ex.timed_out;
    let mut errors = ex.errors;
    match ex.json.as_deref().map(serde_json::from_str::<Json>) {
        Some(Ok(raw)) => {
            if let Some(e) = raw["errors"].as_array() {
                let mut js: Vec<String> = e.iter().filter_map(|x| x.as_str().map(String::from)).collect();
                js.append(&mut errors);
                errors = js;
            }
            apply(&raw, &input, &mut out);
        }
        Some(Err(e)) => errors.push(format!("script result unreadable: {e}")),
        None => {}
    }
    if !errors.is_empty() {
        out.error = Some(errors.join("\n"));
    }
    out
}

struct Executed {
    json: Option<String>,
    errors: Vec<String>,
    timed_out: bool,
}

#[cfg(test)]
thread_local! {
    /// Bytes QuickJS had allocated at the end of the last run (tests report it).
    static LAST_MEMORY: std::cell::Cell<i64> = const { std::cell::Cell::new(0) };
}

fn execute(input: &ScriptInput, send: &dyn Fn(SendRequest) -> Result<SendResponse, String>) -> Executed {
    let mut ex = Executed {
        json: None,
        errors: vec![],
        timed_out: false,
    };
    let limit = if input.timeout_ms == 0 {
        DEFAULT_TIMEOUT_MS
    } else {
        input.timeout_ms
    };
    let rt = match Runtime::new() {
        Ok(rt) => rt,
        Err(e) => {
            ex.errors.push(format!("the script engine could not start: {e}"));
            return ex;
        }
    };
    rt.set_memory_limit(MEMORY_LIMIT);
    rt.set_max_stack_size(STACK_LIMIT);
    let t0 = Instant::now();
    let elapsed = move || t0.elapsed().as_millis() as u64;
    // deadline in ms since t0; u64::MAX once it has fired (so later work can re-arm it)
    let deadline = Arc::new(AtomicU64::new(limit));
    let fired = Arc::new(std::sync::atomic::AtomicBool::new(false));
    {
        let (d, f) = (deadline.clone(), fired.clone());
        rt.set_interrupt_handler(Some(Box::new(move || {
            let hit = elapsed() > d.load(Relaxed);
            if hit {
                f.store(true, Relaxed);
            }
            hit
        })));
    }
    let ctx = match Context::full(&rt) {
        Ok(c) => c,
        Err(e) => {
            ex.errors.push(format!("the script engine could not start: {e}"));
            return ex;
        }
    };
    let input_json = input_json(input).to_string();
    ctx.with(|ctx| {
        let fail = |ctx: &Ctx, e: rquickjs::Error, errors: &mut Vec<String>| {
            let text = js_err(ctx, e);
            if !fired.load(Relaxed) {
                errors.push(text);
            }
        };
        let ctl: Object = match setup(&ctx, &input_json) {
            Ok(c) => c,
            Err(e) => {
                fail(&ctx, e, &mut ex.errors);
                return;
            }
        };
        let method = |name: &str| ctl.get::<_, Function>(name);
        let start = method("start");
        if let Err(e) = start.and_then(|f| f.call::<_, ()>(())) {
            fail(&ctx, e, &mut ex.errors);
        }
        // the event loop: promise jobs, then pm.sendRequest, then timers
        while !fired.load(Relaxed) {
            if let Err(e) = ctx.drain_jobs() {
                if !fired.load(Relaxed) {
                    let text = e.into_value(&ctx).map(|v| exc_text(&v)).unwrap_or_else(|e| e.to_string());
                    ex.errors.push(text);
                }
                continue;
            }
            let sends = match method("takeSends").and_then(|f| f.call::<_, String>(())) {
                Ok(s) => s,
                Err(e) => {
                    fail(&ctx, e, &mut ex.errors);
                    break;
                }
            };
            if !sends.is_empty() {
                let list: Vec<Json> = serde_json::from_str(&sends).unwrap_or_default();
                for s in list {
                    let id = s["id"].as_f64().unwrap_or(0.0);
                    let started = Instant::now();
                    let reply = match send(send_request(&s, &input.request)) {
                        Ok(r) => response_json(&r),
                        Err(e) => json!({ "error": e }),
                    };
                    // the network doesn't count against the script's time
                    deadline.fetch_add(started.elapsed().as_millis() as u64, Relaxed);
                    if let Err(e) = method("deliver").and_then(|f| f.call::<_, ()>((id, reply.to_string()))) {
                        fail(&ctx, e, &mut ex.errors);
                    }
                }
                continue;
            }
            let next = match method("nextTimer").and_then(|f| f.call::<_, f64>(())) {
                Ok(n) => n,
                Err(e) => {
                    fail(&ctx, e, &mut ex.errors);
                    break;
                }
            };
            if next < 0.0 {
                break; // nothing left to wait for
            }
            let left = deadline.load(Relaxed).saturating_sub(elapsed());
            let wait = next as u64;
            if wait > left {
                std::thread::sleep(Duration::from_millis(left + 1));
                fired.store(true, Relaxed);
                break;
            }
            std::thread::sleep(Duration::from_millis(wait));
            if let Err(e) = method("fireTimer").and_then(|f| f.call::<_, ()>(())) {
                fail(&ctx, e, &mut ex.errors);
            }
        }
        if fired.load(Relaxed) {
            ex.timed_out = true;
            ex.errors
                .push(format!("Script timed out after {} s (an endless loop?)", fmt_secs(limit)));
            // give the result collection its own short budget
            fired.store(false, Relaxed);
            deadline.store(elapsed() + 1_000, Relaxed);
        }
        match method("finish").and_then(|f| f.call::<_, String>(())) {
            Ok(s) => ex.json = Some(s),
            Err(e) => {
                let t = js_err(&ctx, e);
                ex.errors.push(format!("could not collect the script results: {t}"));
            }
        }
    });
    #[cfg(test)]
    LAST_MEMORY.with(|m| m.set(rt.memory_usage().malloc_size));
    drop(ctx);
    drop(rt);
    ex
}

fn fmt_secs(ms: u64) -> String {
    if ms.is_multiple_of(1000) {
        (ms / 1000).to_string()
    } else {
        format!("{:.1}", ms as f64 / 1000.0)
    }
}

/// Evaluate the sandbox and hand it the host functions; returns its control object.
fn setup<'js>(ctx: &Ctx<'js>, input_json: &str) -> rquickjs::Result<Object<'js>> {
    let factory: Function = ctx.eval(SANDBOX)?;
    let host = Object::new(ctx.clone())?;
    // {{$randomX}} and friends, the same generator the request builder uses
    host.set(
        "dyn",
        Function::new(ctx.clone(), |name: String| apiferry_core::resolve::Vars::default().get(&name))?,
    )?;
    host.set("uuid", Function::new(ctx.clone(), apiferry_core::resolve::new_uuid)?)?;
    host.set(
        "hash",
        Function::new(ctx.clone(), |alg: String, data: String, key: Opt<String>| -> Option<String> {
            let key = key.0.map(|k| hash::from_hex(&k));
            hash::hash(&alg, &hash::from_hex(&data), key.as_deref()).map(|h| hash::to_hex(&h))
        })?,
    )?;
    factory.call((host, input_json.to_string()))
}

fn js_err(ctx: &Ctx, e: rquickjs::Error) -> String {
    if matches!(e, rquickjs::Error::Exception) {
        exc_text(&ctx.catch())
    } else {
        e.to_string()
    }
}

fn exc_text(v: &Value) -> String {
    if let Some(o) = v.as_object() {
        let name: Option<String> = o.get("name").ok().flatten();
        let msg: Option<String> = o.get("message").ok().flatten();
        return match (name, msg) {
            (Some(n), Some(m)) => format!("{n}: {m}"),
            (None, Some(m)) => m,
            (Some(n), None) => n,
            (None, None) => "error".into(),
        };
    }
    if let Some(s) = v.as_string().and_then(|s| s.to_string().ok()) {
        return s;
    }
    if let Some(n) = v.as_number() {
        return n.to_string();
    }
    "error".into()
}

fn kv_map(list: &[KV]) -> Map<String, Json> {
    list.iter()
        .filter(|k| k.enabled && !k.key.is_empty())
        .map(|k| (k.key.clone(), Json::String(k.value.clone())))
        .collect()
}

fn pairs(list: &[(String, String)]) -> Json {
    Json::Array(list.iter().map(|(k, v)| json!({ "key": k, "value": v })).collect())
}

fn body_json(b: &SendBody) -> Json {
    match b {
        SendBody::None => json!({ "mode": "none" }),
        SendBody::Text(t) => json!({ "mode": "raw", "raw": t }),
        SendBody::Form(f) => json!({ "mode": "urlencoded", "urlencoded": pairs(f) }),
        SendBody::Multipart(f) => json!({ "mode": "formdata", "formdata": pairs(f) }),
    }
}

fn body_from(b: &Json) -> SendBody {
    let list = |k: &str| -> Vec<(String, String)> {
        b[k].as_array()
            .map(|a| a.iter().map(|x| (val_str(&x["key"]), val_str(&x["value"]))).collect())
            .unwrap_or_default()
    };
    match b["mode"].as_str() {
        Some("raw") => SendBody::Text(val_str(&b["raw"])),
        Some("urlencoded") => SendBody::Form(list("urlencoded")),
        Some("formdata") => SendBody::Multipart(list("formdata")),
        _ => SendBody::None,
    }
}

fn val_str(v: &Json) -> String {
    match v {
        Json::Null => String::new(),
        Json::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn response_json(r: &SendResponse) -> Json {
    json!({
        "code": r.status,
        "status": r.status_text,
        "time": r.time_ms,
        "size": r.size,
        "headers": r.headers,
        // a binary body is not text: scripts get an empty one (as in the web app)
        "body": if r.body_is_base64 { "" } else { r.body.as_str() },
    })
}

fn input_json(i: &ScriptInput) -> Json {
    let data = match &i.iteration_data {
        Some(Json::Object(o)) => Json::Object(o.clone()),
        _ => json!({}),
    };
    json!({
        "phase": if i.phase == Phase::Test { "test" } else { "prerequest" },
        "chain": i.scripts.iter().map(|(label, code)| json!({ "label": label, "code": code })).collect::<Vec<_>>(),
        "vars": {
            "environment": kv_map(&i.environment),
            "collection": kv_map(&i.collection_vars),
            "globals": kv_map(&i.globals),
            "local": kv_map(&i.local),
            "vault": kv_map(&i.vault),
            "data": data,
        },
        "request": {
            "method": i.request.method,
            "url": i.request.url,
            "headers": i.request.headers,
            "body": body_json(&i.request.body),
        },
        "response": i.response.as_ref().map(response_json),
        "info": {
            "requestName": i.info.request_name,
            "requestId": i.info.request_id,
            "iteration": i.info.iteration,
            "iterationCount": i.info.iteration_count.max(1),
        },
        "packages": i.packages.iter().map(|(k, v)| (k.clone(), Json::String(v.clone()))).collect::<Map<_, _>>(),
        "jar": {
            "allowed": i.cookies.allowed,
            "cookies": i.cookies.cookies.iter().map(|c| json!({
                "domain": c.domain, "path": c.path, "name": c.name, "value": c.value,
                "secure": c.secure, "httpOnly": c.http_only, "hostOnly": c.host_only,
            })).collect::<Vec<_>>(),
        },
    })
}

/// pm.sendRequest's request; settings (TLS, timeout, proxy) follow the main request.
fn send_request(s: &Json, base: &SendRequest) -> SendRequest {
    SendRequest {
        method: s["method"].as_str().unwrap_or("GET").to_string(),
        url: val_str(&s["url"]),
        headers: s["headers"]
            .as_array()
            .map(|a| a.iter().map(|h| (val_str(&h[0]), val_str(&h[1]))).collect())
            .unwrap_or_default(),
        body: body_from(&s["body"]),
        insecure: base.insecure,
        timeout_ms: if base.timeout_ms == 0 { 60_000 } else { base.timeout_ms },
        follow_redirects: true,
        files: vec![],
        net: base.net.clone(),
        sign: None,
    }
}

/// Apply set/unset changes to a variable list, as the editors show it (same as the web app).
pub fn merge_into(list: &mut Vec<KV>, changes: &BTreeMap<String, Option<String>>) {
    for (k, v) in changes {
        match v {
            Some(v) => match list.iter_mut().find(|x| &x.key == k) {
                Some(x) => {
                    x.value = v.clone();
                    x.enabled = true;
                }
                None => list.push(KV::new(k.clone(), v.clone())),
            },
            None => list.retain(|x| &x.key != k),
        }
    }
}

fn changes_of(v: &Json) -> BTreeMap<String, Option<String>> {
    v.as_object()
        .map(|o| o.iter().map(|(k, v)| (k.clone(), v.as_str().map(String::from))).collect())
        .unwrap_or_default()
}

fn apply(raw: &Json, input: &ScriptInput, out: &mut ScriptOutput) {
    let vars = &raw["vars"];
    out.changes = VarChanges {
        environment: changes_of(&vars["environment"]),
        collection: changes_of(&vars["collection"]),
        globals: changes_of(&vars["globals"]),
        local: changes_of(&vars["local"]),
        vault: changes_of(&vars["vault"]),
    };
    merge_into(&mut out.environment, &out.changes.environment);
    merge_into(&mut out.collection_vars, &out.changes.collection);
    merge_into(&mut out.globals, &out.changes.globals);
    merge_into(&mut out.vault, &out.changes.vault);
    merge_into(&mut out.local, &out.changes.local);
    if let Some(tests) = raw["tests"].as_array() {
        out.tests = tests
            .iter()
            .map(|t| TestResult {
                name: val_str(&t["name"]),
                passed: t["passed"].as_bool().unwrap_or(false),
                error: t["error"].as_str().map(String::from),
                skipped: t["skipped"].as_bool().unwrap_or(false),
            })
            .collect();
    }
    if let Some(logs) = raw["logs"].as_array() {
        out.console = logs
            .iter()
            .map(|l| ConsoleLine {
                level: val_str(&l["level"]),
                text: val_str(&l["text"]),
            })
            .collect();
    }
    if let Some(r) = raw["request"].as_object() {
        out.request_changed = true;
        out.request.url = val_str(&r["url"]);
        out.request.method = val_str(&r["method"]);
        out.request.headers = r["headers"]
            .as_array()
            .map(|a| a.iter().map(|h| (val_str(&h[0]), val_str(&h[1]))).collect())
            .unwrap_or_default();
        out.request.body = body_from(&r["body"]);
        // form-data file parts stay only when the body is still form-data
        if !matches!(out.request.body, SendBody::Multipart(_)) && input.request.files.iter().any(|f| f.field.is_some()) {
            out.request.files.retain(|f| f.field.is_none());
        }
    }
    out.skip_request = raw["skip"].as_bool().unwrap_or(false) && input.phase == Phase::PreRequest;
    if raw.as_object().is_some_and(|o| o.contains_key("next")) {
        out.next_request = Some(raw["next"].as_str().map(String::from));
    }
    if let Some(ops) = raw["jar"].as_array() {
        out.jar_ops = ops.iter().filter_map(jar_op).collect();
    }
    if let Some(v) = raw["visual"].as_object() {
        out.visualizer = Some(Visualizer {
            template: val_str(&v["template"]),
            data: v.get("data").cloned().unwrap_or(Json::Null),
            html: val_str(&v["html"]),
        });
    }
}

/// One pm.cookies.jar() change from the sandbox's output.
fn jar_op(v: &Json) -> Option<JarOp> {
    let host = val_str(&v["host"]);
    let name = val_str(&v["name"]);
    match v["op"].as_str()? {
        "set" if !name.is_empty() => Some(JarOp::Set {
            host,
            name,
            value: val_str(&v["value"]),
        }),
        "unset" => Some(JarOp::Unset { host, name }),
        "clear" => Some(JarOp::Clear { host }),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
