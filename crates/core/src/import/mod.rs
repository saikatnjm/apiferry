//! Importers: Postman (v2.0 / v2.1 collections and environments), Insomnia (v4 JSON export),
//! Hoppscotch (collections and environments). Apidog and most other tools can export
//! Postman v2.1, so that path covers them too.
use crate::model::*;
use serde_json::Value;

mod hoppscotch;
mod insomnia;
pub mod openapi;
pub mod postman;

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
}

impl ImportedCollection {
    pub fn request_count(&self) -> usize {
        fn count(items: &[ImportedItem]) -> usize {
            items.iter().map(|i| if i.data.is_folder() { count(&i.children) } else { 1 }).sum()
        }
        count(&self.items)
    }
}

/// Detect the format and import. Accepts a single export file's text.
pub fn import_any(text: &str) -> Result<ImportResult, String> {
    let text = text.trim_start_matches('\u{feff}').trim();
    if text.is_empty() {
        return Err("The file is empty.".into());
    }
    let v: Value = serde_json::from_str(text).map_err(|e| {
        if text.starts_with("type:") || text.contains("collection.insomnia.rest/5") {
            "This looks like an Insomnia v5 YAML export. In Insomnia choose Export → \"Insomnia v4 (JSON)\" or \"HAR\", then import that.".to_string()
        } else {
            format!("Not valid JSON: {e}")
        }
    })?;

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
        return Ok(ImportResult { format: "Postman collection", collections: vec![postman::import_collection(&v)?], environments: vec![] });
    }
    if postman::is_environment(&v) {
        return Ok(ImportResult { format: "Postman environment", collections: vec![], environments: vec![postman::import_environment(&v)] });
    }
    if postman::is_dump(&v) {
        return postman::import_dump(&v);
    }
    if openapi::is_spec(&v) {
        return openapi::import(&v, None);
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
    Err("Unknown format. Supported: Postman collection / environment (v2.0, v2.1), Postman data dump, Insomnia v4 JSON, Hoppscotch collections / environments, OpenAPI 3 / Swagger 2 (JSON).".into())
}

// ---- helpers shared by importers ----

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
