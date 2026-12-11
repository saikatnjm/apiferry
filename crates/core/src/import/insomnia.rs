//! Insomnia v4 JSON export (`__export_format: 4`).
use super::*;
use crate::resolve::parse_query;
use serde_json::Value;

pub fn is_export(v: &Value) -> bool {
    v.get("_type").and_then(|t| t.as_str()) == Some("export") || v.get("__export_format").is_some()
}

fn kvs(list: &[Value]) -> Vec<KV> {
    list.iter()
        .map(|x| KV {
            key: normalize_vars(&s(x, "name")),
            value: normalize_vars(&any_str(x.get("value"))),
            enabled: !x.get("disabled").and_then(|d| d.as_bool()).unwrap_or(false),
            description: s(x, "description"),
            secret: false,
        })
        .collect()
}

fn auth(a: Option<&Value>) -> Auth {
    let Some(a) = a.filter(|a| a.as_object().is_some_and(|o| !o.is_empty())) else { return Auth::Inherit };
    if a.get("disabled").and_then(|d| d.as_bool()).unwrap_or(false) {
        return Auth::None;
    }
    let g = |k: &str| normalize_vars(&s(a, k));
    match s(a, "type").as_str() {
        "bearer" => Auth::Bearer { token: g("token") },
        "basic" => Auth::Basic { username: g("username"), password: g("password") },
        "apikey" => Auth::ApiKey {
            key: g("key"),
            value: g("value"),
            location: if s(a, "addTo") == "queryParams" { ApiKeyIn::Query } else { ApiKeyIn::Header },
        },
        "digest" => Auth::Digest { username: g("username"), password: g("password") },
        "iam" => Auth::AwsV4 { access_key: g("accessKeyId"), secret_key: g("secretAccessKey"), session_token: g("sessionToken"), region: g("region"), service: g("service") },
        "none" => Auth::None,
        "" => Auth::Inherit,
        other => Auth::Other { kind: other.into(), raw: a.clone() },
    }
}

fn body(b: Option<&Value>) -> Body {
    let Some(b) = b else { return Body::None };
    let mime = s(b, "mimeType");
    match mime.as_str() {
        "" if s(b, "text").is_empty() => Body::None,
        "application/x-www-form-urlencoded" => Body::UrlEncoded { fields: kvs(arr(b, "params")) },
        "multipart/form-data" => Body::FormData {
            fields: arr(b, "params")
                .iter()
                .map(|p| FormField {
                    key: normalize_vars(&s(p, "name")),
                    value: if s(p, "type") == "file" { s(p, "fileName") } else { normalize_vars(&s(p, "value")) },
                    enabled: !p.get("disabled").and_then(|d| d.as_bool()).unwrap_or(false),
                    kind: if s(p, "type") == "file" { "file".into() } else { "text".into() },
                    data: String::new(),
                })
                .collect(),
        },
        "application/graphql" => {
            let parsed: Value = serde_json::from_str(&s(b, "text")).unwrap_or(Value::Null);
            Body::GraphQl {
                query: normalize_vars(&s(&parsed, "query")),
                variables: parsed.get("variables").map(|v| serde_json::to_string_pretty(v).unwrap_or_default()).unwrap_or_default(),
            }
        }
        _ => Body::Raw { text: normalize_vars(&s(b, "text")), lang: raw_lang_from_content_type(&mime) },
    }
}

fn env_vars(data: Option<&Value>) -> Vec<KV> {
    match data {
        Some(Value::Object(o)) => o
            .iter()
            .map(|(k, v)| KV::new(k.clone(), match v {
                Value::String(s) => normalize_vars(s),
                other => other.to_string(),
            }))
            .collect(),
        _ => vec![],
    }
}

pub fn import(v: &Value) -> Result<ImportResult, String> {
    let res = arr(v, "resources");
    let kind = |r: &Value| s(r, "_type");
    let mut out = ImportResult { format: "Insomnia v4", ..Default::default() };

    fn children(parent: &str, res: &[Value], depth: u32) -> Vec<ImportedItem> {
        if depth > 64 {
            return vec![];
        }
        let mut kids: Vec<&Value> = res.iter().filter(|r| s(r, "parentId") == parent).collect();
        kids.sort_by(|a, b| {
            let sa = a.get("metaSortKey").and_then(|x| x.as_f64()).unwrap_or(0.0);
            let sb = b.get("metaSortKey").and_then(|x| x.as_f64()).unwrap_or(0.0);
            sa.partial_cmp(&sb).unwrap_or(std::cmp::Ordering::Equal)
        });
        kids.into_iter()
            .filter_map(|r| match s(r, "_type").as_str() {
                "request_group" => Some(ImportedItem {
                    name: s(r, "name"),
                    data: ItemData::Folder(FolderData { auth: auth(r.get("authentication")), description: s(r, "description"), ..Default::default() }),
                    children: children(&s(r, "_id"), res, depth + 1),
                }),
                "request" => {
                    let url = normalize_vars(&s(r, "url"));
                    let mut params = kvs(arr(r, "parameters"));
                    let mut full = url.clone();
                    if !params.is_empty() {
                        let q: Vec<String> = params.iter().filter(|p| p.enabled).map(|p| format!("{}={}", p.key, p.value)).collect();
                        if !q.is_empty() {
                            full.push(if full.contains('?') { '&' } else { '?' });
                            full.push_str(&q.join("&"));
                        }
                        params = crate::resolve::params_from_url(&full, &params);
                    } else {
                        params = parse_query(&url);
                    }
                    Some(ImportedItem {
                        name: s(r, "name"),
                        data: ItemData::Request(RequestData {
                            method: { let m = s(r, "method").to_uppercase(); if m.is_empty() { "GET".into() } else { m } },
                            url: full,
                            params,
                            headers: kvs(arr(r, "headers")),
                            auth: auth(r.get("authentication")),
                            body: body(r.get("body")),
                            description: s(r, "description"),
                            pre_request_script: s(r, "preRequestScript"),
                            test_script: s(r, "afterResponseScript"),
                            captures: vec![],
                            examples: vec![],
                            settings: ReqSettings::default(),
                        }),
                        children: vec![],
                    })
                }
                _ => None,
            })
            .collect()
    }

    for ws in res.iter().filter(|r| kind(r) == "workspace") {
        let ws_id = s(ws, "_id");
        // base environment (child of workspace) becomes collection variables
        let base_env = res.iter().find(|r| kind(r) == "environment" && s(r, "parentId") == ws_id);
        let variables = env_vars(base_env.and_then(|e| e.get("data")));
        if let Some(base) = base_env {
            let base_id = s(base, "_id");
            for e in res.iter().filter(|r| kind(r) == "environment" && s(r, "parentId") == base_id) {
                out.environments.push(ImportedEnvironment { name: s(e, "name"), variables: env_vars(e.get("data")) });
            }
        }
        out.collections.push(ImportedCollection {
            name: s(ws, "name"),
            description: s(ws, "description"),
            auth: Auth::None,
            variables,
            items: children(&ws_id, res, 0),
            ..Default::default()
        });
    }
    if out.collections.is_empty() && out.environments.is_empty() {
        return Err("No workspaces found in this Insomnia export.".into());
    }
    Ok(out)
}

// ---------- Insomnia v5 (YAML: `type: collection.insomnia.rest/5.0`) ----------

pub fn is_v5(v: &Value) -> bool {
    v.get("type").and_then(|t| t.as_str()).is_some_and(|t| t.starts_with("collection.insomnia.rest/5") || t.starts_with("environment.insomnia.rest/5"))
}

fn v5_items(list: &[Value], depth: u32) -> Vec<ImportedItem> {
    if depth > 64 {
        return vec![];
    }
    let mut list: Vec<&Value> = list.iter().collect();
    list.sort_by(|a, b| {
        let k = |x: &Value| x.pointer("/meta/sortKey").and_then(|k| k.as_f64()).unwrap_or(0.0);
        k(a).total_cmp(&k(b))
    });
    list.into_iter()
        .map(|r| {
            if r.get("children").is_some() || r.get("url").is_none() && r.get("method").is_none() {
                ImportedItem {
                    name: name_or(r, "Folder"),
                    data: ItemData::Folder(FolderData { auth: auth(r.get("authentication")), description: s(r, "description"), ..Default::default() }),
                    children: v5_items(arr(r, "children"), depth + 1),
                }
            } else {
                let url = normalize_vars(&s(r, "url"));
                let params = kvs(arr(r, "parameters"));
                let mut full = url.clone();
                let q: Vec<String> = params.iter().filter(|p| p.enabled).map(|p| format!("{}={}", p.key, p.value)).collect();
                if !q.is_empty() {
                    full.push(if full.contains('?') { '&' } else { '?' });
                    full.push_str(&q.join("&"));
                }
                ImportedItem {
                    name: name_or(r, "Request"),
                    data: ItemData::Request(RequestData {
                        method: { let m = s(r, "method").to_uppercase(); if m.is_empty() { "GET".into() } else { m } },
                        params: crate::resolve::params_from_url(&full, &params),
                        url: full,
                        headers: kvs(arr(r, "headers")),
                        auth: auth(r.get("authentication")),
                        body: body(r.get("body")),
                        description: s(r, "description"),
                        pre_request_script: r.pointer("/scripts/preRequest").and_then(|x| x.as_str()).unwrap_or("").into(),
                        test_script: r.pointer("/scripts/afterResponse").and_then(|x| x.as_str()).unwrap_or("").into(),
                        captures: vec![],
                        examples: vec![],
                        settings: ReqSettings::default(),
                    }),
                    children: vec![],
                }
            }
        })
        .collect()
}

fn name_or(v: &Value, d: &str) -> String {
    let n = s(v, "name");
    if n.trim().is_empty() { d.into() } else { n }
}

pub fn import_v5(v: &Value) -> Result<ImportResult, String> {
    let mut out = ImportResult { format: "Insomnia v5", ..Default::default() };
    let envs = v.get("environments");
    let variables = env_vars(envs.and_then(|e| e.get("data")));
    for e in envs.map(|e| arr(e, "subEnvironments")).unwrap_or(&[]) {
        out.environments.push(ImportedEnvironment { name: name_or(e, "Environment"), variables: env_vars(e.get("data")) });
    }
    if v.get("collection").is_some() {
        out.collections.push(ImportedCollection {
            name: name_or(v, "Insomnia collection"),
            description: s(v, "description"),
            auth: Auth::None,
            variables,
            items: v5_items(arr(v, "collection"), 0),
            ..Default::default()
        });
    } else if !variables.is_empty() {
        out.environments.insert(0, ImportedEnvironment { name: name_or(v, "Base environment"), variables });
    }
    if out.collections.is_empty() && out.environments.is_empty() {
        return Err("Nothing to import in this Insomnia v5 file.".into());
    }
    Ok(out)
}
