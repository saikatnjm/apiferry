//! Postman collection v2.0 / v2.1, environments, and Postman data dumps; plus v2.1 export.
use super::*;
use crate::resolve::parse_query;
use serde_json::{json, Map, Value};

pub fn is_collection(v: &Value) -> bool {
    let schema = v.pointer("/info/schema").and_then(|s| s.as_str()).unwrap_or("");
    schema.contains("getpostman.com") || (v.pointer("/info/_postman_id").is_some() && v.get("item").is_some())
        || (v.get("info").is_some() && v.get("item").is_some_and(|i| i.is_array()))
}

pub fn is_environment(v: &Value) -> bool {
    v.get("_postman_variable_scope").is_some()
        || (v.get("values").is_some_and(|x| x.is_array()) && v.get("name").is_some() && v.get("item").is_none())
}

/// Old Postman v1 format (`order` / `requests` with `collectionId`).
pub fn is_v1(v: &Value) -> bool {
    v.get("order").is_some_and(|o| o.is_array())
        || v.pointer("/requests/0/collectionId").is_some()
}

/// Postman "Export data" dump: { collections: [...], environments: [...] }
pub fn is_dump(v: &Value) -> bool {
    v.get("collections").is_some_and(|c| c.is_array()) && v.get("version").is_some()
}

pub fn import_dump(v: &Value) -> Result<ImportResult, String> {
    let mut r = ImportResult { format: "Postman data dump", ..Default::default() };
    let mut skipped = 0;
    for c in arr(v, "collections") {
        if is_collection(c) && !is_v1(c) {
            r.collections.push(import_collection(c)?);
        } else {
            skipped += 1;
        }
    }
    if skipped > 0 && r.collections.is_empty() {
        return Err("This Postman dump only has v1 collections. Export them again as \"Collection v2.1\".".into());
    }
    for e in arr(v, "environments") {
        r.environments.push(import_environment(e));
    }
    Ok(r)
}

pub fn import_environment(v: &Value) -> ImportedEnvironment {
    ImportedEnvironment {
        name: non_empty(s(v, "name"), "Imported environment"),
        variables: arr(v, "values").iter().map(var).collect(),
    }
}

fn non_empty(s: String, fallback: &str) -> String {
    if s.trim().is_empty() {
        fallback.into()
    } else {
        s
    }
}

fn var(v: &Value) -> KV {
    KV {
        key: s(v, "key"),
        value: any_str(v.get("value").or_else(|| v.get("currentValue"))),
        enabled: v.get("enabled").and_then(|e| e.as_bool()).unwrap_or(!v.get("disabled").and_then(|d| d.as_bool()).unwrap_or(false)),
        description: description(v.get("description")),
        secret: s(v, "type") == "secret",
    }
}

fn description(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Object(o)) => o.get("content").and_then(|c| c.as_str()).unwrap_or("").to_string(),
        _ => String::new(),
    }
}

fn kv_list(v: Option<&Value>) -> Vec<KV> {
    match v {
        Some(Value::Array(a)) => a
            .iter()
            .filter(|x| x.is_object())
            .map(|x| KV {
                key: s(x, "key"),
                value: any_str(x.get("value")),
                enabled: !x.get("disabled").and_then(|d| d.as_bool()).unwrap_or(false),
                description: description(x.get("description")),
                secret: false,
            })
            .collect(),
        // v2.0 / old exports: headers as a "Key: value\n" string
        Some(Value::String(s)) => s
            .lines()
            .filter_map(|l| l.split_once(':'))
            .map(|(k, v)| KV::new(k.trim(), v.trim()))
            .collect(),
        _ => vec![],
    }
}

pub fn import_collection(v: &Value) -> Result<ImportedCollection, String> {
    let info = v.get("info").cloned().unwrap_or(Value::Null);
    Ok(ImportedCollection {
        name: non_empty(s(&info, "name"), "Imported collection"),
        description: description(info.get("description")),
        auth: v.get("auth").filter(|a| a.is_object()).map(auth).unwrap_or(Auth::None),
        variables: arr(v, "variable").iter().map(var).collect(),
        items: arr(v, "item").iter().map(item).collect(),
        pre_request_script: events(v).0,
        test_script: events(v).1,
    })
}

/// (pre-request, test) scripts of a collection, folder or request.
fn events(v: &Value) -> (String, String) {
    let (mut pre, mut test) = (String::new(), String::new());
    for ev in arr(v, "event") {
        match ev.get("listen").and_then(|l| l.as_str()) {
            Some("prerequest") => pre = script(ev),
            Some("test") => test = script(ev),
            _ => {}
        }
    }
    (pre, test)
}

/// Postman's saved responses ("examples").
fn examples(v: &Value) -> Vec<Example> {
    arr(v, "response")
        .iter()
        .map(|r| Example {
            name: non_empty(s(r, "name"), "Example"),
            status: r.get("code").and_then(|c| c.as_u64()).unwrap_or(200) as u16,
            status_text: s(r, "status"),
            headers: arr(r, "header").iter().map(|h| (s(h, "key"), s(h, "value"))).filter(|(k, _)| !k.is_empty()).collect(),
            body: s(r, "body"),
        })
        .collect()
}

fn item(v: &Value) -> ImportedItem {
    let name = non_empty(s(v, "name"), "Untitled");
    if v.get("item").is_some_and(|i| i.is_array()) {
        ImportedItem {
            name,
            data: ItemData::Folder(FolderData {
                auth: v.get("auth").filter(|a| a.is_object()).map(auth).unwrap_or(Auth::Inherit),
                description: description(v.get("description")),
                pre_request_script: events(v).0,
                test_script: events(v).1,
            }),
            children: arr(v, "item").iter().map(item).collect(),
        }
    } else {
        let mut req = v.get("request").map(request).unwrap_or_default();
        req.examples = examples(v);
        for ev in arr(v, "event") {
            let code = script(ev);
            match ev.get("listen").and_then(|l| l.as_str()) {
                Some("prerequest") => req.pre_request_script = code,
                Some("test") => {
                    req.captures = crate::capture::from_script(&code);
                    req.test_script = code;
                }
                _ => {}
            }
        }
        ImportedItem { name, data: ItemData::Request(req), children: vec![] }
    }
}

fn script(ev: &Value) -> String {
    match ev.pointer("/script/exec") {
        Some(Value::Array(lines)) => lines.iter().map(|l| l.as_str().unwrap_or("")).collect::<Vec<_>>().join("\n"),
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    }
}

fn url_of(v: Option<&Value>) -> (String, Vec<KV>) {
    match v {
        Some(Value::String(u)) => (u.clone(), parse_query(u)),
        Some(u @ Value::Object(_)) => {
            let raw = s(u, "raw");
            let mut params = kv_list(u.get("query"));
            if params.is_empty() {
                params = parse_query(&raw);
            }
            // Postman path variables (:id) are stored in url.variable; inline their values
            let mut raw = raw;
            for pv in arr(u, "variable") {
                let k = s(pv, "key");
                let val = any_str(pv.get("value"));
                if !k.is_empty() && !val.is_empty() {
                    raw = replace_path_var(&raw, &k, &val);
                }
            }
            if raw.is_empty() {
                raw = rebuild_url(u);
            }
            (raw, params)
        }
        _ => (String::new(), vec![]),
    }
}

fn replace_path_var(url: &str, key: &str, val: &str) -> String {
    let (path, query) = match url.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (url, None),
    };
    let segs: Vec<String> = path.split('/').map(|seg| if seg == format!(":{key}") { val.to_string() } else { seg.to_string() }).collect();
    let mut out = segs.join("/");
    if let Some(q) = query {
        out.push('?');
        out.push_str(q);
    }
    out
}

fn rebuild_url(u: &Value) -> String {
    let protocol = s(u, "protocol");
    let host = match u.get("host") {
        Some(Value::Array(h)) => h.iter().map(|x| x.as_str().unwrap_or("")).collect::<Vec<_>>().join("."),
        other => any_str(other),
    };
    let path = match u.get("path") {
        Some(Value::Array(p)) => p.iter().map(|x| any_str(Some(x))).collect::<Vec<_>>().join("/"),
        other => any_str(other),
    };
    let mut out = String::new();
    if !protocol.is_empty() {
        out.push_str(&protocol);
        out.push_str("://");
    }
    out.push_str(&host);
    if let Some(port) = u.get("port").map(|p| any_str(Some(p))).filter(|p| !p.is_empty()) {
        out.push(':');
        out.push_str(&port);
    }
    if !path.is_empty() {
        out.push('/');
        out.push_str(&path);
    }
    let q: Vec<String> = kv_list(u.get("query")).into_iter().filter(|q| q.enabled).map(|q| format!("{}={}", q.key, q.value)).collect();
    if !q.is_empty() {
        out.push('?');
        out.push_str(&q.join("&"));
    }
    out
}

fn request(v: &Value) -> RequestData {
    if let Value::String(url) = v {
        return RequestData { url: url.clone(), params: parse_query(url), ..Default::default() };
    }
    let (url, params) = url_of(v.get("url"));
    let headers = kv_list(v.get("header"));
    RequestData {
        method: non_empty(s(v, "method"), "GET").to_uppercase(),
        url,
        params,
        body: v.get("body").map(|b| body(b, &headers)).unwrap_or(Body::None),
        headers,
        auth: v.get("auth").filter(|a| a.is_object()).map(auth).unwrap_or(Auth::Inherit),
        description: description(v.get("description")),
        pre_request_script: String::new(),
        test_script: String::new(),
        captures: vec![],
        examples: vec![],
        // what Postman's format has no place for (WebSocket, Socket.IO, MQTT, gRPC settings),
        // kept by Apiferry's own export
        settings: v.get("_apiferry").and_then(|x| serde_json::from_value(x["settings"].clone()).ok()).unwrap_or_default(),
    }
}

fn body(b: &Value, headers: &[KV]) -> Body {
    if b.get("disabled").and_then(|d| d.as_bool()).unwrap_or(false) {
        return Body::None;
    }
    match b.get("mode").and_then(|m| m.as_str()).unwrap_or("") {
        "raw" => {
            let lang = b
                .pointer("/options/raw/language")
                .and_then(|l| l.as_str())
                .map(|s| s.to_string())
                .or_else(|| headers.iter().find(|h| h.key.eq_ignore_ascii_case("content-type")).map(|h| raw_lang_from_content_type(&h.value)))
                .unwrap_or_else(|| "text".into());
            Body::Raw { text: s(b, "raw"), lang }
        }
        "urlencoded" => Body::UrlEncoded { fields: kv_list(b.get("urlencoded")) },
        "formdata" => Body::FormData {
            fields: arr(b, "formdata")
                .iter()
                .map(|f| FormField {
                    key: s(f, "key"),
                    value: if s(f, "type") == "file" { any_str(f.get("src")) } else { any_str(f.get("value")) },
                    enabled: !f.get("disabled").and_then(|d| d.as_bool()).unwrap_or(false),
                    kind: if s(f, "type") == "file" { "file".into() } else { "text".into() },
                    data: String::new(),
                })
                .collect(),
        },
        "file" => Body::Binary {
            file_name: b.pointer("/file/src").and_then(|v| v.as_str()).unwrap_or("").rsplit(['/', '\\']).next().unwrap_or("").to_string(),
            data: String::new(),
        },
        "graphql" => Body::GraphQl {
            query: b.pointer("/graphql/query").map(|q| any_str(Some(q))).unwrap_or_default(),
            variables: b.pointer("/graphql/variables").map(|q| any_str(Some(q))).unwrap_or_default(),
        },
        _ => Body::None,
    }
}

/// Postman v2.1 stores auth params as [{key, value}], v2.0 as an object.
fn auth_params(a: &Value, kind: &str) -> Map<String, Value> {
    let mut m = Map::new();
    match a.get(kind) {
        Some(Value::Array(list)) => {
            for p in list {
                m.insert(s(p, "key"), p.get("value").cloned().unwrap_or(Value::Null));
            }
        }
        Some(Value::Object(o)) => m = o.clone(),
        _ => {}
    }
    m
}

fn auth(a: &Value) -> Auth {
    let kind = a.get("type").and_then(|t| t.as_str()).unwrap_or("noauth");
    let p = auth_params(a, kind);
    let g = |k: &str| any_str(p.get(k));
    match kind {
        "noauth" => Auth::None,
        "inherit" => Auth::Inherit,
        "bearer" => Auth::Bearer { token: g("token") },
        "basic" => Auth::Basic { username: g("username"), password: g("password") },
        "apikey" => Auth::ApiKey {
            key: g("key"),
            value: g("value"),
            location: if g("in") == "query" { ApiKeyIn::Query } else { ApiKeyIn::Header },
        },
        "oauth2" => Auth::OAuth2 {
            grant: match g("grant_type").as_str() {
                "password_credentials" => "password".into(),
                "" => "authorization_code".into(),
                other => other.to_string(),
            },
            token_url: g("accessTokenUrl"),
            client_id: g("clientId"),
            client_secret: g("clientSecret"),
            scope: g("scope"),
            username: g("username"),
            password: g("password"),
            client_auth: if g("client_authentication") == "body" { "body".into() } else { "header".into() },
            header_prefix: g("headerPrefix"),
            access_token: g("accessToken"),
        },
        "digest" => Auth::Digest { username: g("username"), password: g("password") },
        "awsv4" => Auth::AwsV4 { access_key: g("accessKey"), secret_key: g("secretKey"), session_token: g("sessionToken"), region: g("region"), service: g("service") },
        other => Auth::Other { kind: other.to_string(), raw: a.clone() },
    }
}

// ---------------- export (Postman v2.1) ----------------

fn kv_out(list: &[KV]) -> Value {
    Value::Array(
        list.iter()
            .filter(|k| !k.is_blank())
            .map(|k| {
                let mut o = json!({ "key": k.key, "value": k.value });
                if !k.enabled {
                    o["disabled"] = json!(true);
                }
                if !k.description.is_empty() {
                    o["description"] = json!(k.description);
                }
                o
            })
            .collect(),
    )
}

fn auth_out(a: &Auth) -> Option<Value> {
    let p = |pairs: &[(&str, &str)]| -> Value {
        Value::Array(pairs.iter().map(|(k, v)| json!({ "key": k, "value": v, "type": "string" })).collect())
    };
    Some(match a {
        Auth::Inherit => return None,
        Auth::None => json!({ "type": "noauth" }),
        Auth::Bearer { token } => json!({ "type": "bearer", "bearer": p(&[("token", token)]) }),
        Auth::Basic { username, password } => json!({ "type": "basic", "basic": p(&[("username", username), ("password", password)]) }),
        Auth::ApiKey { key, value, location } => json!({
            "type": "apikey",
            "apikey": p(&[("key", key), ("value", value), ("in", if *location == ApiKeyIn::Query { "query" } else { "header" })])
        }),
        Auth::OAuth2 { grant, token_url, client_id, client_secret, scope, username, password, client_auth, header_prefix, access_token } => json!({
            "type": "oauth2",
            "oauth2": p(&[
                ("grant_type", if grant == "password" { "password_credentials" } else { grant.as_str() }),
                ("accessTokenUrl", token_url),
                ("clientId", client_id),
                ("clientSecret", client_secret),
                ("scope", scope),
                ("username", username),
                ("password", password),
                ("client_authentication", if client_auth == "body" { "body" } else { "header" }),
                ("headerPrefix", header_prefix),
                ("accessToken", access_token),
                ("addTokenTo", "header"),
            ])
        }),
        Auth::Digest { username, password } => json!({ "type": "digest", "digest": p(&[("username", username), ("password", password), ("algorithm", "MD5")]) }),
        Auth::AwsV4 { access_key, secret_key, session_token, region, service } => json!({
            "type": "awsv4",
            "awsv4": p(&[("accessKey", access_key), ("secretKey", secret_key), ("sessionToken", session_token), ("region", region), ("service", service)])
        }),
        Auth::Other { raw, .. } => raw.clone(),
    })
}

fn body_out(b: &Body) -> Option<Value> {
    Some(match b {
        Body::None => return None,
        Body::Raw { text, lang } => json!({ "mode": "raw", "raw": text, "options": { "raw": { "language": lang } } }),
        Body::UrlEncoded { fields } => json!({ "mode": "urlencoded", "urlencoded": kv_out(fields) }),
        Body::FormData { fields } => json!({
            "mode": "formdata",
            "formdata": fields.iter().filter(|f| !f.key.is_empty()).map(|f| {
                let mut o = if f.kind == "file" { json!({ "key": f.key, "type": "file", "src": f.value }) } else { json!({ "key": f.key, "value": f.value, "type": "text" }) };
                if !f.enabled { o["disabled"] = json!(true); }
                o
            }).collect::<Vec<_>>()
        }),
        Body::GraphQl { query, variables } => json!({ "mode": "graphql", "graphql": { "query": query, "variables": variables } }),
        Body::Binary { file_name, .. } => json!({ "mode": "file", "file": { "src": file_name } }),
    })
}

fn script_out(listen: &str, code: &str) -> Value {
    json!({ "listen": listen, "script": { "type": "text/javascript", "exec": code.lines().collect::<Vec<_>>() } })
}

fn events_out(pre: &str, test: &str) -> Option<Value> {
    let mut events = vec![];
    if !pre.is_empty() {
        events.push(script_out("prerequest", pre));
    }
    if !test.is_empty() {
        events.push(script_out("test", test));
    }
    (!events.is_empty()).then_some(Value::Array(events))
}

fn item_out(it: &Item, all: &[Item]) -> Value {
    match &it.data {
        ItemData::Folder(f) => {
            let mut o = json!({ "name": it.name, "item": children_out(Some(&it.id), &it.collection_id, all) });
            if let Some(a) = auth_out(&f.auth) {
                o["auth"] = a;
            }
            if !f.description.is_empty() {
                o["description"] = json!(f.description);
            }
            if let Some(e) = events_out(&f.pre_request_script, &f.test_script) {
                o["event"] = e;
            }
            o
        }
        ItemData::Request(r) => {
            let mut req = json!({
                "method": r.method,
                "header": kv_out(&r.headers),
                "url": { "raw": r.url, "query": kv_out(&r.params) },
            });
            if let Some(a) = auth_out(&r.auth) {
                req["auth"] = a;
            }
            if let Some(b) = body_out(&r.body) {
                req["body"] = b;
            }
            if !r.description.is_empty() {
                req["description"] = json!(r.description);
            }
            if !r.settings.is_default() {
                req["_apiferry"] = json!({ "settings": r.settings });
            }
            let responses: Vec<Value> = r
                .examples
                .iter()
                .map(|e| json!({
                    "name": e.name, "code": e.status, "status": e.status_text,
                    "header": e.headers.iter().map(|(k, v)| json!({ "key": k, "value": v })).collect::<Vec<_>>(),
                    "body": e.body, "originalRequest": req.clone(),
                }))
                .collect();
            let mut o = json!({ "name": it.name, "request": req, "response": responses });
            if let Some(e) = events_out(&r.pre_request_script, &r.test_script) {
                o["event"] = e;
            }
            o
        }
    }
}

fn children_out(parent: Option<&String>, collection_id: &str, all: &[Item]) -> Vec<Value> {
    let mut kids: Vec<&Item> = all.iter().filter(|i| i.collection_id == collection_id && i.parent_id.as_ref() == parent).collect();
    kids.sort_by(|a, b| a.sort.partial_cmp(&b.sort).unwrap_or(std::cmp::Ordering::Equal));
    kids.into_iter().map(|k| item_out(k, all)).collect()
}

pub fn export_collection(c: &Collection, items: &[Item]) -> Value {
    let mut o = json!({
        "info": {
            "_postman_id": c.id,
            "name": c.name,
            "description": c.description,
            "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"
        },
        "item": children_out(None, &c.id, items),
        "variable": kv_out(&c.variables),
    });
    if let Some(a) = auth_out(&c.auth) {
        o["auth"] = a;
    }
    if let Some(e) = events_out(&c.pre_request_script, &c.test_script) {
        o["event"] = e;
    }
    o
}

pub fn export_environment(e: &Environment) -> Value {
    json!({
        "id": e.id,
        "name": e.name,
        "values": e.variables.iter().filter(|k| !k.is_blank()).map(|k| json!({ "key": k.key, "value": k.value, "enabled": k.enabled, "type": if k.secret { "secret" } else { "default" } })).collect::<Vec<_>>(),
        "_postman_variable_scope": "environment"
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
      "info": {"_postman_id": "x", "name": "Shop API", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},
      "auth": {"type": "bearer", "bearer": [{"key": "token", "value": "{{token}}", "type": "string"}]},
      "variable": [{"key": "base", "value": "https://api.shop.test"}],
      "item": [
        {"name": "Users", "item": [
          {"name": "Get user", "request": {"method": "GET", "header": [{"key": "Accept", "value": "application/json"}],
            "url": {"raw": "{{base}}/users/:id?verbose=true", "host": ["{{base}}"], "path": ["users", ":id"],
                    "query": [{"key": "verbose", "value": "true"}], "variable": [{"key": "id", "value": "42"}]}},
            "event": [{"listen": "test", "script": {"exec": ["pm.test('ok', () => {});"]}}]},
          {"name": "Create user", "request": {"method": "POST", "header": [],
            "body": {"mode": "raw", "raw": "{\"name\":\"a\"}", "options": {"raw": {"language": "json"}}},
            "url": "{{base}}/users"}}
        ]},
        {"name": "Login", "request": {"method": "POST", "auth": {"type": "noauth"},
          "body": {"mode": "urlencoded", "urlencoded": [{"key": "u", "value": "x"}, {"key": "p", "value": "y", "disabled": true}]},
          "url": {"raw": "{{base}}/login"}}}
      ]
    }"#;

    #[test]
    fn imports_postman() {
        let r = import_any(SAMPLE).unwrap();
        let c = &r.collections[0];
        assert_eq!(c.name, "Shop API");
        assert_eq!(c.request_count(), 3);
        assert!(matches!(c.auth, Auth::Bearer { .. }));
        let folder = &c.items[0];
        assert!(folder.data.is_folder());
        let ItemData::Request(get) = &folder.children[0].data else { panic!() };
        assert_eq!(get.url, "{{base}}/users/42?verbose=true");
        assert_eq!(get.params.len(), 1);
        assert!(get.test_script.contains("pm.test"));
        let ItemData::Request(login) = &c.items[1].data else { panic!() };
        assert_eq!(login.auth, Auth::None);
        let Body::UrlEncoded { fields } = &login.body else { panic!() };
        assert!(!fields[1].enabled);
    }

    #[test]
    fn oauth2_round_trip() {
        let c = r#"{"info":{"name":"O","schema":"https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},"auth":{"type":"oauth2","oauth2":[{"key":"grant_type","value":"client_credentials"},{"key":"accessTokenUrl","value":"https://id.example.com/token"},{"key":"clientId","value":"abc"},{"key":"scope","value":"read"},{"key":"accessToken","value":"tok"}]},"item":[]}"#;
        let r = import_any(c).unwrap();
        let a = r.collections[0].auth.clone();
        match &a {
            Auth::OAuth2 { grant, token_url, client_id, access_token, client_auth, .. } => {
                assert_eq!(
                    (grant.as_str(), token_url.as_str(), client_id.as_str(), access_token.as_str(), client_auth.as_str()),
                    ("client_credentials", "https://id.example.com/token", "abc", "tok", "header")
                );
            }
            a => panic!("{a:?}"),
        }
        assert_eq!(auth_out(&a).unwrap()["type"], "oauth2");
        let v = crate::resolve::Vars::new(None, &[]);
        let req = RequestData { url: "https://api.example.com".into(), ..Default::default() };
        let sent = crate::resolve::build_request(&req, &a, &v);
        assert!(sent.headers.iter().any(|(k, v)| k == "Authorization" && v == "Bearer tok"));
    }

    #[test]
    fn secret_env_round_trip() {
        let r = import_any(r#"{"name":"Dev","values":[{"key":"k","value":"v","type":"secret","enabled":true}],"_postman_variable_scope":"environment"}"#).unwrap();
        assert!(r.environments[0].variables[0].secret);
    }

    #[test]
    fn imports_environment() {
        let r = import_any(r#"{"name":"Dev","values":[{"key":"base","value":"http://x","enabled":true}],"_postman_variable_scope":"environment"}"#).unwrap();
        assert_eq!(r.environments[0].variables[0].value, "http://x");
    }

    #[test]
    fn socket_settings_survive() {
        let mut settings = ReqSettings::default();
        settings.grpc_method = "shop.v1.Shop/Get".into();
        settings.grpc_proto = "syntax = \"proto3\";".into();
        let req = RequestData { method: "GRPC".into(), url: "localhost:50051".into(), settings, ..Default::default() };
        let it = Item { id: "i".into(), collection_id: "c".into(), parent_id: None, name: "G".into(), sort: 0.0, data: ItemData::Request(req.clone()), rev: 0, updated_by: String::new(), updated_at: 0 };
        let col = json!({ "info": { "name": "C", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json" }, "item": [item_out(&it, &[it.clone()])] });
        let back = import_any(&col.to_string()).unwrap();
        let ItemData::Request(r) = &back.collections[0].items[0].data else { panic!() };
        assert_eq!(r.method, "GRPC");
        assert_eq!(r.settings, req.settings);
    }
}
