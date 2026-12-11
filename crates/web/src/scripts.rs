//! Pre-request and test scripts, the Postman way (`pm.*`). They run in the browser's own
//! JavaScript engine, in a throwaway Web Worker (assets/sandbox.js via `window.afScript`), so
//! no script engine is added to the WebAssembly bundle.
use apiferry_core::{KV, SendResponse};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = window, js_name = afScript, catch)]
    async fn af_script(input: &str) -> Result<JsValue, JsValue>;
}

#[derive(Serialize, Default)]
pub struct VarScopes {
    pub environment: BTreeMap<String, String>,
    pub collection: BTreeMap<String, String>,
    pub globals: BTreeMap<String, String>,
    /// pm.variables set earlier in this run (pre-request → post-response)
    pub local: BTreeMap<String, String>,
    /// pm.iterationData (the Runner's data file row)
    pub data: BTreeMap<String, String>,
    /// pm.vault (kept in this browser only)
    pub vault: BTreeMap<String, String>,
}

#[derive(Serialize)]
pub struct ScriptRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<KV>,
}

#[derive(Serialize)]
struct ScriptResponse<'a> {
    code: u16,
    status: &'a str,
    time: u64,
    size: u64,
    headers: &'a [(String, String)],
    body: &'a str,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct TestResult {
    pub name: String,
    pub passed: bool,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub skipped: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct LogLine {
    pub level: String,
    pub text: String,
}

/// What a script changed: a value, or None for "unset".
#[derive(Clone, Debug, Default, Deserialize)]
pub struct VarChanges {
    #[serde(default)]
    pub environment: BTreeMap<String, Option<String>>,
    #[serde(default)]
    pub collection: BTreeMap<String, Option<String>>,
    #[serde(default)]
    pub globals: BTreeMap<String, Option<String>>,
    #[serde(default)]
    pub local: BTreeMap<String, Option<String>>,
    #[serde(default)]
    pub vault: BTreeMap<String, Option<String>>,
}

impl VarChanges {
    pub fn is_empty(&self) -> bool {
        self.environment.is_empty() && self.collection.is_empty() && self.globals.is_empty() && self.vault.is_empty()
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct ChangedRequest {
    pub url: String,
    pub method: String,
    pub headers: Vec<KV>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct ScriptOut {
    #[serde(default)]
    pub tests: Vec<TestResult>,
    #[serde(default)]
    pub logs: Vec<LogLine>,
    #[serde(default)]
    pub vars: VarChanges,
    #[serde(default)]
    pub request: Option<ChangedRequest>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub skip: bool,
    /// pm.execution.setNextRequest: absent = not called, null = stop the run.
    #[serde(default, deserialize_with = "present")]
    pub next: Option<Option<String>>,
    /// pm.visualizer.set: the rendered page.
    #[serde(default)]
    pub visual: Option<String>,
}

fn present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
    Ok(Some(Option::<String>::deserialize(d)?))
}

pub struct ScriptRun<'a> {
    pub phase: &'static str,
    /// (label, code): collection, folders, then the request, run in that order
    pub chain: Vec<(String, String)>,
    pub vars: &'a VarScopes,
    pub request: ScriptRequest,
    pub response: Option<&'a SendResponse>,
    pub request_name: &'a str,
    pub request_id: &'a str,
    pub iteration: usize,
    pub iterations: usize,
}

thread_local! {
    /// pm.require packages of the open workspace, loaded when a script first needs them.
    static PACKAGES: std::cell::RefCell<Option<(String, BTreeMap<String, String>)>> = const { std::cell::RefCell::new(None) };
}

/// Forget the loaded packages (after they change).
pub fn packages_changed() {
    PACKAGES.with(|p| *p.borrow_mut() = None);
}

async fn packages() -> BTreeMap<String, String> {
    use leptos::prelude::GetUntracked;
    let Some(w) = crate::store::store().workspace_id.get_untracked() else { return BTreeMap::new() };
    if let Some(p) = PACKAGES.with(|p| p.borrow().as_ref().filter(|x| x.0 == w).map(|x| x.1.clone())) {
        return p;
    }
    let list: Vec<serde_json::Value> = crate::api::get(&format!("/workspaces/{w}/packages")).await.unwrap_or_default();
    let map: BTreeMap<String, String> = list.iter().filter_map(|p| Some((p["name"].as_str()?.to_string(), p["code"].as_str()?.to_string()))).collect();
    PACKAGES.with(|p| *p.borrow_mut() = Some((w, map.clone())));
    map
}

pub async fn run(r: ScriptRun<'_>) -> ScriptOut {
    let packages = if r.chain.iter().any(|(_, c)| c.contains("require")) { packages().await } else { BTreeMap::new() };
    let response = r.response.map(|x| ScriptResponse {
        code: x.status,
        status: &x.status_text,
        time: x.time_ms,
        size: x.size,
        headers: &x.headers,
        // a binary body is not text: scripts get an empty one
        body: if x.body_is_base64 { "" } else { &x.body },
    });
    let input = serde_json::json!({
        "phase": r.phase,
        "chain": r.chain.iter().map(|(label, code)| serde_json::json!({ "label": label, "code": code })).collect::<Vec<_>>(),
        "vars": r.vars,
        "request": r.request,
        "response": response,
        "info": { "requestName": r.request_name, "requestId": r.request_id, "iteration": r.iteration, "iterationCount": r.iterations },
        "packages": packages,
    })
    .to_string();
    match af_script(&input).await {
        Ok(v) => {
            let text = v.as_string().unwrap_or_default();
            apiferry_core::de::from_json(&text).unwrap_or_else(|e| ScriptOut { error: Some(format!("Script result unreadable: {e}")), ..Default::default() })
        }
        Err(e) => ScriptOut { error: Some(e.as_string().unwrap_or_else(|| "Scripts can't run here.".into())), ..Default::default() },
    }
}

pub fn kv_map(list: &[KV]) -> BTreeMap<String, String> {
    list.iter().filter(|k| k.enabled && !k.key.is_empty()).map(|k| (k.key.clone(), k.value.clone())).collect()
}

/// Apply set/unset changes to a variable list, as the editors show it.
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
