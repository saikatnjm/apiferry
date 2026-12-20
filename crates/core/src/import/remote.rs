//! Import from a link: a raw spec / export URL, or a Swagger UI / ReDoc / Scalar docs page.
//! For a docs page the spec is discovered from the page (and its Swagger UI initializer or
//! springdoc `swagger-config`), then from the usual spec paths on the same origin.
use super::*;
use crate::model::{SendBody, SendRequest};
use reqwest::Url;

/// Fetch budget: a docs page, its initializer / config, then a handful of common paths.
const MAX_FETCHES: usize = 16;
/// A springdoc config can list many API groups; each becomes a collection.
const MAX_SPECS: usize = 20;

const COMMON_PATHS: [&str; 12] = [
    "openapi.json",
    "openapi.yaml",
    "swagger.json",
    "v3/api-docs",
    "v2/api-docs",
    "swagger/v1/swagger.json",
    "swagger/doc.json",
    "api-docs",
    "api-json",
    "docs/openapi.json",
    "api/openapi.json",
    "api/swagger.json",
];

pub struct RemoteImport {
    pub result: ImportResult,
    /// The spec URLs that were imported.
    pub sources: Vec<String>,
}

struct Fetcher {
    fetched: usize,
    insecure: bool,
}

impl Fetcher {
    async fn get(&mut self, url: &Url) -> Result<String, String> {
        if self.fetched >= MAX_FETCHES {
            return Err("gave up after too many requests".into());
        }
        self.fetched += 1;
        let r = crate::engine::send(SendRequest {
            method: "GET".into(),
            url: url.to_string(),
            headers: vec![
                ("Accept".into(), "application/json, application/yaml, text/yaml, text/html;q=0.8, */*;q=0.5".into()),
                ("User-Agent".into(), "Apiferry".into()),
            ],
            body: SendBody::None,
            insecure: self.insecure,
            timeout_ms: 20_000,
            follow_redirects: true,
            files: vec![],
            sign: None,
            net: Default::default(),
        })
        .await?;
        if !(200..300).contains(&r.status) {
            return Err(format!("{url} answered {} {}", r.status, r.status_text));
        }
        if r.body_is_base64 {
            return Err(format!("{url} is not a text document"));
        }
        Ok(r.body)
    }
}

pub async fn import_url(url: &str, insecure: bool) -> Result<RemoteImport, String> {
    let url = url.trim();
    // "localhost:8080/v3/api-docs" parses with scheme "localhost": add one first.
    let with_scheme = if url.contains("://") { url.to_string() } else if url.starts_with("localhost") || url.starts_with("127.") || url.starts_with("192.168.") || url.starts_with("10.") { format!("http://{url}") } else { format!("https://{url}") };
    let start = Url::parse(&with_scheme).map_err(|e| format!("Invalid link: {e}"))?;
    if !matches!(start.scheme(), "http" | "https") {
        return Err("Only http and https links can be imported.".into());
    }
    let mut f = Fetcher { fetched: 0, insecure };
    let body = f.get(&start).await?;

    // 1. The link itself is an export / spec.
    if let Ok(v) = parse_text(&body) {
        if let Some(specs) = config_spec_urls(&v, &start) {
            return import_specs(&mut f, specs).await;
        }
        // A plain-text page can parse as a YAML map: only stop here if it really imports.
        if let Ok(result) = import_value(v, Some(start.as_str())) {
            return Ok(RemoteImport { result, sources: vec![start.to_string()] });
        }
    }

    // 2. A docs page: look for spec / config links in the page and its initializer scripts.
    let mut candidates: Vec<Url> = vec![];
    let mut scripts: Vec<Url> = vec![];
    candidates.extend(drf_yasg_spec(&body, &start));
    scan_page(&body, &start, &mut candidates, &mut scripts);
    for s in scripts.into_iter().take(3) {
        if let Ok(js) = f.get(&s).await {
            scan_page(&js, &s, &mut candidates, &mut vec![]);
        }
    }
    // 3. Usual spec locations, alternating next-to-the-page and origin-root guesses so
    //    the most common ones are tried within the fetch budget.
    let bases: Vec<Url> = [start.join("./").ok(), start.join("/").ok()].into_iter().flatten().collect();
    for p in COMMON_PATHS {
        for base in bases.iter().rev() {
            if let Ok(u) = base.join(p) {
                candidates.push(u);
            }
        }
    }
    // The stock Swagger UI demo spec is a placeholder, not this API: try it last.
    candidates.sort_by_key(|u| u.host_str() == Some("petstore.swagger.io") && start.host_str() != Some("petstore.swagger.io"));
    let mut seen = std::collections::HashSet::new();
    candidates.retain(|u| seen.insert(u.to_string()));

    let mut last_err = String::new();
    for c in candidates {
        if c == start {
            continue;
        }
        let text = match f.get(&c).await {
            Ok(t) => t,
            Err(e) => {
                if f.fetched >= MAX_FETCHES {
                    break;
                }
                last_err = e;
                continue;
            }
        };
        let Ok(v) = parse_text(&text) else { continue };
        if let Some(specs) = config_spec_urls(&v, &c) {
            return import_specs(&mut f, specs).await;
        }
        if let Ok(result) = import_value(v, Some(c.as_str())) {
            return Ok(RemoteImport { result, sources: vec![c.to_string()] });
        }
    }
    let _ = last_err;
    Err("No API spec found at this link. Paste the direct link to the OpenAPI / Swagger JSON or YAML (often /v3/api-docs, /swagger.json or /openapi.json).".into())
}

async fn import_specs(f: &mut Fetcher, specs: Vec<Url>) -> Result<RemoteImport, String> {
    let mut out = RemoteImport { result: ImportResult { format: "OpenAPI", collections: vec![], environments: vec![], warnings: vec![] }, sources: vec![] };
    let mut last_err = String::from("The API docs config lists no specs.");
    for u in specs.into_iter().take(MAX_SPECS) {
        match f.get(&u).await.and_then(|t| import_text(&t, Some(u.as_str()))) {
            Ok(r) => {
                out.result.format = r.format;
                out.result.collections.extend(r.collections);
                out.result.environments.extend(r.environments);
                out.result.warnings.extend(r.warnings);
                out.sources.push(u.to_string());
            }
            Err(e) => last_err = e,
        }
    }
    if out.sources.is_empty() { Err(last_err) } else { Ok(out) }
}

const CONFIG_KEYS: [&str; 21] = [
    "url", "urls", "configUrl", "oauth2RedirectUrl", "validatorUrl", "operationsSorter", "tagsSorter",
    "displayRequestDuration", "docExpansion", "urls.primaryName", "deepLinking", "persistAuthorization",
    "layout", "filter", "defaultModelsExpandDepth", "showExtensions", "showCommonExtensions",
    "tryItOutEnabled", "withCredentials", "queryConfigEnabled", "disableSwaggerDefaultUrl",
];

/// A Swagger UI / springdoc config object: `{"url": ...}` or `{"urls": [{"url": ...}]}`.
fn config_spec_urls(v: &Value, base: &Url) -> Option<Vec<Url>> {
    if openapi::is_spec(v) || !v.is_object() {
        return None;
    }
    let mut out = vec![];
    for u in arr(v, "urls") {
        if let Some(s) = u.get("url").and_then(|s| s.as_str()) {
            out.extend(base.join(s).ok());
        }
    }
    if out.is_empty() {
        let s = v.get("url").and_then(|s| s.as_str())?;
        // Only treat it as a config when it is the whole object's point.
        if v.as_object().is_some_and(|o| o.keys().all(|k| CONFIG_KEYS.contains(&k.as_str()))) {
            out.extend(base.join(s).ok());
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Collect spec-looking links (`url: "..."`, `configUrl`, `spec-url="..."`, `Redoc.init("...")`,
/// `data-url`) and Swagger UI initializer scripts from an HTML or JS document.
fn scan_page(text: &str, base: &Url, candidates: &mut Vec<Url>, scripts: &mut Vec<Url>) {
    let lower = text.to_ascii_lowercase();
    let bytes = text.as_bytes();
    let mut i = 0;
    while let Some(pos) = lower[i..].find("url") {
        let at = i + pos;
        i = at + 3;
        // The identifier the "url" belongs to, e.g. configUrl / spec-url / data-url.
        let mut s = at;
        while s > 0 && (bytes[s - 1].is_ascii_alphanumeric() || bytes[s - 1] == b'-' || bytes[s - 1] == b'_') {
            s -= 1;
        }
        let ident = &lower[s..at + 3];
        if ident.contains("oauth") || ident.contains("redirect") || ident.contains("validator") || ident.contains("logo") || ident.contains("favicon") {
            continue;
        }
        // Skip a closing quote, then expect ':' or '='.
        let mut j = at + 3;
        if j < bytes.len() && (bytes[j] == b'"' || bytes[j] == b'\'') {
            j += 1;
        }
        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        if j >= bytes.len() || !(bytes[j] == b':' || bytes[j] == b'=') {
            continue;
        }
        j += 1;
        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        if let Some(v) = quoted(text, j) {
            push_candidate(v, base, candidates);
        }
    }
    // Redoc.init("spec.json", ...)
    if let Some(p) = lower.find("redoc.init(") {
        let mut j = p + "redoc.init(".len();
        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        if let Some(v) = quoted(text, j) {
            push_candidate(v, base, candidates);
        }
    }
    // <script src="...swagger-initializer.js"> and similar.
    let mut i = 0;
    while let Some(pos) = lower[i..].find("src=") {
        let at = i + pos;
        i = at + 4;
        if let Some(v) = quoted(text, at + 4) {
            let l = v.to_ascii_lowercase();
            if l.contains("initializer") || l.contains("swagger-config") || l.contains("swagger-ui-init") {
                scripts.extend(base.join(v).ok());
            }
        }
    }
}

/// Django's drf-yasg builds its spec link in script (`currentPath + '?format=openapi'`), so the
/// page has no link to find: its Swagger UI and ReDoc pages serve the spec at their own address.
fn drf_yasg_spec(page: &str, start: &Url) -> Option<Url> {
    if !page.contains("drf-yasg") {
        return None;
    }
    let mut u = start.clone();
    u.set_fragment(None);
    u.query_pairs_mut().append_pair("format", "openapi");
    Some(u)
}

fn quoted(text: &str, j: usize) -> Option<&str> {
    let q = *text.as_bytes().get(j)?;
    if !(q == b'"' || q == b'\'' || q == b'`') {
        return None;
    }
    let rest = &text[j + 1..];
    let end = rest.find(q as char)?;
    let v = rest[..end].trim();
    (!v.is_empty() && end < 2048).then_some(v)
}

fn push_candidate(v: &str, base: &Url, candidates: &mut Vec<Url>) {
    let l = v.to_ascii_lowercase();
    if l.starts_with("data:") || l.starts_with("javascript:") || l.starts_with('#') || l.contains("${") || l.contains("{{") {
        return;
    }
    let path = l.split(['?', '#']).next().unwrap_or("");
    let asset = [".css", ".png", ".svg", ".ico", ".js", ".html", ".woff", ".woff2", ".jpg", ".gif"].iter().any(|e| path.ends_with(e));
    if asset {
        return;
    }
    if let Ok(u) = base.join(v) {
        if matches!(u.scheme(), "http" | "https") {
            candidates.push(u);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_spec_links_in_docs_pages() {
        let base = Url::parse("https://api.example.com/docs/index.html").unwrap();
        let html = r#"<script src="./swagger-initializer.js"></script>
            <script>window.ui = SwaggerUIBundle({ url: "/v3/api-docs", oauth2RedirectUrl: "x/oauth2-redirect.html", dom_id: '#swagger-ui' })</script>
            <redoc spec-url='openapi.yaml'></redoc>"#;
        let (mut c, mut s) = (vec![], vec![]);
        scan_page(html, &base, &mut c, &mut s);
        let c: Vec<String> = c.iter().map(|u| u.to_string()).collect();
        assert_eq!(c, vec!["https://api.example.com/v3/api-docs", "https://api.example.com/docs/openapi.yaml"]);
        assert_eq!(s[0].as_str(), "https://api.example.com/docs/swagger-initializer.js");
    }

    #[test]
    fn drf_yasg_pages_point_at_their_own_spec() {
        let page = r#"<link rel="stylesheet" href="/static/drf-yasg/style.css"/><div id="swagger-ui"></div>"#;
        let u = |s: &str| Url::parse(s).unwrap();
        assert_eq!(drf_yasg_spec(page, &u("https://h/")).unwrap().as_str(), "https://h/?format=openapi");
        assert_eq!(drf_yasg_spec(page, &u("https://h/redoc/#x")).unwrap().as_str(), "https://h/redoc/?format=openapi");
        assert!(drf_yasg_spec("<div id=\"swagger-ui\"></div>", &u("https://h/")).is_none());
    }

    #[test]
    fn reads_springdoc_config() {
        let base = Url::parse("http://h/v3/api-docs/swagger-config").unwrap();
        let v: Value = serde_json::from_str(r#"{"configUrl":"/v3/api-docs/swagger-config","urls":[{"url":"/v3/api-docs/public","name":"public"},{"url":"/v3/api-docs/admin","name":"admin"}],"validatorUrl":""}"#).unwrap();
        let u = config_spec_urls(&v, &base).unwrap();
        assert_eq!(u.len(), 2);
        assert_eq!(u[1].as_str(), "http://h/v3/api-docs/admin");
        // A Postman collection with a "url" is not a config.
        let p: Value = serde_json::from_str(r#"{"info":{"name":"x"},"url":"/y"}"#).unwrap();
        assert!(config_spec_urls(&p, &base).is_none());
    }
}
