//! No-code captures: copy values from a response into variables after each send.
use crate::model::{Capture, SendResponse};
use serde_json::Value;

/// Evaluate `from` against a response. Forms: `status`, `body`, `header.<Name>`,
/// `body.a.b[0].c`, `$.a.b`, or a bare path `a.b` (body JSON).
pub fn extract(resp: &SendResponse, from: &str) -> Option<String> {
    let from = from.trim();
    if from.eq_ignore_ascii_case("status") {
        return Some(resp.status.to_string());
    }
    if let Some(h) = from.strip_prefix("header.").or_else(|| from.strip_prefix("headers.")) {
        return resp.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(h)).map(|(_, v)| v.clone());
    }
    if resp.body_is_base64 {
        return None;
    }
    if from == "body" || from == "$" {
        return Some(resp.body.clone());
    }
    let path = from.strip_prefix("body.").or_else(|| from.strip_prefix("$.")).or_else(|| from.strip_prefix("body")).unwrap_or(from);
    let v: Value = serde_json::from_str(&resp.body).ok()?;
    let found = walk(&v, path)?;
    Some(match found {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    })
}

/// `a.b[0].c` / `items[2]` / `["odd.key"].x`
pub fn walk<'a>(mut v: &'a Value, path: &str) -> Option<&'a Value> {
    let b = path.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'.' => i += 1,
            b'[' => {
                let end = path[i..].find(']')? + i;
                let inner = path[i + 1..end].trim();
                v = if let Ok(n) = inner.parse::<usize>() {
                    v.get(n)?
                } else {
                    v.get(inner.trim_matches(|c| c == '"' || c == '\''))?
                };
                i = end + 1;
            }
            _ => {
                let end = path[i..].find(['.', '[']).map(|e| e + i).unwrap_or(b.len());
                v = v.get(&path[i..end])?;
                i = end;
            }
        }
    }
    Some(v)
}

/// Path of a JSON key for display / capture: `a.b[0]["odd.key"]`.
pub fn push_key(path: &str, key: &str) -> String {
    if !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '$') {
        if path.is_empty() { key.to_string() } else { format!("{path}.{key}") }
    } else {
        format!("{path}[{}]", serde_json::to_string(key).unwrap_or_default())
    }
}

/// Turn common Postman post-response scripts into captures, so imported collections keep
/// setting their tokens without running code:
///   pm.environment.set("token", pm.response.json().data.token);
///   var jsonData = pm.response.json(); pm.collectionVariables.set("id", jsonData.id);
///   pm.environment.set("auth", pm.response.headers.get("Authorization"));
pub fn from_script(script: &str) -> Vec<Capture> {
    let mut json_vars: Vec<String> = vec![];
    for line in script.lines() {
        // var/let/const X = pm.response.json() / JSON.parse(responseBody)
        let l = line.trim();
        for kw in ["var ", "let ", "const "] {
            if let Some(rest) = l.strip_prefix(kw) {
                if let Some((name, rhs)) = rest.split_once('=') {
                    let rhs = rhs.trim().trim_end_matches(';');
                    if rhs == "pm.response.json()" || rhs.starts_with("JSON.parse(responseBody)") {
                        json_vars.push(name.trim().to_string());
                    }
                }
            }
        }
    }
    let mut out = vec![];
    for stmt in script.split([';', '\n']) {
        let st = stmt.trim();
        let Some(pos) = ["pm.environment.set(", "pm.collectionVariables.set(", "pm.globals.set(", "pm.variables.set(", "postman.setEnvironmentVariable(", "postman.setGlobalVariable("]
            .iter()
            .find_map(|p| st.find(p).map(|i| i + p.len()))
        else {
            continue;
        };
        let args = &st[pos..];
        let Some(args) = args.rfind(')').map(|e| &args[..e]) else { continue };
        let Some((name, expr)) = args.split_once(',') else { continue };
        let var = name.trim().trim_matches(|c| c == '"' || c == '\'' || c == '`').to_string();
        if var.is_empty() || !var.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.') {
            continue;
        }
        let expr = expr.trim();
        let from = if let Some(p) = expr.strip_prefix("pm.response.json()") {
            Some(format!("body{p}"))
        } else if let Some(h) = expr.strip_prefix("pm.response.headers.get(") {
            Some(format!("header.{}", h.trim_end_matches(')').trim_matches(|c| c == '"' || c == '\'')))
        } else if expr == "pm.response.code" {
            Some("status".to_string())
        } else {
            json_vars.iter().find_map(|j| expr.strip_prefix(j.as_str()).filter(|p| p.is_empty() || p.starts_with('.') || p.starts_with('[')).map(|p| format!("body{p}")))
        };
        if let Some(from) = from {
            if from.chars().all(|c| !c.is_whitespace() && c != '(' && c != '+') {
                out.push(Capture { var, from, enabled: true });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resp(body: &str) -> SendResponse {
        SendResponse { status: 200, headers: vec![("X-Token".into(), "h1".into())], body: body.into(), ..Default::default() }
    }

    #[test]
    fn extracts() {
        let r = resp(r#"{"data":{"token":"abc","items":[{"id":7}]},"odd.key":{"x":true}}"#);
        assert_eq!(extract(&r, "body.data.token").as_deref(), Some("abc"));
        assert_eq!(extract(&r, "$.data.items[0].id").as_deref(), Some("7"));
        assert_eq!(extract(&r, "data.token").as_deref(), Some("abc"));
        assert_eq!(extract(&r, "body[\"odd.key\"].x").as_deref(), Some("true"));
        assert_eq!(extract(&r, "header.x-token").as_deref(), Some("h1"));
        assert_eq!(extract(&r, "status").as_deref(), Some("200"));
        assert_eq!(extract(&r, "body.nope"), None);
        assert_eq!(push_key("data", "odd.key"), "data[\"odd.key\"]");
    }

    #[test]
    fn converts_postman_scripts() {
        let s = "var jsonData = pm.response.json();\npm.environment.set(\"token\", jsonData.data.token);\npm.collectionVariables.set('id', pm.response.json().items[0].id);\npm.test('ok', function () {});";
        let c = from_script(s);
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].var, "token");
        assert_eq!(c[0].from, "body.data.token");
        assert_eq!(c[1].from, "body.items[0].id");
    }
}
