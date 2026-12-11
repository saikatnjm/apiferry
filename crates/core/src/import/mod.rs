//! Importers: Postman (v2.0 / v2.1 collections and environments), Insomnia (v4 JSON export),
//! Hoppscotch (collections and environments). Apidog and most other tools can export
//! Postman v2.1, so that path covers them too.
use crate::model::*;
use serde_json::Value;

pub mod curl;
mod har;
mod hoppscotch;
mod insomnia;
pub mod openapi;
pub mod postman;
#[cfg(feature = "engine")]
pub mod remote;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ImportedItem {
    pub name: String,
    pub data: ItemData,
    pub children: Vec<ImportedItem>,
}

impl Default for ItemData {
    fn default() -> Self {
        ItemData::Request(RequestData::default())
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ImportedCollection {
    pub name: String,
    pub description: String,
    pub auth: Auth,
    pub variables: Vec<KV>,
    pub items: Vec<ImportedItem>,
    /// Collection-level scripts (Postman's collection "event"s).
    pub pre_request_script: String,
    pub test_script: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ImportedEnvironment {
    pub name: String,
    pub variables: Vec<KV>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ImportResult {
    pub format: &'static str,
    pub collections: Vec<ImportedCollection>,
    pub environments: Vec<ImportedEnvironment>,
    /// Security / quality findings about the imported API (OpenAPI specs).
    pub warnings: Vec<String>,
}

impl ImportedCollection {
    pub fn request_count(&self) -> usize {
        fn count(items: &[ImportedItem]) -> usize {
            items.iter().map(|i| if i.data.is_folder() { count(&i.children) } else { 1 }).sum()
        }
        count(&self.items)
    }
}

/// Detect the format and import. Accepts a single export file's text (JSON, or YAML when
/// the `yaml` feature is on).
pub fn import_any(text: &str) -> Result<ImportResult, String> {
    import_text(text, None)
}

/// Parse export text into a JSON value: JSON first, then YAML (OpenAPI specs are often YAML).
pub fn parse_text(text: &str) -> Result<Value, String> {
    let text = text.trim_start_matches('\u{feff}').trim();
    if text.is_empty() {
        return Err("The file is empty.".into());
    }
    match serde_json::from_str::<Value>(text) {
        Ok(v) => Ok(v),
        Err(e) => {
            if text.starts_with('{') || text.starts_with('[') {
                return Err(format!("Not valid JSON: {e}"));
            }
            #[cfg(feature = "yaml")]
            {
                if let Ok(v) = serde_norway::from_str::<Value>(text) {
                    if v.is_object() {
                        return Ok(v);
                    }
                }
            }
            if cfg!(feature = "yaml") {
                Err("Not valid JSON or YAML.".into())
            } else {
                Err(format!("Not valid JSON: {e}"))
            }
        }
    }
}

/// Like [`import_any`], with the URL the text came from (resolves relative OpenAPI servers).
pub fn import_text(text: &str, source_url: Option<&str>) -> Result<ImportResult, String> {
    if curl::looks_like_curl(text) {
        return curl::import(text);
    }
    import_value(parse_text(text)?, source_url)
}

pub fn import_value(v: Value, source_url: Option<&str>) -> Result<ImportResult, String> {
    // Postman API responses wrap the object: {"collection": {...}} / {"environment": {...}}
    let v = match (v.get("collection"), v.get("environment")) {
        (Some(c), _) if postman::is_collection(c) => c.clone(),
        (_, Some(e)) if postman::is_environment(e) => e.clone(),
        _ => v,
    };
    if postman::is_v1(&v) {
        return Err("This is a Postman v1 collection. In Postman, export it again as \"Collection v2.1\" and import that file.".into());
    }
    if postman::is_collection(&v) {
        return Ok(ImportResult { format: "Postman collection", collections: vec![postman::import_collection(&v)?], environments: vec![], warnings: vec![] });
    }
    if postman::is_environment(&v) {
        return Ok(ImportResult { format: "Postman environment", collections: vec![], environments: vec![postman::import_environment(&v)], warnings: vec![] });
    }
    if postman::is_dump(&v) {
        return postman::import_dump(&v);
    }
    if openapi::is_spec(&v) {
        return openapi::import(&v, source_url);
    }
    if insomnia::is_v5(&v) {
        return insomnia::import_v5(&v);
    }
    if har::is_har(&v) {
        return har::import(&v);
    }
    if insomnia::is_export(&v) {
        return insomnia::import(&v);
    }
    if hoppscotch::is_collections(&v) {
        return hoppscotch::import(&v);
    }
    if hoppscotch::is_environments(&v) {
        return hoppscotch::import_envs(&v);
    }
    Err("Unknown format. Supported: Postman collection / environment (v2.0, v2.1), Postman data dump, Insomnia v4 JSON / v5 YAML, Hoppscotch collections / environments, OpenAPI 3 / Swagger 2 (JSON or YAML), HAR, cURL.".into())
}

// ---- helpers shared by importers ----

/// Pretty-print JSON text, or return it unchanged.
pub(crate) fn pretty(text: &str) -> String {
    serde_json::from_str::<Value>(text).ok().and_then(|v| serde_json::to_string_pretty(&v).ok()).unwrap_or_else(|| text.to_string())
}

pub(crate) fn s(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(x)) => x.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

pub(crate) fn any_str(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(x)) => x.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

pub(crate) fn arr<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key).and_then(|x| x.as_array()).map(|a| a.as_slice()).unwrap_or(&[])
}

pub(crate) fn raw_lang_from_content_type(ct: &str) -> String {
    let ct = ct.to_ascii_lowercase();
    if ct.contains("json") {
        "json"
    } else if ct.contains("xml") {
        "xml"
    } else if ct.contains("html") {
        "html"
    } else if ct.contains("javascript") {
        "javascript"
    } else {
        "text"
    }
    .into()
}

/// `:name` path variables and other non-{{ }} syntaxes are left untouched.
/// Insomnia uses `{{ _.name }}`: convert to `{{name}}`.
pub(crate) fn normalize_vars(s: &str) -> String {
    if !s.contains("_.") {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        match after.find("}}") {
            Some(end) => {
                let inner = after[..end].trim();
                let inner = inner.strip_prefix("_.").unwrap_or(inner);
                out.push_str("{{");
                out.push_str(inner);
                out.push_str("}}");
                rest = &after[end + 2..];
            }
            None => {
                out.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}
