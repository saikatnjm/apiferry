//! Running a collection without the app: `apiferry-server run` (Newman's job) and scheduled
//! monitors. Requests are sent by the same engine as the app's; pre-request and test scripts run
//! in Node.js with the app's own sandbox (assets/sandbox.js), when Node is installed.
use apiferry_core::import::{ImportedCollection, ImportedItem};
use apiferry_core::resolve::{build_request, Vars};
use apiferry_core::*;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::Instant;

const SANDBOX: &str = include_str!("../../web/assets/sandbox.js");
/// Feeds one input (stdin) to the sandbox and prints its answer.
const HARNESS: &str = "\nlet input='';process.stdin.on('data',c=>input+=c);process.stdin.on('end',()=>{self.onmessage({data:input})});\n";

/// One request of the run, with what it inherits from its folders and collection.
#[derive(Clone, Debug)]
pub struct Step {
    pub name: String,
    pub request: RequestData,
    pub auth: Auth,
    pub pre: Vec<(String, String)>,
    pub test: Vec<(String, String)>,
}

/// Flatten a collection into steps, in order (optionally only one folder).
pub fn steps(c: &ImportedCollection, folder: Option<&str>) -> Result<Vec<Step>, String> {
    fn walk(items: &[ImportedItem], auth: &Auth, pre: &[(String, String)], test: &[(String, String)], inside: bool, folder: Option<&str>, out: &mut Vec<Step>) {
        for it in items {
            match &it.data {
                ItemData::Folder(f) => {
                    let a = if matches!(f.auth, Auth::Inherit) { auth.clone() } else { f.auth.clone() };
                    let mut p = pre.to_vec();
                    let mut t = test.to_vec();
                    if !f.pre_request_script.trim().is_empty() {
                        p.push((it.name.clone(), f.pre_request_script.clone()));
                    }
                    if !f.test_script.trim().is_empty() {
                        t.push((it.name.clone(), f.test_script.clone()));
                    }
                    walk(&it.children, &a, &p, &t, inside || folder == Some(it.name.as_str()), folder, out);
                }
                ItemData::Request(r) => {
                    if !inside {
                        continue;
                    }
                    if matches!(r.method.as_str(), "WS" | "SIO" | "MQTT" | "GRPC") {
                        continue; // not run by the Runner, as in the app
                    }
                    let mut p = pre.to_vec();
                    let mut t = test.to_vec();
                    if !r.pre_request_script.trim().is_empty() {
                        p.push((it.name.clone(), r.pre_request_script.clone()));
                    }
                    if !r.test_script.trim().is_empty() {
                        t.push((it.name.clone(), r.test_script.clone()));
                    }
                    out.push(Step { name: it.name.clone(), auth: if matches!(r.auth, Auth::Inherit) { auth.clone() } else { r.auth.clone() }, request: r.clone(), pre: p, test: t });
                }
            }
        }
    }
    let mut pre = vec![];
    let mut test = vec![];
    if !c.pre_request_script.trim().is_empty() {
        pre.push((c.name.clone(), c.pre_request_script.clone()));
    }
    if !c.test_script.trim().is_empty() {
        test.push((c.name.clone(), c.test_script.clone()));
    }
    let mut out = vec![];
    walk(&c.items, &c.auth, &pre, &test, folder.is_none(), folder, &mut out);
    if out.is_empty() {
        return Err(match folder {
            Some(f) => format!("No requests in a folder named \"{f}\""),
            None => "The collection has no requests to run".into(),
        });
    }
    Ok(out)
}

#[derive(Clone, Debug, Default)]
pub struct Options {
    pub iterations: usize,
    pub data: Vec<BTreeMap<String, String>>,
    pub delay_ms: u64,
    pub timeout_ms: u64,
    pub insecure: bool,
    pub bail: bool,
    pub packages: BTreeMap<String, String>,
}

/// Variables of the run, by scope.
#[derive(Clone, Debug, Default)]
pub struct Scopes {
    pub environment: BTreeMap<String, String>,
    pub collection: BTreeMap<String, String>,
    pub globals: BTreeMap<String, String>,
    pub local: BTreeMap<String, String>,
    pub data: BTreeMap<String, String>,
}

impl Scopes {
    fn vars(&self) -> Vars {
        let mut v = Vars::default();
        for (k, x) in &self.globals {
            v.set(k, x);
        }
        for m in [&self.collection, &self.environment, &self.data, &self.local] {
            for (k, x) in m {
                v.set(k, x);
            }
        }
        v
    }

    fn apply(&mut self, changes: &Value) {
        for (scope, map) in [("environment", &mut self.environment), ("collection", &mut self.collection), ("globals", &mut self.globals), ("local", &mut self.local)] {
            for (k, val) in changes[scope].as_object().into_iter().flatten() {
                match val.as_str() {
                    Some(s) => {
                        map.insert(k.clone(), s.to_string());
                    }
                    None => {
                        map.remove(k);
                    }
                }
            }
        }
    }
}

pub fn kv_map(list: &[KV]) -> BTreeMap<String, String> {
    list.iter().filter(|k| k.enabled && !k.key.is_empty()).map(|k| (k.key.clone(), k.value.clone())).collect()
}

pub fn node() -> Option<std::path::PathBuf> {
    let exe = if cfg!(windows) { "node.exe" } else { "node" };
    std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).map(|d| d.join(exe)).find(|f| f.is_file()))
}

/// Run one script chain in Node: the sandbox's answer, or an error.
async fn script(node: &std::path::Path, file: &std::path::Path, input: &Value) -> Value {
    use tokio::io::AsyncWriteExt;
    let child = tokio::process::Command::new(node).arg(file).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).kill_on_drop(true).spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => return json!({ "error": format!("can't start node: {e}") }),
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(input.to_string().as_bytes()).await;
    }
    match tokio::time::timeout(std::time::Duration::from_secs(30), child.wait_with_output()).await {
        Ok(Ok(o)) => serde_json::from_slice(&o.stdout).unwrap_or_else(|_| json!({ "error": format!("script failed: {}", String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or("no output")) })),
        Ok(Err(e)) => json!({ "error": e.to_string() }),
        Err(_) => json!({ "error": "script took more than 30 s" }),
    }
}

/// The whole run, as JSON: what the CLI prints and a monitor keeps.
pub async fn run(steps: &[Step], mut scopes: Scopes, o: &Options, mut on_result: impl FnMut(&Value)) -> Value {
    let started = Instant::now();
    let node = node();
    let has_scripts = steps.iter().any(|s| !s.pre.is_empty() || !s.test.is_empty());
    let dir = std::env::temp_dir().join(format!("apiferry-run-{}", std::process::id()));
    let file = dir.join("sandbox.js");
    let mut notes = vec![];
    if has_scripts {
        if node.is_none() {
            notes.push("Scripts were skipped: install Node.js to run pre-request and test scripts.".to_string());
        } else if std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&file, format!("var self={{postMessage:function(s){{process.stdout.write(s)}}}};\n{SANDBOX}{HARNESS}"))).is_err() {
            notes.push("Scripts were skipped: can't write a temporary file.".to_string());
        }
    }
    let scripts_on = has_scripts && node.is_some() && file.is_file();
    let iterations = o.iterations.max(if o.data.is_empty() { 1 } else { o.data.len() });
    let mut results = vec![];
    let (mut passed, mut failed, mut errors) = (0usize, 0usize, 0usize);
    'outer: for it in 0..iterations {
        scopes.data = o.data.get(it % o.data.len().max(1)).cloned().unwrap_or_default();
        let mut i = 0;
        let mut hops = 0;
        while i < steps.len() {
            let st = &steps[i];
            scopes.local.clear();
            let mut draft = st.request.clone();
            let mut next: Option<Option<String>> = None;
            let mut script_errors = vec![];
            let info = json!({ "requestName": st.name, "requestId": "", "iteration": it, "iterationCount": iterations });
            let vars_json = |s: &Scopes| json!({ "environment": s.environment, "collection": s.collection, "globals": s.globals, "local": s.local, "data": s.data, "vault": {} });
            if scripts_on && !st.pre.is_empty() {
                let built = build_request(&RequestData { body: Body::None, ..draft.clone() }, &Auth::None, &scopes.vars());
                let input = json!({ "phase": "prerequest", "chain": st.pre.iter().map(|(l, c)| json!({ "label": l, "code": c })).collect::<Vec<_>>(),
                    "vars": vars_json(&scopes), "request": { "method": draft.method, "url": built.url, "headers": draft.headers }, "response": null, "info": info, "packages": o.packages });
                let out = script(node.as_deref().unwrap_or(std::path::Path::new("node")), &file, &input).await;
                scopes.apply(&out["vars"]);
                if let Some(r) = out.get("request").filter(|r| r.is_object()) {
                    draft.url = r["url"].as_str().unwrap_or(&draft.url).to_string();
                    draft.method = r["method"].as_str().unwrap_or(&draft.method).to_string();
                    if let Ok(h) = serde_json::from_value(r["headers"].clone()) {
                        draft.headers = h;
                    }
                }
                if let Some(e) = out["error"].as_str() {
                    script_errors.push(format!("pre-request: {e}"));
                }
                if out.get("next").is_some() {
                    next = Some(out["next"].as_str().map(str::to_string));
                }
                if out["skip"].as_bool() == Some(true) {
                    i += 1;
                    continue;
                }
            }
            let vars = scopes.vars();
            let mut req = build_request(&draft, &st.auth, &vars);
            req.insecure = draft.settings.ssl_verify.map(|v| !v).unwrap_or(o.insecure);
            req.timeout_ms = draft.settings.timeout_ms.unwrap_or(if o.timeout_ms == 0 { 30_000 } else { o.timeout_ms });
            let (method, url) = (req.method.clone(), req.url.clone());
            let sent_headers: Vec<Value> = req.headers.iter().map(|(k, v)| json!({ "key": k, "value": v })).collect();
            let resp = apiferry_core::engine::send(req).await;
            let mut tests: Vec<Value> = vec![];
            let mut row = json!({ "name": st.name, "method": method, "url": url, "iteration": it });
            match &resp {
                Ok(r) => {
                    row["status"] = json!(r.status);
                    row["status_text"] = json!(r.status_text);
                    row["ms"] = json!(r.time_ms);
                    row["size"] = json!(r.size);
                    if scripts_on && !st.test.is_empty() {
                        let input = json!({ "phase": "test", "chain": st.test.iter().map(|(l, c)| json!({ "label": l, "code": c })).collect::<Vec<_>>(),
                            "vars": vars_json(&scopes), "request": { "method": method, "url": url, "headers": sent_headers },
                            "response": { "code": r.status, "status": r.status_text, "time": r.time_ms, "size": r.size, "headers": r.headers, "body": if r.body_is_base64 { "" } else { r.body.as_str() } },
                            "info": info, "packages": o.packages });
                        let out = script(node.as_deref().unwrap_or(std::path::Path::new("node")), &file, &input).await;
                        scopes.apply(&out["vars"]);
                        tests = out["tests"].as_array().cloned().unwrap_or_default();
                        if let Some(e) = out["error"].as_str() {
                            script_errors.push(format!("test script: {e}"));
                        }
                        if out.get("next").is_some() {
                            next = Some(out["next"].as_str().map(str::to_string));
                        }
                    }
                }
                Err(e) => {
                    errors += 1;
                    row["error"] = json!(e);
                }
            }
            for t in &tests {
                if t["skipped"].as_bool() == Some(true) {
                    continue;
                }
                if t["passed"].as_bool() == Some(true) {
                    passed += 1;
                } else {
                    failed += 1;
                }
            }
            if !script_errors.is_empty() {
                errors += 1;
                row["script_error"] = json!(script_errors.join("\n"));
            }
            row["tests"] = json!(tests);
            on_result(&row);
            let bad = row.get("error").is_some() || row.get("script_error").is_some() || tests.iter().any(|t| t["passed"].as_bool() == Some(false));
            results.push(row);
            if o.bail && bad {
                notes.push("Stopped at the first failure (--bail).".into());
                break 'outer;
            }
            if o.delay_ms > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(o.delay_ms)).await;
            }
            match next {
                Some(None) => break,
                Some(Some(name)) => match steps.iter().position(|s| s.name == name) {
                    Some(p) if hops < 1000 => {
                        hops += 1;
                        i = p
                    }
                    _ => i += 1,
                },
                None => i += 1,
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    json!({
        "requests": results.len(), "tests_passed": passed, "tests_failed": failed, "errors": errors, "iterations": iterations,
        "ms": started.elapsed().as_millis() as u64, "notes": notes, "results": results,
        "ok": failed == 0 && errors == 0,
    })
}

/// One request's lines, as the command prints them and a monitor shows them.
pub fn result_text(r: &Value) -> String {
    let s = |k: &str| r[k].as_str().unwrap_or("").to_string();
    let mut out = format!("{}\n", s("name"));
    match (r.get("error"), r["status"].as_u64()) {
        (Some(e), _) => out += &format!("  ! {} {}  {}\n", s("method"), s("url"), e.as_str().unwrap_or("")),
        (None, Some(code)) => out += &format!("  {} {}  [{code} {}, {} ms]\n", s("method"), s("url"), s("status_text"), r["ms"]),
        _ => {}
    }
    if let Some(e) = r["script_error"].as_str() {
        out += &format!("  ! {e}\n");
    }
    for t in r["tests"].as_array().into_iter().flatten() {
        let name = t["name"].as_str().unwrap_or("");
        out += &if t["skipped"].as_bool() == Some(true) {
            format!("  - {name} (skipped)\n")
        } else if t["passed"].as_bool() == Some(true) {
            format!("  ✓ {name}\n")
        } else {
            format!("  ✗ {name}: {}\n", t["error"].as_str().unwrap_or(""))
        };
    }
    out
}

/// The notes and the totals line.
pub fn summary(r: &Value) -> String {
    let mut out = String::new();
    for n in r["notes"].as_array().into_iter().flatten() {
        out += &format!("note: {}\n", n.as_str().unwrap_or(""));
    }
    out + &format!(
        "{} requests, {} iterations: {} tests passed, {} failed, {} errors ({} ms)",
        r["requests"], r["iterations"], r["tests_passed"], r["tests_failed"], r["errors"], r["ms"]
    )
}

// ---------------------------------------------------------------- the command

const HELP: &str = "Run a collection, as the app's Runner does.

  apiferry-server run <collection.json> [options]

The collection is a Postman (v2.0/v2.1) or Apiferry export, or any file the app imports.
  -e, --environment <file>       an environment export
  -g, --globals <file>           globals (an environment export)
  -d, --iteration-data <file>    CSV or JSON rows, one per iteration
  -n, --iteration-count <n>      run the collection n times
      --folder <name>            only this folder
      --env-var <key=value>      set an environment variable (repeatable)
      --global-var <key=value>   set a global variable (repeatable)
      --delay-request <ms>       wait between requests
      --timeout-request <ms>     per request (default 30000)
  -k, --insecure                 don't check TLS certificates
      --bail                     stop at the first failure
      --reporter-json <file>     write the full results as JSON
      --packages <folder>        pm.require packages: one .js file per package
  -s, --silent                   only the summary

Pre-request and test scripts run in Node.js when it is installed.
Exit code: 0 when every test passed and every request was sent, 1 otherwise.
";

fn read(path: &str) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("can't read {path}: {e}"))
}

fn import_vars(path: &str) -> Result<BTreeMap<String, String>, String> {
    let r = apiferry_core::import::import_any(&read(path)?).map_err(|e| format!("{path}: {e}"))?;
    let e = r.environments.into_iter().next().ok_or_else(|| format!("{path} isn't an environment export"))?;
    Ok(kv_map(&e.variables))
}

pub async fn cli(args: &[String]) -> i32 {
    match cli_inner(args).await {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e}\n\nRun `apiferry-server run --help` for the options.");
            2
        }
    }
}

async fn cli_inner(args: &[String]) -> Result<i32, String> {
    if args.is_empty() || args.iter().any(|a| a == "-h" || a == "--help") {
        print!("{HELP}");
        return Ok(0);
    }
    let mut file = None;
    let mut o = Options::default();
    let mut scopes = Scopes::default();
    let (mut env_file, mut globals_file, mut data_file, mut folder, mut report, mut packages) = (None, None, None, None, None, None);
    let mut env_set = vec![];
    let mut glob_set = vec![];
    let mut silent = false;
    let mut i = 0;
    let need = |i: &mut usize| -> Result<String, String> {
        *i += 1;
        args.get(*i).cloned().ok_or_else(|| format!("{} needs a value", args[*i - 1]))
    };
    while i < args.len() {
        match args[i].as_str() {
            "-e" | "--environment" => env_file = Some(need(&mut i)?),
            "-g" | "--globals" => globals_file = Some(need(&mut i)?),
            "-d" | "--iteration-data" => data_file = Some(need(&mut i)?),
            "-n" | "--iteration-count" => o.iterations = need(&mut i)?.parse().map_err(|_| "--iteration-count needs a number")?,
            "--folder" => folder = Some(need(&mut i)?),
            "--env-var" => env_set.push(need(&mut i)?),
            "--global-var" => glob_set.push(need(&mut i)?),
            "--delay-request" => o.delay_ms = need(&mut i)?.parse().map_err(|_| "--delay-request needs a number")?,
            "--timeout-request" => o.timeout_ms = need(&mut i)?.parse().map_err(|_| "--timeout-request needs a number")?,
            "-k" | "--insecure" => o.insecure = true,
            "--bail" => o.bail = true,
            "--reporter-json" => report = Some(need(&mut i)?),
            "--packages" => packages = Some(need(&mut i)?),
            "-s" | "--silent" => silent = true,
            a if a.starts_with('-') => return Err(format!("unknown option {a}")),
            a => {
                if file.is_some() {
                    return Err(format!("one collection at a time ({a})"));
                }
                file = Some(a.to_string())
            }
        }
        i += 1;
    }
    let file = file.ok_or("which collection? apiferry-server run <collection.json>")?;
    let imported = apiferry_core::import::import_any(&read(&file)?).map_err(|e| format!("{file}: {e}"))?;
    let col = imported.collections.into_iter().next().ok_or_else(|| format!("{file} has no collection"))?;
    let steps = steps(&col, folder.as_deref())?;
    scopes.collection = kv_map(&col.variables);
    if let Some(f) = env_file {
        scopes.environment = import_vars(&f)?;
    }
    if let Some(f) = globals_file {
        scopes.globals = import_vars(&f)?;
    }
    for (list, map) in [(env_set, &mut scopes.environment), (glob_set, &mut scopes.globals)] {
        for kv in list {
            let (k, v) = kv.split_once('=').ok_or_else(|| format!("{kv}: use key=value"))?;
            map.insert(k.to_string(), v.to_string());
        }
    }
    if let Some(f) = data_file {
        o.data = apiferry_core::datafile::parse(&read(&f)?).map_err(|e| format!("{f}: {e}"))?;
    }
    if let Some(dir) = packages {
        for e in std::fs::read_dir(&dir).map_err(|e| format!("can't read {dir}: {e}"))?.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "js") {
                if let (Some(name), Ok(code)) = (p.file_stem().map(|s| s.to_string_lossy().to_string()), std::fs::read_to_string(&p)) {
                    o.packages.insert(name, code);
                }
            }
        }
    }
    if !silent {
        println!("{}\n", col.name);
    }
    let report_json = run(&steps, scopes, &o, |r| {
        if !silent {
            println!("{}", result_text(r));
        }
    })
    .await;
    println!("{}", summary(&report_json));
    if let Some(f) = report {
        std::fs::write(&f, serde_json::to_string_pretty(&report_json).unwrap_or_default()).map_err(|e| format!("can't write {f}: {e}"))?;
    }
    Ok(if report_json["ok"].as_bool() == Some(true) { 0 } else { 1 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flattens_with_inheritance() {
        let r = apiferry_core::import::import_any(
            r#"{"info":{"name":"C","schema":"https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},
            "auth":{"type":"bearer","bearer":[{"key":"token","value":"t"}]},
            "event":[{"listen":"test","script":{"exec":["pm.test('c', ()=>{})"]}}],
            "item":[{"name":"F","item":[{"name":"A","request":{"method":"GET","url":"http://x/a"},"event":[{"listen":"prerequest","script":{"exec":["1"]}}]}]},
                    {"name":"B","request":{"method":"GET","url":"http://x/b","auth":{"type":"noauth"}}},
                    {"name":"W","request":{"method":"WS","url":"ws://x"}}]}"#,
        )
        .unwrap();
        let s = steps(&r.collections[0], None).unwrap();
        assert_eq!(s.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["A", "B"]);
        assert!(matches!(s[0].auth, Auth::Bearer { .. }));
        assert!(matches!(s[1].auth, Auth::None));
        assert_eq!((s[0].pre.len(), s[0].test.len()), (1, 1));
        assert_eq!(steps(&r.collections[0], Some("F")).unwrap().len(), 1);
        assert!(steps(&r.collections[0], Some("Nope")).is_err());
    }
}
