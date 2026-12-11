//! The cookie jar, as in Postman: cookies a response sets are kept per domain and sent back
//! with later requests to that domain. Kept in this browser (localStorage), managed in the
//! Cookies dialog. Small and simple: domain + path matching, expiry, Secure.
use crate::api::{ls_get, ls_set};
use serde::{Deserialize, Serialize};

const KEY: &str = "af.cookies";
const MAX: usize = 300;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cookie {
    pub domain: String,
    pub path: String,
    pub name: String,
    pub value: String,
    /// ms since epoch; None: a session cookie (kept until deleted here)
    #[serde(default)]
    pub expires: Option<f64>,
    #[serde(default)]
    pub secure: bool,
    #[serde(default)]
    pub http_only: bool,
    /// Set without a Domain attribute: sent to exactly that host, not its subdomains.
    #[serde(default)]
    pub host_only: bool,
}

pub fn all() -> Vec<Cookie> {
    let now = crate::api::now_ms();
    ls_get(KEY)
        .and_then(|t| apiferry_core::de::from_json::<Vec<Cookie>>(&t).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|c| c.expires.is_none_or(|e| e > now))
        .collect()
}

pub fn save(list: &[Cookie]) {
    let start = list.len().saturating_sub(MAX);
    ls_set(KEY, &serde_json::to_string(&list[start..]).unwrap_or_default());
}

/// (scheme is https, host, path) of a URL, loosely.
fn parts(url: &str) -> Option<(bool, String, String)> {
    let (scheme, rest) = url.split_once("://")?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let auth = &rest[..end];
    let host = auth.rsplit('@').next()?;
    let host = if host.starts_with('[') { host.split(']').next()?.trim_start_matches('[') } else { host.split(':').next()? };
    let path = rest[end..].split(['?', '#']).next().unwrap_or("");
    let path = if path.is_empty() { "/" } else { path };
    Some((scheme.eq_ignore_ascii_case("https"), host.to_ascii_lowercase(), path.to_string()))
}

pub fn domain_matches(host: &str, domain: &str) -> bool {
    let d = domain.trim_start_matches('.');
    host == d || host.ends_with(&format!(".{d}"))
}

fn path_matches(path: &str, cpath: &str) -> bool {
    path == cpath || (path.starts_with(cpath) && (cpath.ends_with('/') || path[cpath.len()..].starts_with('/')))
}

/// The Cookie header for a request, if the jar has any for it.
pub fn header_for(url: &str) -> Option<String> {
    let (https, host, path) = parts(url)?;
    let list: Vec<String> = all()
        .into_iter()
        .filter(|c| (if c.host_only { host == c.domain } else { domain_matches(&host, &c.domain) }) && path_matches(&path, &c.path) && (!c.secure || https))
        .map(|c| format!("{}={}", c.name, c.value))
        .collect();
    (!list.is_empty()).then(|| list.join("; "))
}

/// Parse one Set-Cookie header value for a response from `host` / `path`.
pub fn parse_set_cookie(line: &str, host: &str, req_path: &str, now: f64) -> Option<Cookie> {
    let mut it = line.split(';');
    let (name, value) = it.next()?.split_once('=')?;
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let default_path = match req_path.rfind('/') {
        Some(0) | None => "/".to_string(),
        Some(i) => req_path[..i].to_string(),
    };
    let mut c = Cookie { domain: host.to_string(), path: default_path, name: name.into(), value: value.trim().into(), expires: None, secure: false, http_only: false, host_only: true };
    let mut max_age = None;
    for attr in it {
        let (k, v) = attr.split_once('=').map(|(k, v)| (k.trim(), v.trim())).unwrap_or((attr.trim(), ""));
        match k.to_ascii_lowercase().as_str() {
            "domain" if !v.is_empty() => {
                let d = v.trim_start_matches('.').to_ascii_lowercase();
                // a site may only set cookies for itself or a parent domain
                if !domain_matches(host, &d) {
                    return None;
                }
                c.domain = d;
                c.host_only = false;
            }
            "path" if v.starts_with('/') => c.path = v.into(),
            "secure" => c.secure = true,
            "httponly" => c.http_only = true,
            "max-age" => max_age = v.parse::<f64>().ok(),
            "expires" => {
                let t = js_sys::Date::parse(v);
                if t.is_finite() {
                    c.expires = Some(t);
                }
            }
            _ => {}
        }
    }
    if let Some(m) = max_age {
        c.expires = Some(now + m * 1000.0);
    }
    Some(c)
}

/// Keep the cookies a response sets.
pub fn store_from(url: &str, headers: &[(String, String)]) {
    let Some((_, host, path)) = parts(url) else { return };
    let now = crate::api::now_ms();
    let new: Vec<Cookie> = headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie")).filter_map(|(_, v)| parse_set_cookie(v, &host, &path, now)).collect();
    if new.is_empty() {
        return;
    }
    let mut list = all();
    for c in new {
        list.retain(|x| !(x.domain == c.domain && x.path == c.path && x.name == c.name));
        // an expiry in the past deletes it
        if c.expires.is_none_or(|e| e > now) {
            list.push(c);
        }
    }
    save(&list);
}
