//! OpenAPI 3.x and Swagger 2.0 (JSON or YAML) → collection.
//! Requests are grouped into folders by their first tag; `{param}` path segments become
//! `{{param}}` collection variables; JSON bodies get an example generated from the schema.
use super::*;
use serde_json::{json, Value};

pub fn is_spec(v: &Value) -> bool {
    v.get("openapi").is_some_and(|x| x.is_string()) || v.get("swagger").is_some()
}

const METHODS: [&str; 8] = ["get", "post", "put", "patch", "delete", "head", "options", "trace"];

/// `source_url` (when imported from a link) resolves relative server URLs like "/api".
pub fn import(spec: &Value, source_url: Option<&str>) -> Result<ImportResult, String> {
    let title = spec.pointer("/info/title").and_then(|t| t.as_str()).unwrap_or("Imported API").to_string();
    let description = spec.pointer("/info/description").and_then(|t| t.as_str()).unwrap_or("").to_string();
    let swagger2 = spec.get("swagger").is_some();

    let base_url = if swagger2 {
        let scheme = spec.pointer("/schemes/0").and_then(|s| s.as_str()).unwrap_or("https");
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

    let mut variables = vec![KV::new("baseUrl", base_url)];
    let (auth, mut auth_vars) = security(spec, swagger2);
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
            let mut params: Vec<Value> = shared_params.clone();
            params.extend(arr(op, "parameters").iter().cloned());
            let params: Vec<Value> = params.iter().map(|p| deref(spec, p, 0)).collect();

            let mut url_path = String::new();
            for seg in path.split('/') {
                if seg.is_empty() {
                    continue;
                }
                url_path.push('/');
                url_path.push_str(&seg.replace('{', "{{").replace('}', "}}"));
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
                    "header" => headers.push(KV { description: s(p, "description"), ..KV::new(&name, example) }),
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

    Ok(ImportResult {
        format: if swagger2 { "Swagger 2.0" } else { "OpenAPI 3" },
        collections: vec![ImportedCollection { name: title, description, auth, variables, items }],
        environments: vec![],
    })
}

fn origin(url: Option<&str>) -> Option<String> {
    let url = url?;
    let (scheme, rest) = url.split_once("://")?;
    let host = rest.split('/').next()?;
    Some(format!("{scheme}://{host}"))
}

fn security(spec: &Value, swagger2: bool) -> (Auth, Vec<KV>) {
    let schemes = if swagger2 { spec.get("securityDefinitions") } else { spec.pointer("/components/securitySchemes") };
    let Some(schemes) = schemes.and_then(|s| s.as_object()) else { return (Auth::None, vec![]) };
    // prefer the first scheme used by global security, else the first defined
    let used = spec.pointer("/security/0").and_then(|s| s.as_object()).and_then(|o| o.keys().next().cloned());
    let name = used.or_else(|| schemes.keys().next().cloned());
    let Some(sch) = name.and_then(|n| schemes.get(&n)) else { return (Auth::None, vec![]) };
    let t = s(sch, "type");
    let scheme = s(sch, "scheme").to_lowercase();
    match (t.as_str(), scheme.as_str()) {
        ("http", "bearer") | ("oauth2", _) | ("openIdConnect", _) => {
            (Auth::Bearer { token: "{{bearerToken}}".into() }, vec![KV::new("bearerToken", "")])
        }
        ("http", "basic") | ("basic", _) => (
            Auth::Basic { username: "{{username}}".into(), password: "{{password}}".into() },
            vec![KV::new("username", ""), KV::new("password", "")],
        ),
        ("apiKey", _) => (
            Auth::ApiKey {
                key: s(sch, "name"),
                value: "{{apiKey}}".into(),
                location: if s(sch, "in") == "query" { ApiKeyIn::Query } else { ApiKeyIn::Header },
            },
            vec![KV::new("apiKey", "")],
        ),
        _ => (Auth::None, vec![]),
    }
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
            return Body::FormData { fields: fields.into_iter().map(|(k, v)| FormField { key: k, value: v, enabled: true, kind: "text".into() }).collect() };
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

/// Build an example value from a JSON schema (depth-limited to survive recursive schemas).
pub fn example_for(spec: &Value, schema: &Value, depth: u8) -> Value {
    let mut budget = 2000u32;
    example_inner(spec, schema, depth, &mut budget)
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
            for part in list {
                if let Value::Object(o) = example_inner(spec, part, depth + 1, budget) {
                    merged.extend(o);
                }
            }
            return Value::Object(merged);
        }
    }
    for key in ["oneOf", "anyOf"] {
        if let Some(first) = schema.get(key).and_then(|l| l.get(0)) {
            return example_inner(spec, first, depth + 1, budget);
        }
    }
    let t = schema.get("type").and_then(|t| t.as_str()).unwrap_or(if schema.get("properties").is_some() { "object" } else { "" });
    match t {
        "object" => {
            let mut o = serde_json::Map::new();
            if let Some(props) = schema.get("properties").and_then(|p| p.as_object()) {
                for (k, v) in props {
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
}
