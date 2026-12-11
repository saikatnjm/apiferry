//! Hoppscotch collection and environment exports.
use super::*;
use serde_json::Value;

fn looks_like_collection(v: &Value) -> bool {
    v.get("folders").is_some_and(|f| f.is_array()) && v.get("requests").is_some_and(|r| r.is_array())
}

pub fn is_collections(v: &Value) -> bool {
    match v {
        Value::Array(a) => !a.is_empty() && a.iter().all(looks_like_collection),
        other => looks_like_collection(other),
    }
}

pub fn is_environments(v: &Value) -> bool {
    let is_env = |e: &Value| e.get("name").is_some() && e.get("variables").is_some_and(|x| x.is_array());
    match v {
        Value::Array(a) => !a.is_empty() && a.iter().all(is_env),
        other => is_env(other),
    }
}

/// Old Hoppscotch used `<<var>>`; convert to `{{var}}`.
fn vars(s: &str) -> String {
    if !s.contains("<<") {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(start) = rest.find("<<") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        match after.find(">>") {
            Some(end) if !after[..end].contains(char::is_whitespace) => {
                out.push_str("{{");
                out.push_str(&after[..end]);
                out.push_str("}}");
                rest = &after[end + 2..];
            }
            _ => {
                out.push_str("<<");
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

fn kvs(list: &[Value]) -> Vec<KV> {
    list.iter()
        .map(|x| KV {
            key: vars(&s(x, "key")),
            value: vars(&any_str(x.get("value"))),
            enabled: x.get("active").and_then(|a| a.as_bool()).unwrap_or(true),
            description: s(x, "description"),
            secret: x.get("secret").and_then(|v| v.as_bool()).unwrap_or(false),
        })
        .collect()
}

fn auth(a: Option<&Value>) -> Auth {
    let Some(a) = a else { return Auth::Inherit };
    let t = s(a, "authType");
    if t != "inherit" && !a.get("authActive").and_then(|x| x.as_bool()).unwrap_or(true) {
        return Auth::None;
    }
    let g = |k: &str| vars(&s(a, k));
    match t.as_str() {
        "inherit" | "" => Auth::Inherit,
        "none" => Auth::None,
        "bearer" => Auth::Bearer { token: g("token") },
        "basic" => Auth::Basic { username: g("username"), password: g("password") },
        "digest" => Auth::Digest { username: g("username"), password: g("password") },
        "aws-signature" => Auth::AwsV4 { access_key: g("accessKey"), secret_key: g("secretKey"), session_token: g("serviceToken"), region: g("region"), service: g("serviceName") },
        "api-key" => Auth::ApiKey {
            key: g("key"),
            value: g("value"),
            location: if s(a, "addTo").to_ascii_lowercase().contains("query") { ApiKeyIn::Query } else { ApiKeyIn::Header },
        },
        other => Auth::Other { kind: other.into(), raw: a.clone() },
    }
}

fn body(b: Option<&Value>) -> Body {
    let Some(b) = b else { return Body::None };
    let ct = s(b, "contentType");
    match ct.as_str() {
        "" => Body::None,
        "application/x-www-form-urlencoded" => {
            // Hoppscotch stores this as "key: value" lines
            let text = s(b, "body");
            Body::UrlEncoded {
                fields: text
                    .lines()
                    .filter_map(|l| l.split_once(':'))
                    .map(|(k, v)| {
                        let k = k.trim();
                        let (k, enabled) = match k.strip_prefix('#') {
                            Some(k) => (k.trim(), false),
                            None => (k, true),
                        };
                        KV { enabled, ..KV::new(vars(k), vars(v.trim())) }
                    })
                    .collect(),
            }
        }
        "multipart/form-data" => Body::FormData {
            fields: arr(b, "body")
                .iter()
                .map(|f| FormField {
                    key: vars(&s(f, "key")),
                    value: if f.get("isFile").and_then(|x| x.as_bool()).unwrap_or(false) { String::new() } else { vars(&any_str(f.get("value"))) },
                    enabled: f.get("active").and_then(|x| x.as_bool()).unwrap_or(true),
                    kind: if f.get("isFile").and_then(|x| x.as_bool()).unwrap_or(false) { "file".into() } else { "text".into() },
                    data: String::new(),
                })
                .collect(),
        },
        _ => Body::Raw { text: vars(&any_str(b.get("body"))), lang: raw_lang_from_content_type(&ct) },
    }
}

fn request(r: &Value) -> ImportedItem {
    let url = vars(&s(r, "endpoint"));
    let mut params = kvs(arr(r, "params"));
    let mut full = url.clone();
    let enabled: Vec<String> = params.iter().filter(|p| p.enabled && !p.key.is_empty()).map(|p| format!("{}={}", p.key, p.value)).collect();
    if !enabled.is_empty() {
        let sep = if url.contains('?') { '&' } else { '?' };
        full = format!("{url}{sep}{}", enabled.join("&"));
    }
    params = crate::resolve::params_from_url(&full, &params);
    ImportedItem {
        name: s(r, "name"),
        data: ItemData::Request(RequestData {
            method: { let m = s(r, "method").to_uppercase(); if m.is_empty() { "GET".into() } else { m } },
            url: full,
            params,
            headers: kvs(arr(r, "headers")),
            auth: auth(r.get("auth")),
            body: body(r.get("body")),
            description: String::new(),
            pre_request_script: s(r, "preRequestScript"),
            test_script: s(r, "testScript"),
            captures: vec![],
            examples: vec![],
            settings: ReqSettings::default(),
        }),
        children: vec![],
    }
}

fn folder(f: &Value) -> ImportedItem {
    let mut children: Vec<ImportedItem> = arr(f, "folders").iter().map(folder).collect();
    children.extend(arr(f, "requests").iter().map(request));
    ImportedItem {
        name: s(f, "name"),
        data: ItemData::Folder(FolderData { auth: auth(f.get("auth")), description: String::new(), ..Default::default() }),
        children,
    }
}

fn collection(c: &Value) -> ImportedCollection {
    let f = folder(c);
    ImportedCollection {
        name: f.name,
        description: String::new(),
        auth: match auth(c.get("auth")) {
            Auth::Inherit => Auth::None,
            a => a,
        },
        variables: arr(c, "variables")
            .iter()
            .map(|v| KV::new(s(v, "key"), vars(&any_str(v.get("currentValue").filter(|x| x.as_str() != Some("")).or(v.get("initialValue")).or(v.get("value"))))))
            .collect(),
        items: f.children,
        ..Default::default()
    }
}

pub fn import(v: &Value) -> Result<ImportResult, String> {
    let list: Vec<&Value> = match v {
        Value::Array(a) => a.iter().collect(),
        other => vec![other],
    };
    Ok(ImportResult { format: "Hoppscotch", collections: list.into_iter().map(collection).collect(), environments: vec![], warnings: vec![] })
}

pub fn import_envs(v: &Value) -> Result<ImportResult, String> {
    let list: Vec<&Value> = match v {
        Value::Array(a) => a.iter().collect(),
        other => vec![other],
    };
    Ok(ImportResult {
        format: "Hoppscotch environments",
        collections: vec![],
        environments: list
            .into_iter()
            .map(|e| ImportedEnvironment {
                name: s(e, "name"),
                variables: arr(e, "variables")
                    .iter()
                    .map(|x| KV::new(s(x, "key"), vars(&any_str(x.get("currentValue").filter(|y| y.as_str() != Some("")).or(x.get("initialValue")).or(x.get("value"))))))
                    .collect(),
            })
            .collect(),
        warnings: vec![],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn imports_hoppscotch() {
        let j = r#"[{"v":2,"name":"Hop","folders":[{"v":2,"name":"F","folders":[],"requests":[{"v":"1","name":"r1","method":"get","endpoint":"<<base>>/a","params":[],"headers":[{"key":"X","value":"1","active":true}],"auth":{"authType":"inherit","authActive":true},"body":{"contentType":null,"body":null}}]}],"requests":[]}]"#;
        let r = import_any(j).unwrap();
        let f = &r.collections[0].items[0];
        let ItemData::Request(req) = &f.children[0].data else { panic!() };
        assert_eq!(req.url, "{{base}}/a");
        assert_eq!(req.method, "GET");
    }
}
