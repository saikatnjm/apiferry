//! Unit tests for the pm.* script engine: one or more per supported feature.
use super::*;
use std::cell::RefCell;

fn req() -> SendRequest {
    SendRequest {
        method: "GET".into(),
        url: "https://api.example.com/users?page=2&q=x".into(),
        headers: vec![("Accept".into(), "application/json".into())],
        body: SendBody::None,
        timeout_ms: 60_000,
        follow_redirects: true,
        ..Default::default()
    }
}

fn resp(code: u16, body: &str) -> SendResponse {
    SendResponse {
        status: code,
        status_text: if code == 200 { "OK".into() } else { "Not Found".into() },
        headers: vec![
            ("Content-Type".into(), "application/json".into()),
            ("Set-Cookie".into(), "sid=abc123; Path=/; HttpOnly".into()),
            ("X-Count".into(), "7".into()),
        ],
        body: body.into(),
        body_is_base64: false,
        size: body.len() as u64,
        time_ms: 42,
        timings: None,
    }
}

fn pre(code: &str) -> ScriptInput {
    ScriptInput {
        phase: Phase::PreRequest,
        scripts: vec![(String::new(), code.into())],
        request: req(),
        ..Default::default()
    }
}

fn post(code: &str, r: SendResponse) -> ScriptInput {
    ScriptInput {
        phase: Phase::Test,
        scripts: vec![(String::new(), code.into())],
        request: req(),
        response: Some(r),
        ..Default::default()
    }
}

fn no_send(_: SendRequest) -> Result<SendResponse, String> {
    Err("no network in tests".into())
}

fn go(i: ScriptInput) -> ScriptOutput {
    run(i, &no_send)
}

fn logs(o: &ScriptOutput) -> Vec<String> {
    o.console.iter().map(|l| l.text.clone()).collect()
}

fn val<'a>(list: &'a [KV], k: &str) -> Option<&'a str> {
    list.iter().find(|x| x.key == k).map(|x| x.value.as_str())
}

/// Run `code` as tests against a 200 JSON response; every test must pass.
fn all_pass(code: &str) -> ScriptOutput {
    let o = go(post(
        code,
        resp(200, r#"{"id":5,"name":"Ada","tags":["a","b"],"nested":{"x":{"y":1}},"price":9.5}"#),
    ));
    assert!(o.error.is_none(), "error: {:?}", o.error);
    let failed: Vec<_> = o.tests.iter().filter(|t| !t.passed).collect();
    assert!(failed.is_empty(), "failed: {failed:#?}");
    assert!(!o.tests.is_empty());
    o
}

#[test]
fn no_scripts_means_no_engine() {
    let o = go(ScriptInput {
        scripts: vec![("x".into(), "  \n".into())],
        request: req(),
        ..Default::default()
    });
    assert!(o.error.is_none() && o.console.is_empty() && !o.request_changed);
}

#[test]
fn environment_write_back() {
    let mut i = pre(r#"
        pm.environment.set("token", "t-1");
        pm.environment.set("n", 5);
        pm.environment.set("obj", {a: 1});
        pm.environment.unset("old");
        console.log(pm.environment.get("keep"), pm.environment.has("old"), pm.environment.get("missing"));
    "#);
    let mut old = KV::new("old", "x");
    old.description = "d".into();
    let mut keep = KV::new("keep", "k");
    keep.secret = true;
    let mut off = KV::new("n", "disabled");
    off.enabled = false;
    i.environment = vec![old, keep, off];
    let o = go(i);
    assert!(o.error.is_none(), "{:?}", o.error);
    assert_eq!(logs(&o), vec!["k false undefined"]);
    assert_eq!(val(&o.environment, "token"), Some("t-1"));
    assert_eq!(val(&o.environment, "obj"), Some(r#"{"a":1}"#));
    assert_eq!(val(&o.environment, "old"), None);
    // a disabled variable that is set becomes enabled, and keeps its place and flags
    let n = o.environment.iter().find(|k| k.key == "n").unwrap();
    assert!(n.enabled && n.value == "5");
    assert!(o.environment.iter().find(|k| k.key == "keep").unwrap().secret);
    assert_eq!(o.changes.environment.get("old"), Some(&None));
    assert_eq!(o.changes.environment.get("token"), Some(&Some("t-1".into())));
    assert!(!o.changes.is_empty());
}

#[test]
fn all_scopes_and_precedence() {
    let mut i = pre(r#"
        console.log(pm.variables.get("a"), pm.variables.get("b"), pm.variables.get("c"), pm.variables.get("d"), pm.variables.get("e"));
        console.log(pm.variables.replaceIn("{{a}}-{{b}}-{{c}}-{{nope}}"));
        pm.collectionVariables.set("cv", "1");
        pm.globals.set("g", "2");
        pm.globals.unset("gone");
        pm.variables.set("loc", "3");
        console.log(pm.variables.get("loc"), JSON.stringify(pm.iterationData.toObject()), pm.iterationData.get("num") + 1);
        console.log(Object.keys(pm.variables.toObject()).sort().join(","));
        console.log(pm.collectionVariables.toObject().cv, pm.globals.has("g"));
    "#);
    i.globals = vec![
        KV::new("a", "glob"),
        KV::new("b", "glob"),
        KV::new("c", "glob"),
        KV::new("d", "glob"),
        KV::new("e", "glob"),
        KV::new("gone", "1"),
    ];
    i.collection_vars = vec![KV::new("a", "col"), KV::new("b", "col"), KV::new("c", "col"), KV::new("d", "col")];
    i.environment = vec![KV::new("a", "env"), KV::new("b", "env"), KV::new("c", "env")];
    i.iteration_data = Some(serde_json::json!({ "a": "data", "b": "data", "num": 41 }));
    i.local = vec![KV::new("a", "local")];
    let o = go(i);
    assert!(o.error.is_none(), "{:?}", o.error);
    let l = logs(&o);
    assert_eq!(l[0], "local data env col glob");
    assert_eq!(l[1], "local-data-env-{{nope}}");
    assert_eq!(l[2], r#"3 {"a":"data","b":"data","num":41} 42"#);
    assert_eq!(l[3], "a,b,c,cv,d,e,g,loc,num");
    assert_eq!(l[4], "1 true");
    assert_eq!(val(&o.collection_vars, "cv"), Some("1"));
    assert_eq!(val(&o.globals, "g"), Some("2"));
    assert_eq!(val(&o.globals, "gone"), None);
    assert_eq!(val(&o.local, "loc"), Some("3"));
    assert_eq!(val(&o.local, "a"), Some("local"));
}

#[test]
fn dynamic_variables_and_clear() {
    let mut i = pre(r#"
        const id = pm.variables.replaceIn("{{$guid}}");
        console.log(/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/.test(id));
        console.log(/^\d+$/.test(pm.variables.replaceIn("{{$timestamp}}")), pm.variables.replaceIn("{{$randomFirstName}}").length > 0);
        pm.environment.clear();
    "#);
    i.environment = vec![KV::new("x", "1"), KV::new("y", "2")];
    let o = go(i);
    assert_eq!(logs(&o), vec!["true", "true true"]);
    assert!(o.environment.is_empty());
}

#[test]
fn vault_is_async() {
    let mut i = pre(r#"
        const k = await pm.vault.get("key");
        await pm.vault.set("new", "s3");
        await pm.vault.unset("drop");
        console.log(k, pm.variables.replaceIn("{{vault:key}}"));
    "#);
    i.vault = vec![KV::new("key", "secret"), KV::new("drop", "x")];
    let o = go(i);
    assert!(o.error.is_none(), "{:?}", o.error);
    assert_eq!(logs(&o), vec!["secret secret"]);
    assert_eq!(val(&o.vault, "new"), Some("s3"));
    assert_eq!(val(&o.vault, "drop"), None);
}

#[test]
fn request_url_method_headers_body() {
    let o = go(pre(r#"
        console.log(pm.request.url.toString(), String(pm.request.url), pm.request.url.getHost(), pm.request.url.getPath(), pm.request.url.query.get("page"));
        console.log(pm.request.url.host.join("."), pm.request.url.protocol, pm.request.url.path.join("/"), pm.request.url.getQueryString());
        console.log(pm.request.headers.get("accept"), pm.request.headers.has("Accept"), pm.request.method, pm.request.body.isEmpty());
        pm.request.url.query.upsert({ key: "page", value: "3" });
        pm.request.url.query.add({ key: "debug", value: "1" });
        pm.request.url.query.remove("q");
        pm.request.headers.add({ key: "X-Trace", value: "t1" });
        pm.request.headers.upsert({ key: "accept", value: "text/plain" });
        pm.request.addHeader("X-Other: o");
        pm.request.removeHeader("X-Other");
        pm.request.method = "post";
        pm.request.body.update(JSON.stringify({ a: 1 }));
    "#));
    assert!(o.error.is_none(), "{:?}", o.error);
    let l = logs(&o);
    assert_eq!(
        l[0],
        "https://api.example.com/users?page=2&q=x https://api.example.com/users?page=2&q=x api.example.com /users 2"
    );
    assert_eq!(l[1], "api.example.com https users page=2&q=x");
    assert_eq!(l[2], "application/json true GET true");
    assert!(o.request_changed);
    assert_eq!(o.request.url, "https://api.example.com/users?page=3&debug=1");
    assert_eq!(o.request.method, "POST");
    assert_eq!(
        o.request.headers,
        vec![
            ("Accept".to_string(), "text/plain".to_string()),
            ("X-Trace".to_string(), "t1".to_string())
        ]
    );
    assert_eq!(o.request.body, SendBody::Text(r#"{"a":1}"#.into()));
    // settings the script can't see are kept
    assert_eq!(o.request.timeout_ms, 60_000);
}

#[test]
fn request_url_assignment_and_templates() {
    let mut i = pre(r#"
        pm.request.url = "{{base}}/v2/items";
        console.log(pm.request.url.getHost(), pm.request.url.getPath());
        pm.request.url.update(pm.request.url.toString() + "?x=1");
    "#);
    i.environment = vec![KV::new("base", "http://localhost:8080")];
    let o = go(i);
    assert!(o.error.is_none(), "{:?}", o.error);
    assert_eq!(logs(&o), vec!["localhost /v2/items"]);
    assert_eq!(o.request.url, "{{base}}/v2/items?x=1");
}

#[test]
fn reading_the_request_changes_nothing() {
    let mut i = pre("pm.request.url.toString(); pm.request.headers.toObject(); pm.request.body.toString(); pm.request.url.query.all();");
    i.request.url = "http://h/odd path?&a".into();
    let o = go(i);
    assert!(!o.request_changed);
    assert_eq!(o.request.url, "http://h/odd path?&a");
}

#[test]
fn request_form_bodies() {
    let mut i = pre(r#"
        console.log(pm.request.body.mode, pm.request.body.urlencoded.get("a"));
        pm.request.body.urlencoded.add({ key: "b", value: "2" });
    "#);
    i.request.body = SendBody::Form(vec![("a".into(), "1".into())]);
    let o = go(i);
    assert_eq!(logs(&o), vec!["urlencoded 1"]);
    assert_eq!(
        o.request.body,
        SendBody::Form(vec![("a".into(), "1".into()), ("b".into(), "2".into())])
    );

    let mut i = pre(r#"pm.request.body.raw = "changed";"#);
    i.request.body = SendBody::Text("orig".into());
    let o = go(i);
    assert_eq!(o.request.body, SendBody::Text("changed".into()));

    let mut i = pre(r#"pm.request.body = { mode: "formdata", formdata: [{ key: "f", value: "v" }] };"#);
    i.request.body = SendBody::Text("orig".into());
    let o = go(i);
    assert_eq!(o.request.body, SendBody::Multipart(vec![("f".into(), "v".into())]));
}

#[test]
fn response_basics() {
    let o = all_pass(
        r#"
        pm.test("fields", () => {
            pm.expect(pm.response.code).to.equal(200);
            pm.expect(pm.response.status).to.equal("OK");
            pm.expect(pm.response.responseTime).to.equal(42);
            pm.expect(pm.response.responseSize).to.be.above(10);
            pm.expect(pm.response.json().name).to.eql("Ada");
            pm.expect(pm.response.text()).to.include("Ada");
            pm.expect(pm.response.headers.get("content-type")).to.equal("application/json");
            pm.expect(pm.response.headers.has("X-Count", "7")).to.be.true;
            pm.expect(pm.response.size().body).to.be.a("number");
        });
        pm.test("assertions on the response", () => {
            pm.response.to.have.status(200);
            pm.response.to.have.status("OK");
            pm.response.to.be.ok;
            pm.response.to.be.success;
            pm.response.to.not.be.error;
            pm.response.to.not.be.clientError;
            pm.response.to.be.json;
            pm.response.to.be.withBody;
            pm.response.to.have.header("Content-Type");
            pm.response.to.have.header("x-count", "7");
            pm.response.to.not.have.header("X-Missing");
            pm.response.to.have.jsonBody("nested.x.y", 1);
            pm.response.to.have.jsonBody("tags[1]");
            pm.response.to.have.jsonBody();
            pm.response.to.have.body(/Ada/);
            pm.response.to.have.statusCodeClass(2);
            pm.expect(pm.response).to.have.status(200);
            pm.expect(pm.response).to.have.header("X-Count");
        });
        pm.test("schema", () => {
            pm.response.to.have.jsonSchema({ type: "object", required: ["id", "name"], properties: { id: { type: "integer" }, tags: { type: "array", items: { type: "string" } } } });
            pm.expect(pm.response.json()).to.not.have.jsonSchema({ type: "object", required: ["missing"] });
        });
    "#,
    );
    assert_eq!(o.tests.len(), 3);
}

#[test]
fn response_failures_have_messages() {
    let o = go(post(
        r#"
        pm.test("status", () => pm.response.to.have.status(201));
        pm.test("ok", () => pm.response.to.be.ok);
        pm.test("header", () => pm.response.to.have.header("X-Nope"));
        pm.test("json path", () => pm.response.to.have.jsonBody("id", 6));
        pm.test("schema", () => pm.response.to.have.jsonSchema({ required: ["zzz"] }));
        pm.test("passes", () => pm.response.to.be.notFound);
    "#,
        resp(404, r#"{"id":5}"#),
    ));
    let msgs: Vec<_> = o
        .tests
        .iter()
        .map(|t| (t.name.as_str(), t.passed, t.error.clone().unwrap_or_default()))
        .collect();
    assert_eq!(
        msgs[0],
        ("status", false, "expected response to have status code 201 but got 404".into())
    );
    assert_eq!(msgs[1], ("ok", false, "expected response code to be 200 but got 404".into()));
    assert!(msgs[2].2.contains("X-Nope"));
    assert!(msgs[3].2.contains("to equal 6 but got 5"));
    assert!(msgs[4].2.contains("required property 'zzz'"), "{}", msgs[4].2);
    assert!(msgs[5].1);
    assert!(o.error.is_none());
}

#[test]
fn chai_subset_passes() {
    all_pass(
        r#"
        const j = pm.response.json();
        pm.test("equality", () => {
            pm.expect(1).to.equal(1);
            pm.expect({ a: [1, 2] }).to.eql({ a: [1, 2] });
            pm.expect({ a: 1 }).to.deep.equal({ a: 1 });
            pm.expect({ a: 1 }).to.not.equal({ a: 1 });
            pm.expect("x").to.not.eql("y");
        });
        pm.test("include", () => {
            pm.expect("hello world").to.include("world");
            pm.expect([1, 2, 3]).to.include(2);
            pm.expect([{ a: 1 }]).to.deep.include({ a: 1 });
            pm.expect({ a: 1, b: 2 }).to.include({ a: 1 });
            pm.expect([1, 2]).to.contain(1);
            pm.expect("abc").to.not.include("z");
            pm.expect([1, 2, 3]).to.include.members([3, 1]);
            pm.expect({ a: 1, b: 2 }).to.include.keys("a");
            pm.expect({ a: 1, b: 2 }).to.have.all.keys("a", "b");
            pm.expect({ a: 1, b: 2 }).to.have.any.keys("a", "z");
        });
        pm.test("property", () => {
            pm.expect(j).to.have.property("name");
            pm.expect(j).to.have.property("id", 5);
            pm.expect(j).to.have.property("name").that.is.a("string");
            pm.expect(j).to.have.nested.property("nested.x.y", 1);
            pm.expect(j).to.not.have.property("nope");
        });
        pm.test("types", () => {
            pm.expect("s").to.be.a("string");
            pm.expect([]).to.be.an("array").that.is.empty;
            pm.expect({}).to.be.an("object");
            pm.expect(null).to.be.null;
            pm.expect(undefined).to.be.undefined;
            pm.expect(1).to.be.a("number");
            pm.expect(true).to.be.true;
            pm.expect(false).to.be.false;
            pm.expect(0).to.not.be.ok;
            pm.expect("x").to.be.ok;
            pm.expect(j.id).to.exist;
            pm.expect(j.none).to.not.exist;
            pm.expect(NaN).to.be.NaN;
            pm.expect(new Date()).to.be.instanceOf(Date);
        });
        pm.test("numbers", () => {
            pm.expect(5).to.be.above(4).and.below(6);
            pm.expect(5).to.be.at.least(5);
            pm.expect(5).to.be.at.most(5);
            pm.expect(5).to.be.within(1, 10);
            pm.expect(5).to.be.gt(1);
            pm.expect(5).to.be.lessThan(9);
            pm.expect(j.price).to.be.closeTo(9.4, 0.2);
            pm.expect(5).to.not.be.above(5);
        });
        pm.test("length, match, oneOf, satisfy, throw", () => {
            pm.expect(j.tags).to.have.lengthOf(2);
            pm.expect("abc").to.have.length(3);
            pm.expect("abc123").to.match(/\d+/);
            pm.expect("b").to.be.oneOf(["a", "b"]);
            pm.expect(3).to.satisfy(n => n > 2);
            pm.expect(() => { throw new Error("boom"); }).to.throw("boom");
            pm.expect(() => 1).to.not.throw();
            pm.expect([1, 2]).to.have.members([2, 1]);
            pm.expect("abc").to.have.string("bc");
        });
    "#,
    );
}

#[test]
fn chai_failure_messages() {
    let o = go(post(
        r#"
        pm.test("eq", () => pm.expect(1).to.equal(2));
        pm.test("not", () => pm.expect("a").to.not.equal("a"));
        pm.test("type", () => pm.expect(1).to.be.a("string"));
        pm.test("prop", () => pm.expect({}).to.have.property("x"));
        pm.test("len", () => pm.expect([1]).to.have.lengthOf(3));
        pm.test("note", () => pm.expect(1, "custom note").to.equal(2));
        pm.test("type error", () => { undefined.x; });
        pm.test("fail", () => pm.expect.fail("nope"));
    "#,
        resp(200, "{}"),
    ));
    let e: Vec<String> = o.tests.iter().map(|t| t.error.clone().unwrap_or_default()).collect();
    assert_eq!(e[0], "expected 1 to equal 2");
    assert_eq!(e[1], "expected 'a' to not equal 'a'");
    assert_eq!(e[2], "expected 1 to be a string");
    assert_eq!(e[3], "expected {} to have property 'x'");
    assert_eq!(e[4], "expected [ 1 ] to have a length of 3 but got 1");
    assert_eq!(e[5], "custom note: expected 1 to equal 2");
    assert!(e[6].starts_with("TypeError: "), "{}", e[6]);
    assert_eq!(e[7], "nope");
    assert!(o.tests.iter().all(|t| !t.passed));
}

#[test]
fn test_variants_async_done_skip() {
    let o = go(post(
        r#"
        pm.test("async passes", async () => { await Promise.resolve(1); pm.expect(1).to.equal(1); });
        pm.test("async fails", async () => { await null; pm.expect(1).to.equal(3); });
        pm.test("done style", function (done) { setTimeout(() => { pm.expect(2).to.equal(2); done(); }, 5); });
        pm.test("done with error", function (done) { done(new Error("bad")); });
        pm.test.skip("skipped one", () => { throw new Error("never"); });
        pm.test("no function");
    "#,
        resp(200, "{}"),
    ));
    assert!(o.error.is_none(), "{:?}", o.error);
    let t = &o.tests;
    assert!(t[0].passed);
    assert!(!t[1].passed && t[1].error.as_deref() == Some("expected 1 to equal 3"));
    assert!(t[2].passed);
    assert!(!t[3].passed && t[3].error.as_deref() == Some("bad"));
    assert!(t[4].skipped && t[5].skipped);
}

#[test]
fn console_formatting() {
    let o = go(pre(r#"
        console.log("a", 1, true, null, undefined, { x: [1, 2] });
        console.info("info"); console.warn("warn"); console.error(new TypeError("bad")); console.debug(function named() {});
        console.log(pm.request.headers);
        const o = {}; o.self = o; console.log(o);
    "#));
    let c = &o.console;
    assert_eq!(c[0].level, "log");
    assert_eq!(c[0].text, "a 1 true null undefined {\n  \"x\": [\n    1,\n    2\n  ]\n}");
    assert_eq!((c[1].level.as_str(), c[1].text.as_str()), ("info", "info"));
    assert_eq!((c[2].level.as_str(), c[2].text.as_str()), ("warn", "warn"));
    assert_eq!((c[3].level.as_str(), c[3].text.as_str()), ("error", "TypeError: bad"));
    assert_eq!((c[4].level.as_str(), c[4].text.as_str()), ("debug", "[Function: named]"));
    assert_eq!(c[5].text, "{\n  \"Accept\": \"application/json\"\n}");
    assert_eq!(c[6].text, "[object Object]");
}

#[test]
fn legacy_api() {
    let mut i = post(
        r#"
        tests["status is 200"] = responseCode.code === 200;
        tests["body has Ada"] = responseBody.indexOf("Ada") >= 0;
        tests["fails"] = false;
        postman.setEnvironmentVariable("legacy", JSON.parse(responseBody).id);
        postman.setGlobalVariable("lg", "1");
        postman.clearEnvironmentVariable("old");
        console.log(postman.getEnvironmentVariable("legacy"), postman.getResponseHeader("x-count"), responseTime, responseHeaders["X-Count"], environment.old, globals.g0, data.row, iteration, request.method, request.headers.Accept);
        postman.setNextRequest("Login");
    "#,
        resp(200, r#"{"id":5,"name":"Ada"}"#),
    );
    i.environment = vec![KV::new("old", "o")];
    i.globals = vec![KV::new("g0", "G")];
    i.iteration_data = Some(serde_json::json!({ "row": "r1" }));
    i.info.iteration = 3;
    let o = go(i);
    assert!(o.error.is_none(), "{:?}", o.error);
    assert_eq!(logs(&o), vec!["5 7 42 7 o G r1 3 GET application/json"]);
    let t: Vec<_> = o.tests.iter().map(|t| (t.name.as_str(), t.passed)).collect();
    assert_eq!(t, vec![("status is 200", true), ("body has Ada", true), ("fails", false)]);
    assert_eq!(val(&o.environment, "legacy"), Some("5"));
    assert_eq!(val(&o.environment, "old"), None);
    assert_eq!(val(&o.globals, "lg"), Some("1"));
    assert_eq!(o.next_request, Some(Some("Login".into())));
}

#[test]
fn execution_controls() {
    let o = go(pre("pm.execution.skipRequest(); pm.execution.setNextRequest(null);"));
    assert!(o.skip_request);
    assert_eq!(o.next_request, Some(None));
    let o = go(pre("console.log(1)"));
    assert!(!o.skip_request);
    assert_eq!(o.next_request, None);
    // skipRequest means nothing after the response
    let o = go(post("pm.execution.skipRequest()", resp(200, "")));
    assert!(!o.skip_request);
}

#[test]
fn info_and_cookies() {
    let mut i = post(
        r#"
        console.log(pm.info.eventName, pm.info.requestName, pm.info.requestId, pm.info.iteration, pm.info.iterationCount);
        console.log(pm.cookies.get("sid"), pm.cookies.has("sid"), pm.cookies.has("nope"), JSON.stringify(pm.cookies.toObject()), pm.cookies.one("sid").httpOnly);
        console.log(pm.response.cookies.get("sid"));
    "#,
        resp(200, ""),
    );
    i.info = ScriptInfo {
        request_name: "Get user".into(),
        request_id: "r1".into(),
        iteration: 1,
        iteration_count: 3,
    };
    let o = go(i);
    assert!(o.error.is_none(), "{:?}", o.error);
    assert_eq!(
        logs(&o),
        vec!["test Get user r1 1 3", r#"abc123 true false {"sid":"abc123"} true"#, "abc123"]
    );
    let o = go(pre(
        "console.log(pm.info.eventName, pm.info.iterationCount, pm.response, pm.cookies.get('x'))",
    ));
    assert_eq!(logs(&o), vec!["prerequest 1 null undefined"]);
}

#[test]
fn visualizer() {
    let o = go(post(
        r#"
        pm.visualizer.set(`<table>{{#each rows}}<tr><td>{{@index}}</td><td>{{name}}</td></tr>{{/each}}</table>{{#if empty}}x{{else}}<p>{{title}}</p>{{/if}}`,
            { rows: [{ name: "a<b" }, { name: "c" }], title: "T", empty: [] });
    "#,
        resp(200, ""),
    ));
    let v = o.visualizer.expect("visualizer");
    assert!(
        v.html
            .ends_with("<table><tr><td>0</td><td>a&#60;b</td></tr><tr><td>1</td><td>c</td></tr></table><p>T</p>"),
        "{}",
        v.html
    );
    assert!(v.html.contains("pm={getData:function(cb){cb(null,"));
    assert_eq!(v.data["title"], "T");
    assert!(v.template.starts_with("<table>{{#each rows}}"));
    let o = go(post("pm.visualizer.set('{{#each x}}')", resp(200, "")));
    assert!(o.visualizer.is_none());
    assert!(o.console[0].text.contains("is not closed"));
}

#[test]
fn script_order_labels_and_errors() {
    let i = ScriptInput {
        phase: Phase::PreRequest,
        scripts: vec![
            (
                "Collection \"C\"".into(),
                "pm.variables.set('order', 'c'); console.log('collection')".into(),
            ),
            (
                "Folder \"F\"".into(),
                "console.log('folder', pm.variables.get('order'));\nnotDefined();".into(),
            ),
            ("Folder \"G\"".into(), "this is not js".into()),
            (String::new(), "console.log('request ran'); throw new Error('own')".into()),
        ],
        request: req(),
        ..Default::default()
    };
    let o = go(i);
    assert_eq!(logs(&o), vec!["collection", "folder c", "request ran"]);
    let e = o.error.unwrap();
    let lines: Vec<&str> = e.lines().collect();
    assert_eq!(lines.len(), 3, "{e}");
    assert!(
        lines[0].starts_with("Folder \"F\": ReferenceError: notDefined is not defined") && lines[0].ends_with("(line 2)"),
        "{}",
        lines[0]
    );
    assert!(lines[1].starts_with("Folder \"G\": SyntaxError"), "{}", lines[1]);
    assert!(lines[2].starts_with("Error: own"), "{}", lines[2]);
}

#[test]
fn async_script_finishes_before_the_next_one() {
    let i = ScriptInput {
        phase: Phase::PreRequest,
        scripts: vec![
            ("one".into(), "setTimeout(() => pm.environment.set('late', 'yes'), 20);".into()),
            ("two".into(), "console.log(pm.environment.get('late'))".into()),
        ],
        request: req(),
        ..Default::default()
    };
    let o = go(i);
    assert!(o.error.is_none(), "{:?}", o.error);
    assert_eq!(logs(&o), vec!["yes"]);
    assert_eq!(val(&o.environment, "late"), Some("yes"));
}

#[test]
fn timers() {
    let o = go(pre(r#"
        const order = [];
        setTimeout(() => order.push("b"), 10);
        setTimeout(() => order.push("a"), 1);
        const t = setTimeout(() => order.push("never"), 5); clearTimeout(t);
        let n = 0; const iv = setInterval(() => { n++; if (n === 3) { clearInterval(iv); console.log(order.join(","), n); } }, 8);
    "#));
    assert!(o.error.is_none(), "{:?}", o.error);
    assert_eq!(logs(&o), vec!["a,b 3"]);
}

#[test]
fn send_request_callback_and_await() {
    let seen: RefCell<Vec<SendRequest>> = RefCell::new(vec![]);
    let send = |r: SendRequest| -> Result<SendResponse, String> {
        seen.borrow_mut().push(r.clone());
        if r.url.contains("fail") {
            return Err("connection refused".into());
        }
        Ok(resp(200, r#"{"token":"tok-9"}"#))
    };
    let mut i = pre(r#"
        pm.sendRequest("{{base}}/login", (err, res) => {
            pm.environment.set("cb_token", res.json().token);
            console.log("cb", err, res.code, res.headers.get("x-count"));
        });
        const r = await pm.sendRequest({
            url: "https://x.test/auth", method: "post",
            header: [{ key: "Content-Type", value: "application/json" }],
            body: { mode: "raw", raw: JSON.stringify({ u: 1 }) },
        });
        pm.environment.set("token", r.json().token);
        r.to.have.status(200);
        pm.sendRequest({ url: "https://x.test/form", method: "POST", header: { "X-A": "1" }, body: { mode: "urlencoded", urlencoded: [{ key: "k", value: "v" }] } }, () => {});
        try { await pm.sendRequest("https://fail.test/"); } catch (e) { console.log("caught", e.message); }
        pm.sendRequest("https://fail.test/2", (err, res) => console.log("cb err", err.message, res));
    "#);
    i.environment = vec![KV::new("base", "http://localhost:1")];
    i.request.insecure = true;
    let o = run(i, &send);
    assert!(o.error.is_none(), "{:?}", o.error);
    assert_eq!(val(&o.environment, "token"), Some("tok-9"));
    assert_eq!(val(&o.environment, "cb_token"), Some("tok-9"));
    let l = logs(&o);
    assert!(l.contains(&"cb null 200 7".to_string()), "{l:?}");
    assert!(l.contains(&"caught connection refused".to_string()), "{l:?}");
    assert!(l.contains(&"cb err connection refused null".to_string()), "{l:?}");
    let s = seen.borrow();
    assert_eq!(s.len(), 5);
    assert_eq!(s[0].url, "http://localhost:1/login");
    assert_eq!(s[0].method, "GET");
    assert!(s[0].insecure && s[0].timeout_ms == 60_000);
    assert_eq!(s[1].method, "POST");
    assert_eq!(s[1].headers, vec![("Content-Type".to_string(), "application/json".to_string())]);
    assert_eq!(s[1].body, SendBody::Text(r#"{"u":1}"#.into()));
    assert_eq!(s[2].headers, vec![("X-A".to_string(), "1".to_string())]);
    assert_eq!(s[2].body, SendBody::Form(vec![("k".into(), "v".into())]));
    // pm.sendRequest's errors are shown in the console, as in Postman
    assert!(o
        .console
        .iter()
        .any(|l| l.level == "error" && l.text.contains("connection refused")));
}

#[test]
fn network_time_does_not_count() {
    let send = |_: SendRequest| -> Result<SendResponse, String> {
        std::thread::sleep(Duration::from_millis(400));
        Ok(resp(200, "{}"))
    };
    let mut i = pre("await pm.sendRequest('http://a'); await pm.sendRequest('http://b'); console.log('done')");
    i.timeout_ms = 500;
    let o = run(i, &send);
    assert!(o.error.is_none() && !o.timed_out, "{:?}", o.error);
    assert_eq!(logs(&o), vec!["done"]);
}

#[test]
fn infinite_loop_times_out() {
    let started = Instant::now();
    let mut i = pre("console.log('before'); pm.environment.set('a', '1'); while (true) {}");
    i.timeout_ms = 300;
    let o = go(i);
    assert!(started.elapsed() < Duration::from_secs(3), "took {:?}", started.elapsed());
    assert!(o.timed_out);
    assert!(o.error.as_deref().unwrap().contains("timed out after 0.3 s"), "{:?}", o.error);
    // what ran before the loop is kept
    assert_eq!(logs(&o), vec!["before"]);
    assert_eq!(val(&o.environment, "a"), Some("1"));
}

#[test]
fn loop_that_catches_errors_still_times_out() {
    let mut i = pre("for (;;) { try { while (true) {} } catch (e) {} }");
    i.timeout_ms = 200;
    let o = go(i);
    assert!(o.timed_out);
}

#[test]
fn endless_timers_and_async_loops_time_out() {
    let mut i = pre("setInterval(() => {}, 1)");
    i.timeout_ms = 200;
    assert!(go(i).timed_out);
    let mut i = pre("(async () => { for (;;) await null; })()");
    i.timeout_ms = 200;
    assert!(go(i).timed_out);
    let mut i = pre("setTimeout(() => {}, 60000)");
    i.timeout_ms = 200;
    let t = Instant::now();
    assert!(go(i).timed_out);
    assert!(t.elapsed() < Duration::from_secs(2));
}

#[test]
fn memory_limit() {
    let o = go(pre("const a = []; for (;;) a.push('x'.repeat(1000) + a.length);"));
    assert!(!o.timed_out);
    assert!(o.error.as_deref().unwrap_or("").contains("out of memory"), "{:?}", o.error);
    // deep recursion is a RangeError, not a crash
    let o = go(pre("function f() { return f() + 1 } f()"));
    assert!(o.error.as_deref().unwrap_or("").contains("stack"), "{:?}", o.error);
}

#[test]
fn require_builtins_and_packages() {
    let mut i = pre(r#"
        const uuid = require("uuid");
        console.log(/^[0-9a-f-]{36}$/.test(uuid.v4()));
        const C = require("crypto-js");
        console.log(C.SHA256("abc").toString());
        console.log(C.HmacSHA256("what do ya want for nothing?", "Jefe").toString(C.enc.Hex));
        console.log(C.MD5("abc").toString(), C.SHA1("abc").toString().length, C.SHA512("abc").toString().length);
        console.log(C.enc.Base64.stringify(C.enc.Utf8.parse("héllo")), C.enc.Utf8.stringify(C.enc.Base64.parse("aMOpbGxv")));
        console.log(C.HmacSHA1("m", "k").toString(C.enc.Base64));
        console.log(CryptoJS.SHA256(C.enc.Hex.parse("616263")).toString() === C.SHA256("abc").toString());
        console.log(btoa("user:pass"), atob("dXNlcjpwYXNz"), require("btoa")("a"));
        const { expect } = require("chai"); expect(1).to.equal(1);
        console.log(require("my-lib").twice(21), pm.require("@team/my-lib").twice(1));
        try { require("lodash") } catch (e) { console.log(e.message) }
    "#);
    i.packages = vec![("my-lib".into(), "module.exports = { twice: n => n * 2 };".into())];
    let o = go(i);
    assert!(o.error.is_none(), "{:?}", o.error);
    let l = logs(&o);
    assert_eq!(l[0], "true");
    assert_eq!(l[1], "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    assert_eq!(l[2], "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
    assert_eq!(l[3], "900150983cd24fb0d6963f7d28e17f72 40 128");
    assert_eq!(l[4], "aMOpbGxv héllo");
    assert_eq!(l[5], base64_hmac_sha1());
    assert_eq!(l[6], "true");
    assert_eq!(l[7], "dXNlcjpwYXNz user:pass YQ==");
    assert_eq!(l[8], "42 2");
    assert!(l[9].starts_with("No package named \"lodash\""));
}

fn base64_hmac_sha1() -> String {
    // HMAC-SHA1("m", key "k") in base64, computed independently from the Rust side
    let h = hash::hash("SHA1", b"m", Some(b"k")).unwrap();
    const B: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in h.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        s.push(B[(n >> 18 & 63) as usize] as char);
        s.push(B[(n >> 12 & 63) as usize] as char);
        s.push(if c.len() > 1 { B[(n >> 6 & 63) as usize] as char } else { '=' });
        s.push(if c.len() > 2 { B[(n & 63) as usize] as char } else { '=' });
    }
    s
}

#[test]
fn binary_response_body_is_empty_text() {
    let mut r = resp(200, "AAEC");
    r.body_is_base64 = true;
    let o = go(post("console.log(JSON.stringify(pm.response.text()), responseBody.length)", r));
    assert_eq!(logs(&o), vec![r#""" 0"#]);
}

#[test]
fn each_run_is_fresh() {
    let o = go(pre("globalThis.leak = 1; Object.prototype.polluted = 1;"));
    assert!(o.error.is_none());
    let o = go(pre("console.log(typeof leak, ({}).polluted)"));
    assert_eq!(logs(&o), vec!["undefined undefined"]);
}

#[test]
fn memory_of_one_run() {
    let code = r#"
        pm.test("ok", () => pm.response.to.have.status(200));
        const j = pm.response.json(); pm.environment.set("id", j.id); console.log(j);
    "#;
    let t = Instant::now();
    let o = go(post(code, resp(200, r#"{"id":5}"#)));
    let took = t.elapsed();
    assert!(o.error.is_none() && o.tests[0].passed);
    let bytes = LAST_MEMORY.with(|m| m.get());
    eprintln!(
        "one typical test-script run: QuickJS heap {} KB, {:?} (debug build)",
        bytes / 1024,
        took
    );
    assert!(bytes > 0 && (bytes as usize) < MEMORY_LIMIT);
}

#[test]
fn cookie_jar_for_allowed_domains_only() {
    let mut i = pre(r#"
        const jar = pm.cookies.jar();
        jar.get("https://api.example.test/x", "sid", (e, v) => console.log("get", e, v));
        jar.set("https://api.example.test", "theme", "dark", (e) => console.log("set", e));
        jar.getAll("https://api.example.test", (e, all) => console.log("all", all.map(c => c.name).join(",")));
        jar.unset("https://api.example.test", "sid");
        jar.get("https://other.test", "a", (e) => console.log("blocked", !!e));
    "#);
    i.cookies = JarAccess {
        allowed: vec!["example.test".into()],
        cookies: vec![crate::cookiejar::Cookie {
            domain: "example.test".into(),
            path: "/".into(),
            name: "sid".into(),
            value: "abc".into(),
            expires: None,
            secure: false,
            http_only: false,
            host_only: false,
        }],
    };
    let o = go(i);
    assert!(o.error.is_none(), "{:?}", o.error);
    assert_eq!(logs(&o), ["get null abc", "set null", "all sid,theme", "blocked true"]);
    assert_eq!(
        o.jar_ops,
        vec![
            JarOp::Set {
                host: "api.example.test".into(),
                name: "theme".into(),
                value: "dark".into()
            },
            JarOp::Unset {
                host: "api.example.test".into(),
                name: "sid".into()
            },
        ]
    );
}
