//! OpenAPI 3.x and Swagger 2.0 (JSON or YAML) → collection.
//! Requests are grouped into folders by their first tag; `{param}` path segments become
//! `{{param}}` collection variables; JSON bodies get an example generated from the schema.
use super::*;
use serde_json::{json, Value};

pub fn is_spec(v: &Value) -> bool {
    // `openapi: 3.1` unquoted in YAML parses as a number
    v.get("openapi").is_some_and(|x| x.is_string() || x.is_number()) && v.get("paths").is_some() || v.get("swagger").is_some()
}

const METHODS: [&str; 8] = ["get", "post", "put", "patch", "delete", "head", "options", "trace"];

/// `source_url` (when imported from a link) resolves relative server URLs like "/api".
pub fn import(spec: &Value, source_url: Option<&str>) -> Result<ImportResult, String> {
    let title = spec.pointer("/info/title").and_then(|t| t.as_str()).unwrap_or("Imported API").to_string();
    let description = spec.pointer("/info/description").and_then(|t| t.as_str()).unwrap_or("").to_string();
    let swagger2 = spec.get("swagger").is_some();

    let base_url = if swagger2 {
        // No `schemes` (common in springfox output): use the scheme the spec was fetched with.
        let src_scheme = source_url.and_then(|u| u.split_once("://")).map(|(s, _)| s).filter(|s| *s == "http" || *s == "https");
        let scheme = spec.pointer("/schemes/0").and_then(|s| s.as_str()).or(src_scheme).unwrap_or("https");
        let host = spec.get("host").and_then(|h| h.as_str()).map(|h| h.to_string()).unwrap_or_else(|| origin(source_url).unwrap_or_default());
        let base = spec.get("basePath").and_then(|b| b.as_str()).unwrap_or("");
        if host.contains("://") { format!("{host}{base}") } else if host.is_empty() { base.to_string() } else { format!("{scheme}://{host}{base}") }
    } else {
        let mut u = spec.pointer("/servers/0/url").and_then(|u| u.as_str()).unwrap_or("").to_string();
        // server variables: {var} → default
        if let Some(vars) = spec.pointer("/servers/0/variables").and_then(|v| v.as_object()) {
            for (k, v) in vars {
                let d = v.get("default").map(|d| any_str(Some(d))).unwrap_or_default();
                u = u.replace(&format!("{{{k}}}"), &d);
            }
        }
        if u.starts_with('/') || u.is_empty() {
            format!("{}{}", origin(source_url).unwrap_or_default(), u)
        } else {
            u
        }
    };
    let base_url = base_url.trim_end_matches('/').to_string();

    let mut variables = vec![KV::new("baseUrl", base_url.clone())];
    let (auth, mut auth_vars, auth_scheme) = security(spec, swagger2);
    variables.append(&mut auth_vars);

    // tag order from the spec's top-level `tags`, then first-seen order
    let mut folders: Vec<(String, Vec<ImportedItem>)> = arr(spec, "tags")
        .iter()
        .filter_map(|t| t.get("name").and_then(|n| n.as_str()).map(|n| (n.to_string(), vec![])))
        .collect();
    let mut root: Vec<ImportedItem> = vec![];

    let paths = spec.get("paths").and_then(|p| p.as_object()).ok_or("The spec has no paths.")?;
    for (path, path_item) in paths {
        let shared_params = arr(path_item, "parameters").to_vec();
        for m in METHODS {
            let Some(op) = path_item.get(m) else { continue };
            // Operation parameters override path-level ones with the same name and location.
            let op_params: Vec<Value> = arr(op, "parameters").iter().map(|p| deref(spec, p, 0)).collect();
            let mut params: Vec<Value> = shared_params
                .iter()
                .map(|p| deref(spec, p, 0))
                .filter(|p| !op_params.iter().any(|o| s(o, "name") == s(p, "name") && s(o, "in") == s(p, "in")))
                .collect();
            params.extend(op_params);

            let mut url_path = String::new();
            for seg in path.split('/') {
                if seg.is_empty() {
                    continue;
                }
                url_path.push('/');
                url_path.push_str(&seg.replace('{', "{{").replace('}', "}}"));
            }
            // keep a trailing slash: many backends (Django, for one) treat /audit/ and /audit differently
            if path.ends_with('/') && !url_path.is_empty() {
                url_path.push('/');
            }
            let mut query = vec![];
            let mut headers = vec![];
            for p in &params {
                let name = s(p, "name");
                let example = param_example(spec, p, swagger2);
                match s(p, "in").as_str() {
                    "path" => {
                        if !variables.iter().any(|v| v.key == name) {
                            variables.push(KV { description: s(p, "description"), ..KV::new(&name, example) });
                        }
                    }
                    "query" => query.push(KV {
                        enabled: p.get("required").and_then(|r| r.as_bool()).unwrap_or(false) || !example.is_empty(),
                        description: s(p, "description"),
                        ..KV::new(&name, example)
                    }),
                    "header" => headers.push(KV {
                        enabled: p.get("required").and_then(|r| r.as_bool()).unwrap_or(false) || !example.is_empty(),
                        description: s(p, "description"),
                        ..KV::new(&name, example)
                    }),
                    _ => {}
                }
            }
            let mut url = format!("{{{{baseUrl}}}}{url_path}");
            let q: Vec<String> = query.iter().filter(|q| q.enabled).map(|q| format!("{}={}", q.key, q.value)).collect();
            if !q.is_empty() {
                url.push('?');
                url.push_str(&q.join("&"));
            }

            let body = if swagger2 {
                params.iter().find(|p| s(p, "in") == "body").map(|p| {
                    let ex = example_for(spec, p.get("schema").unwrap_or(&Value::Null), 0);
                    Body::Raw { text: serde_json::to_string_pretty(&ex).unwrap_or_default(), lang: "json".into() }
                }).or_else(|| {
                    let form: Vec<KV> = params.iter().filter(|p| s(p, "in") == "formData").map(|p| KV::new(s(p, "name"), param_example(spec, p, true))).collect();
                    (!form.is_empty()).then_some(Body::UrlEncoded { fields: form })
                }).unwrap_or(Body::None)
            } else {
                op.get("requestBody").map(|rb| request_body(spec, &deref(spec, rb, 0))).unwrap_or(Body::None)
            };

            let name = op.get("summary").and_then(|s| s.as_str()).filter(|s| !s.is_empty())
                .or_else(|| op.get("operationId").and_then(|s| s.as_str()))
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("{} {}", m.to_uppercase(), path));
            let op_auth = match op.get("security") {
                Some(Value::Array(a)) if a.is_empty() => Auth::None,
                // An operation that names a different scheme than the collection's.
                Some(Value::Array(a)) => match a.iter().filter_map(|x| x.as_object()).flat_map(|o| o.keys()).next() {
                    Some(n) if Some(n.as_str()) != auth_scheme.as_deref() => scheme_auth(spec, swagger2, n).map(|(a, mut v)| {
                        for kv in v.drain(..) {
                            if !variables.iter().any(|x| x.key == kv.key) {
                                variables.push(kv);
                            }
                        }
                        a
                    }).unwrap_or(Auth::Inherit),
                    _ => Auth::Inherit,
                },
                _ if auth_scheme.is_none() => Auth::None,
                _ => Auth::Inherit,
            };
            let item = ImportedItem {
                name,
                data: ItemData::Request(RequestData {
                    method: m.to_uppercase(),
                    params: crate::resolve::params_from_url(&url, &query),
                    url,
                    headers,
                    auth: op_auth,
                    body,
                    description: s(op, "description"),
                    ..Default::default()
                }),
                children: vec![],
            };
            match op.pointer("/tags/0").and_then(|t| t.as_str()) {
                Some(tag) => match folders.iter_mut().find(|(n, _)| n == tag) {
                    Some((_, list)) => list.push(item),
                    None => folders.push((tag.to_string(), vec![item])),
                },
                None => root.push(item),
            }
        }
    }

    let mut items: Vec<ImportedItem> = folders
        .into_iter()
        .filter(|(_, l)| !l.is_empty())
        .map(|(name, children)| ImportedItem { name, data: ItemData::Folder(FolderData::default()), children })
        .collect();
    items.extend(root);

    let warnings = audit(spec, swagger2, &base_url);
    Ok(ImportResult {
        format: if swagger2 { "Swagger 2.0" } else { "OpenAPI 3" },
        collections: vec![ImportedCollection { name: title, description, auth, variables, items, ..Default::default() }],
        environments: vec![],
        warnings,
    })
}

fn origin(url: Option<&str>) -> Option<String> {
    let url = url?;
    let (scheme, rest) = url.split_once("://")?;
    let host = rest.split('/').next()?;
    Some(format!("{scheme}://{host}"))
}

/// Collection auth from the spec's global `security` only: a scheme that is merely defined
/// must not add an (empty) Authorization header to every request.
fn security(spec: &Value, swagger2: bool) -> (Auth, Vec<KV>, Option<String>) {
    let used = spec
        .get("security")
        .and_then(|s| s.as_array())
        .and_then(|a| a.iter().filter_map(|x| x.as_object()).flat_map(|o| o.keys()).next().cloned());
    match used.as_deref().and_then(|n| scheme_auth(spec, swagger2, n)) {
        Some((a, v)) => (a, v, used),
        None => (Auth::None, vec![], None),
    }
}

fn scheme_auth(spec: &Value, swagger2: bool, name: &str) -> Option<(Auth, Vec<KV>)> {
    let schemes = if swagger2 { spec.get("securityDefinitions") } else { spec.pointer("/components/securitySchemes") };
    let sch = deref(spec, schemes?.get(name)?, 0);
    let t = s(&sch, "type");
    let scheme = s(&sch, "scheme").to_lowercase();
    Some(match (t.as_str(), scheme.as_str()) {
        ("http", "bearer") | ("oauth2", _) | ("openIdConnect", _) => (Auth::Bearer { token: "{{bearerToken}}".into() }, vec![KV::new("bearerToken", "")]),
        ("http", "basic") | ("basic", _) => (
            Auth::Basic { username: "{{username}}".into(), password: "{{password}}".into() },
            vec![KV::new("username", ""), KV::new("password", "")],
        ),
        ("apiKey", _) => {
            let var = if name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') { name.to_string() } else { "apiKey".into() };
            (
                Auth::ApiKey {
                    key: s(&sch, "name"),
                    value: format!("{{{{{var}}}}}"),
                    location: if s(&sch, "in") == "query" { ApiKeyIn::Query } else { ApiKeyIn::Header },
                },
                vec![KV::new(&var, "")],
            )
        }
        _ => return None,
    })
}

fn request_body(spec: &Value, rb: &Value) -> Body {
    let Some(content) = rb.get("content").and_then(|c| c.as_object()) else { return Body::None };
    let pick = content.iter().find(|(ct, _)| ct.contains("json")).or_else(|| content.iter().next());
    let Some((ct, media)) = pick else { return Body::None };
    let example = media.get("example").cloned()
        .or_else(|| media.pointer("/examples").and_then(|e| e.as_object()).and_then(|o| o.values().next()).map(|e| deref(spec, e, 0)).and_then(|e| e.get("value").cloned()))
        .unwrap_or_else(|| example_for(spec, media.get("schema").unwrap_or(&Value::Null), 0));
    if ct.contains("x-www-form-urlencoded") || ct.contains("multipart") {
        let fields: Vec<(String, String)> = match &example {
            Value::Object(o) => o.iter().map(|(k, v)| (k.clone(), scalar(v))).collect(),
            _ => vec![],
        };
        if ct.contains("multipart") {
            return Body::FormData { fields: fields.into_iter().map(|(k, v)| FormField { key: k, value: v, enabled: true, kind: "text".into(), data: String::new() }).collect() };
        }
        return Body::UrlEncoded { fields: fields.into_iter().map(|(k, v)| KV::new(k, v)).collect() };
    }
    let text = match &example {
        Value::String(s) if !ct.contains("json") => s.clone(),
        v => serde_json::to_string_pretty(v).unwrap_or_default(),
    };
    Body::Raw { text, lang: raw_lang_from_content_type(ct) }
}

fn scalar(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn param_example(spec: &Value, p: &Value, swagger2: bool) -> String {
    if let Some(e) = p.get("example") {
        return scalar(e);
    }
    let schema = if swagger2 { p.clone() } else { deref(spec, p.get("schema").unwrap_or(&Value::Null), 0) };
    if let Some(d) = schema.get("default").or(schema.get("example")) {
        return scalar(d);
    }
    if let Some(e) = schema.pointer("/enum/0") {
        return scalar(e);
    }
    String::new()
}

/// Follow a local `$ref` ("#/components/schemas/Pet").
fn deref(spec: &Value, v: &Value, depth: u8) -> Value {
    if depth > 16 {
        return Value::Null;
    }
    match v.get("$ref").and_then(|r| r.as_str()) {
        Some(r) if r.starts_with("#/") => {
            let ptr = r[1..].replace("~1", "/").replace("~0", "~");
            spec.pointer(&ptr).map(|t| deref(spec, t, depth + 1)).unwrap_or(Value::Null)
        }
        _ => v.clone(),
    }
}

/// Build an example request body from a JSON schema (depth-limited to survive recursive
/// schemas). Fields marked `readOnly` (ids, timestamps the server sets) are left out: a client
/// does not send them.
pub fn example_for(spec: &Value, schema: &Value, depth: u8) -> Value {
    let mut budget = 2000u32;
    example_inner(spec, schema, depth, &mut budget)
}

/// A property the server sets and a client never sends: `readOnly` on the property itself
/// (also next to a `$ref` in OpenAPI 3.1) or on the schema it points to.
fn read_only(spec: &Value, prop: &Value) -> bool {
    let yes = |v: &Value| v.get("readOnly").and_then(|r| r.as_bool()) == Some(true);
    yes(prop) || (prop.get("$ref").is_some() && yes(&deref(spec, prop, 0)))
}

/// `budget` caps the total number of schema nodes visited, so recursive schemas with
/// many properties can't blow up exponentially.
fn example_inner(spec: &Value, schema: &Value, depth: u8, budget: &mut u32) -> Value {
    if depth > 6 || *budget == 0 {
        return Value::Null;
    }
    *budget -= 1;
    let schema = deref(spec, schema, 0);
    if let Some(e) = schema.get("example") {
        return e.clone();
    }
    if let Some(d) = schema.get("default") {
        return d.clone();
    }
    if let Some(e) = schema.pointer("/enum/0") {
        return e.clone();
    }
    for key in ["allOf"] {
        if let Some(list) = schema.get(key).and_then(|l| l.as_array()) {
            let mut merged = serde_json::Map::new();
            let mut last = Value::Null;
            for part in list {
                match example_inner(spec, part, depth + 1, budget) {
                    Value::Object(o) => merged.extend(o),
                    other => last = other, // allOf: [{$ref: SomeEnum}] wrappers
                }
            }
            // sibling `properties` next to allOf
            if let Some(props) = schema.get("properties").and_then(|p| p.as_object()) {
                for (k, v) in props.iter().filter(|(_, v)| !read_only(spec, v)) {
                    merged.insert(k.clone(), example_inner(spec, v, depth + 1, budget));
                }
            }
            if merged.is_empty() && !last.is_null() {
                return last;
            }
            return Value::Object(merged);
        }
    }
    for key in ["oneOf", "anyOf"] {
        if let Some(first) = schema.get(key).and_then(|l| l.get(0)) {
            return example_inner(spec, first, depth + 1, budget);
        }
    }
    if let Some(c) = schema.get("const") {
        return c.clone();
    }
    if let Some(e) = schema.pointer("/examples/0") {
        return e.clone(); // OpenAPI 3.1 / JSON Schema `examples`
    }
    // OpenAPI 3.1: type may be a list like ["string", "null"]
    let t = match schema.get("type") {
        Some(Value::String(t)) => t.as_str(),
        Some(Value::Array(ts)) => ts.iter().filter_map(|t| t.as_str()).find(|t| *t != "null").unwrap_or(""),
        _ => "",
    };
    let t = if t.is_empty() && schema.get("properties").is_some() { "object" } else { t };
    match t {
        "object" => {
            let mut o = serde_json::Map::new();
            if let Some(props) = schema.get("properties").and_then(|p| p.as_object()) {
                for (k, v) in props.iter().filter(|(_, v)| !read_only(spec, v)) {
                    o.insert(k.clone(), example_inner(spec, v, depth + 1, budget));
                }
            }
            Value::Object(o)
        }
        "array" => json!([example_inner(spec, schema.get("items").unwrap_or(&Value::Null), depth + 1, budget)]),
        "integer" | "number" => json!(0),
        "boolean" => json!(true),
        "string" => match schema.get("format").and_then(|f| f.as_str()) {
            Some("date-time") => json!("2026-01-01T00:00:00Z"),
            Some("date") => json!("2026-01-01"),
            Some("email") => json!("user@example.com"),
            Some("uuid") => json!("00000000-0000-0000-0000-000000000000"),
            _ => json!("string"),
        },
        _ => Value::Null,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_examples_leave_out_read_only_fields() {
        let spec = json!({ "definitions": {
            "Stamp": { "type": "string", "format": "date-time", "readOnly": true },
            "Order": { "type": "object", "properties": {
                "id": { "type": "integer", "readOnly": true },
                "copies": { "type": "integer", "example": 2 },
                "created_at": { "$ref": "#/definitions/Stamp" },
                "updated_at": { "$ref": "#/definitions/Stamp", "readOnly": true },
                "machine": { "type": "object", "properties": { "id": { "type": "integer", "readOnly": true }, "name": { "type": "string" } } }
            } },
            "Wrapped": { "allOf": [{ "$ref": "#/definitions/Order" }], "properties": { "note": { "type": "string" }, "trnx_id": { "type": "string", "readOnly": true } } }
        } });
        let order = example_for(&spec, &json!({ "$ref": "#/definitions/Order" }), 0);
        assert_eq!(order, json!({ "copies": 2, "machine": { "name": "string" } }));
        let wrapped = example_for(&spec, &json!({ "$ref": "#/definitions/Wrapped" }), 0);
        assert_eq!(wrapped, json!({ "copies": 2, "machine": { "name": "string" }, "note": "string" }));
    }

    #[test]
    fn imports_openapi3() {
        let spec = r##"{"openapi":"3.0.1","info":{"title":"Pets"},"servers":[{"url":"/api"}],
          "components":{"securitySchemes":{"b":{"type":"http","scheme":"bearer"}},
            "schemas":{"Pet":{"type":"object","properties":{"id":{"type":"integer"},"name":{"type":"string","example":"Rex"}}}}},
          "security":[{"b":[]}],
          "paths":{"/pets/{petId}":{"get":{"tags":["pets"],"summary":"Get pet","parameters":[{"name":"petId","in":"path","required":true,"schema":{"type":"integer","example":7}},{"name":"full","in":"query","required":true,"schema":{"type":"boolean","default":true}}]},
                   "put":{"tags":["pets"],"operationId":"updatePet","requestBody":{"content":{"application/json":{"schema":{"$ref":"#/components/schemas/Pet"}}}}}}}}"##;
        let v: Value = serde_json::from_str(spec).unwrap();
        let r = import(&v, Some("https://srv.test/swagger/v1/swagger.json")).unwrap();
        let c = &r.collections[0];
        assert_eq!(c.variables[0].value, "https://srv.test/api");
        assert!(matches!(c.auth, Auth::Bearer { .. }));
        assert!(c.variables.iter().any(|v| v.key == "petId" && v.value == "7"));
        let folder = &c.items[0];
        assert_eq!(folder.name, "pets");
        let ItemData::Request(get) = &folder.children[0].data else { panic!() };
        assert_eq!(get.url, "{{baseUrl}}/pets/{{petId}}?full=true");
        let ItemData::Request(put) = &folder.children[1].data else { panic!() };
        let Body::Raw { text, .. } = &put.body else { panic!() };
        assert!(text.contains("\"Rex\""));
    }

    #[test]
    fn keeps_trailing_slash() {
        let spec = r#"{"openapi":"3.0.1","info":{"title":"T"},"paths":{"/audit/":{"post":{}},"/audit/{id}":{"get":{}}}}"#;
        let r = import(&serde_json::from_str(spec).unwrap(), None).unwrap();
        let urls: Vec<String> = r.collections[0].items.iter().filter_map(|i| match &i.data { ItemData::Request(q) => Some(q.url.clone()), _ => None }).collect();
        assert!(urls.contains(&"{{baseUrl}}/audit/".to_string()), "{urls:?}");
        assert!(urls.contains(&"{{baseUrl}}/audit/{{id}}".to_string()), "{urls:?}");
    }
}

/// A quick security review of the spec, shown after import. Static checks only: nothing is
/// sent to the API.
pub fn audit(spec: &Value, swagger2: bool, base_url: &str) -> Vec<String> {
    let mut out = vec![];
    let local = |u: &str| ["localhost", "127.0.0.1", "0.0.0.0", "[::1]"].iter().any(|h| u.contains(h));
    // 1. transport
    let mut servers: Vec<String> = if swagger2 {
        arr(spec, "schemes").iter().filter_map(|x| x.as_str()).map(|sc| format!("{sc}://")).collect()
    } else {
        arr(spec, "servers").iter().map(|x| s(x, "url")).collect()
    };
    if servers.is_empty() {
        servers.push(base_url.to_string());
    }
    if let Some(u) = servers.iter().find(|u| u.starts_with("http://") && !local(u)) {
        out.push(format!("Plain HTTP server ({u}): credentials and data travel unencrypted. Use HTTPS."));
    }
    // 2. authentication
    let schemes = if swagger2 { spec.get("securityDefinitions") } else { spec.pointer("/components/securitySchemes") };
    let schemes = schemes.and_then(|x| x.as_object());
    let global = spec.get("security").and_then(|x| x.as_array()).is_some_and(|a| !a.is_empty());
    if schemes.is_none_or(|m| m.is_empty()) {
        out.push("No authentication is defined anywhere in the spec. If the API is not meant to be public, every endpoint is open.".into());
    }
    let mut open_writes = vec![];
    let mut secret_query = vec![];
    if let Some(paths) = spec.get("paths").and_then(|p| p.as_object()) {
        for (path, item) in paths {
            for m in METHODS {
                let Some(op) = item.get(m) else { continue };
                let op_sec = op.get("security").and_then(|x| x.as_array());
                let secured = match op_sec {
                    Some(a) => !a.is_empty() && !a.iter().any(|x| x.as_object().is_some_and(|o| o.is_empty())),
                    None => global,
                };
                if !secured && matches!(m, "post" | "put" | "patch" | "delete") {
                    open_writes.push(format!("{} {path}", m.to_uppercase()));
                }
                let params = arr(item, "parameters").iter().chain(arr(op, "parameters").iter()).map(|p| deref(spec, p, 0));
                for p in params {
                    let n = s(&p, "name").to_ascii_lowercase();
                    if s(&p, "in") == "query" && ["password", "passwd", "secret", "token", "api_key", "apikey", "access_token", "client_secret"].iter().any(|k| n == *k || n.ends_with(&format!("_{k}"))) {
                        secret_query.push(format!("{} {path} ({})", m.to_uppercase(), s(&p, "name")));
                    }
                }
            }
        }
    }
    if !open_writes.is_empty() && schemes.is_some_and(|m| !m.is_empty()) {
        let n = open_writes.len();
        let sample = open_writes.iter().take(5).cloned().collect::<Vec<_>>().join(", ");
        out.push(format!("{n} endpoint(s) that change data have no authentication: {sample}{}", if n > 5 { ", …" } else { "" }));
    }
    if !secret_query.is_empty() {
        out.push(format!("Secrets in URL query parameters end up in logs and browser history: {}", secret_query.iter().take(5).cloned().collect::<Vec<_>>().join(", ")));
    }
    // 3. scheme details
    for (name, sch) in schemes.into_iter().flatten() {
        let sch = deref(spec, sch, 0);
        let t = s(&sch, "type");
        if t == "apiKey" && s(&sch, "in") == "query" {
            out.push(format!("Security scheme \"{name}\" sends the API key in the URL query, where it leaks into logs. Prefer a header."));
        }
        if (t == "basic" || (t == "http" && s(&sch, "scheme").eq_ignore_ascii_case("basic"))) && servers.iter().any(|u| u.starts_with("http://") && !local(u)) {
            out.push(format!("Security scheme \"{name}\" uses Basic auth over plain HTTP: the password is readable on the network."));
        }
        if t == "oauth2" && (sch.pointer("/flows/implicit").is_some() || s(&sch, "flow") == "implicit") {
            out.push(format!("Security scheme \"{name}\" uses the OAuth 2 implicit flow, which is deprecated. Use authorization code with PKCE."));
        }
        if t == "oauth2" && (sch.pointer("/flows/password").is_some() || s(&sch, "flow") == "password") {
            out.push(format!("Security scheme \"{name}\" uses the OAuth 2 password grant, which is deprecated."));
        }
    }
    if swagger2 {
        out.push("This is Swagger 2.0, an outdated format. Consider OpenAPI 3.".into());
    }
    out
}
