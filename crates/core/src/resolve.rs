//! Turning a saved request + environment into something that can be sent.
use crate::model::*;
use base64::Engine;
use std::collections::HashMap;

/// Variable scopes, highest priority first (environment beats collection, as in Postman).
#[derive(Default, Clone, PartialEq)]
pub struct Vars {
    map: HashMap<String, String>,
    /// Where each stored name came from, and whether it is a secret (for hover hints).
    info: HashMap<String, (VarScope, bool)>,
    /// The environment's shared (initial) values, when the caller knows them (hover hints).
    initial: Option<HashMap<String, String>>,
}

/// Where a variable comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VarScope {
    Environment,
    Collection,
    Global,
    /// `{{vault:name}}`, a secret kept on this device.
    Vault,
    /// `{{$timestamp}}` and friends, made up at send time.
    Dynamic,
}

/// What a hover needs to know about a `{{name}}`.
#[derive(Clone, Debug, PartialEq)]
pub struct VarInfo {
    /// The value requests use (for an environment: this device's current value, else the shared one).
    pub value: String,
    pub scope: VarScope,
    pub secret: bool,
    /// For an environment variable: the shared initial value ("" when it is only set here).
    pub initial: Option<String>,
}

impl Vars {
    pub fn new(env: Option<&[KV]>, collection: &[KV]) -> Self {
        let mut v = Vars::default();
        for kv in collection
            .iter()
            .filter(|kv| kv.enabled && !kv.key.is_empty())
        {
            v.put(kv, VarScope::Collection);
        }
        if let Some(env) = env {
            for kv in env.iter().filter(|kv| kv.enabled && !kv.key.is_empty()) {
                v.put(kv, VarScope::Environment);
            }
        }
        v
    }

    fn put(&mut self, kv: &KV, scope: VarScope) {
        self.map.insert(kv.key.clone(), kv.value.clone());
        self.info.insert(kv.key.clone(), (scope, kv.secret));
    }

    pub fn get(&self, key: &str) -> Option<String> {
        if let Some(v) = self.map.get(key) {
            return Some(v.clone());
        }
        dynamic_var(key)
    }

    /// Set a value (a script's `pm.*.set`, which wins over what was there).
    pub fn set(&mut self, key: &str, value: &str) {
        self.map.insert(key.to_string(), value.to_string());
        let secret = self.info.get(key).is_some_and(|i| i.1);
        self.info
            .entry(key.to_string())
            .or_insert((VarScope::Environment, secret));
    }

    /// Add the local vault: each entry is `{{vault:name}}`, a secret that no other scope can shadow.
    pub fn set_vault(&mut self, vault: &[KV]) {
        for kv in vault.iter().filter(|kv| kv.enabled && !kv.key.is_empty()) {
            let key = format!("vault:{}", kv.key);
            self.map.insert(key.clone(), kv.value.clone());
            self.info.insert(key, (VarScope::Vault, true));
        }
    }

    /// Add a value only where no other scope has one (globals: the lowest scope).
    pub fn set_default(&mut self, key: &str, value: &str) {
        if !self.map.contains_key(key) {
            self.map.insert(key.to_string(), value.to_string());
            self.info.insert(key.to_string(), (VarScope::Global, false));
        }
    }

    pub fn remove(&mut self, key: &str) {
        self.map.remove(key);
        self.info.remove(key);
    }

    /// Value, scope and secret flag of a name, as `get` resolves it (dynamic ones are sampled).
    pub fn lookup(&self, key: &str) -> Option<VarInfo> {
        match self.map.get(key) {
            Some(v) => {
                let (scope, secret) = self
                    .info
                    .get(key)
                    .copied()
                    .unwrap_or((VarScope::Environment, false));
                let initial = (scope == VarScope::Environment)
                    .then(|| {
                        self.initial
                            .as_ref()
                            .map(|m| m.get(key).cloned().unwrap_or_default())
                    })
                    .flatten();
                Some(VarInfo {
                    value: v.clone(),
                    scope,
                    secret,
                    initial,
                })
            }
            None => dynamic_var(key).map(|value| VarInfo {
                value,
                scope: VarScope::Dynamic,
                secret: false,
                initial: None,
            }),
        }
    }

    /// Note the environment's shared values, so `lookup` can show them beside the current ones.
    pub fn set_initial(&mut self, shared: &[KV]) {
        let m = shared
            .iter()
            .filter(|kv| kv.enabled && !kv.key.is_empty())
            .map(|kv| (kv.key.clone(), kv.value.clone()));
        self.initial = Some(m.collect());
    }

    /// Every variable name with a value (not the dynamic `$…` ones), sorted.
    pub fn names(&self) -> Vec<String> {
        let mut v: Vec<String> = self.map.keys().cloned().collect();
        v.sort();
        v
    }

    /// The stored value, without generating dynamic ones (for hover hints).
    pub fn peek(&self, key: &str) -> Option<&str> {
        self.map.get(key).map(|s| s.as_str())
    }

    pub fn has(&self, key: &str) -> bool {
        self.map.contains_key(key) || dynamic_var(key).is_some()
    }

    /// Replace `{{name}}` occurrences. Unknown variables are left as-is. Nested up to 5 levels.
    pub fn apply(&self, input: &str) -> String {
        let mut s = input.to_string();
        for _ in 0..5 {
            if !s.contains("{{") {
                break;
            }
            let next = self.apply_once(&s);
            if next == s {
                break;
            }
            s = next;
        }
        s
    }

    fn apply_once(&self, s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        let mut rest = s;
        while let Some(start) = rest.find("{{") {
            out.push_str(&rest[..start]);
            let after = &rest[start + 2..];
            match after.find("}}") {
                Some(end) if after[..end].contains("{{") || after[..end].contains('\n') => {
                    out.push_str("{{");
                    rest = after;
                }
                Some(end) => {
                    let name = after[..end].trim();
                    match self.get(name) {
                        Some(v) => out.push_str(&v),
                        None => {
                            out.push_str("{{");
                            out.push_str(&after[..end]);
                            out.push_str("}}");
                        }
                    }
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
}

/// Names of all `{{vars}}` in a string.
pub fn var_names(s: &str) -> Vec<String> {
    let mut names = vec![];
    let mut rest = s;
    while let Some(start) = rest.find("{{") {
        let after = &rest[start + 2..];
        if let Some(end) = after.find("}}") {
            names.push(after[..end].trim().to_string());
            rest = &after[end + 2..];
        } else {
            break;
        }
    }
    names
}

fn now_ms() -> u64 {
    #[cfg(target_arch = "wasm32")]
    {
        0
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }
}

/// Small xorshift RNG, seeded by the caller-independent clock / a counter.
fn rand_u64() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static STATE: AtomicU64 = AtomicU64::new(0x9E37_79B9_7F4A_7C15);
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let seed =
        clock_ms().wrapping_mul(0x2545_F491_4F6C_DD1D) ^ n.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let prev = STATE
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |s| {
            let mut x = s ^ seed;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            Some(x)
        })
        .unwrap_or(0);
    let mut x = prev ^ seed;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    x
}

pub fn new_uuid() -> String {
    let a = rand_u64();
    let b = rand_u64();
    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&a.to_le_bytes());
    bytes[8..].copy_from_slice(&b.to_le_bytes());
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let h: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &h[0..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..32]
    )
}

/// Postman-style dynamic variables. The web build gets time from the caller's clock via
/// `set_clock`, since wasm has no SystemTime.
fn dynamic_var(name: &str) -> Option<String> {
    let now = clock_ms();
    Some(match name {
        "$guid" | "$randomUUID" => new_uuid(),
        "$timestamp" => (now / 1000).to_string(),
        "$isoTimestamp" => iso_time(now),
        "$randomInt" => (rand_u64() % 1001).to_string(),
        other => return crate::fake::value(other, &mut rand_u64, now),
    })
}

static CLOCK_OFFSET: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Lets the wasm build provide the current time (ms since epoch).
pub fn set_clock(now_ms: u64) {
    CLOCK_OFFSET.store(now_ms, std::sync::atomic::Ordering::Relaxed);
}

fn clock_ms() -> u64 {
    let n = now_ms();
    if n == 0 {
        CLOCK_OFFSET.load(std::sync::atomic::Ordering::Relaxed)
    } else {
        n
    }
}

pub(crate) fn iso_time(ms: u64) -> String {
    let secs = ms / 1000;
    let days = secs / 86400;
    let rem = secs % 86400;
    // civil-from-days (Howard Hinnant)
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z",
        rem / 3600,
        (rem / 60) % 60,
        rem % 60,
        ms % 1000
    )
}

// ---------- URL <-> params ----------

/// Split the query string out of a URL into params (raw, not decoded: Postman keeps what you typed).
pub fn parse_query(url: &str) -> Vec<KV> {
    let url = url.split('#').next().unwrap_or("");
    let Some(q) = url.split_once('?').map(|(_, q)| q) else {
        return vec![];
    };
    q.split('&')
        .filter(|p| !p.is_empty())
        .map(|p| match p.split_once('=') {
            Some((k, v)) => KV::new(k, v),
            None => KV::new(p, ""),
        })
        .collect()
}

/// When the URL is edited: enabled params follow the URL, disabled ones are kept.
pub fn params_from_url(url: &str, old: &[KV]) -> Vec<KV> {
    let mut parsed = parse_query(url);
    // keep descriptions of matching keys
    for p in parsed.iter_mut() {
        if let Some(o) = old.iter().find(|o| o.enabled && o.key == p.key) {
            p.description = o.description.clone();
        }
    }
    parsed.extend(old.iter().filter(|o| !o.enabled).cloned());
    parsed
}

/// When the params table is edited: rebuild the URL's query from the enabled params.
pub fn url_with_params(url: &str, params: &[KV]) -> String {
    let (base, hash) = match url.split_once('#') {
        Some((b, h)) => (b, Some(h)),
        None => (url, None),
    };
    let base = base.split('?').next().unwrap_or("");
    let q: Vec<String> = params
        .iter()
        .filter(|p| p.enabled && !(p.key.is_empty() && p.value.is_empty()))
        .map(|p| {
            let k = escape_query_part(&p.key, true);
            if p.value.is_empty() && !url_has_eq(url, &p.key) {
                k
            } else {
                format!("{k}={}", escape_query_part(&p.value, false))
            }
        })
        .collect();
    let mut out = base.to_string();
    if !q.is_empty() {
        out.push('?');
        out.push_str(&q.join("&"));
    }
    if let Some(h) = hash {
        out.push('#');
        out.push_str(h);
    }
    out
}

fn url_has_eq(url: &str, key: &str) -> bool {
    let q = url
        .split('#')
        .next()
        .unwrap_or("")
        .split_once('?')
        .map(|(_, q)| q)
        .unwrap_or("");
    let want = format!("{key}=");
    q.split('&').any(|seg| seg.starts_with(&want))
}

/// Characters typed in the params table that would otherwise change the URL's structure.
pub fn escape_query_part(s: &str, is_key: bool) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("%26"),
            '#' => out.push_str("%23"),
            '=' if is_key => out.push_str("%3D"),
            c => out.push(c),
        }
    }
    out
}

/// Percent-encode characters that are never valid raw in a URL (spaces, quotes, non-ASCII ...),
/// leaving already-encoded sequences and reserved characters alone.
pub fn encode_url_loosely(url: &str) -> String {
    let mut out = String::with_capacity(url.len());
    for ch in url.chars() {
        match ch {
            'A'..='Z' | 'a'..='z' | '0'..='9' => out.push(ch),
            '-' | '.' | '_' | '~' | ':' | '/' | '?' | '#' | '[' | ']' | '@' | '!' | '$' | '&'
            | '\'' | '(' | ')' | '*' | '+' | ',' | ';' | '=' | '%' => out.push(ch),
            _ => {
                let mut buf = [0u8; 4];
                for b in ch.encode_utf8(&mut buf).bytes() {
                    out.push_str(&format!("%{b:02X}"));
                }
            }
        }
    }
    out
}

fn encode_component(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

// ---------- building the request ----------

/// The chain of auth settings from the request up to the collection; first non-inherit wins.
pub fn effective_auth<'a>(chain: impl IntoIterator<Item = &'a Auth>) -> Auth {
    for a in chain {
        if !matches!(a, Auth::Inherit) {
            return a.clone();
        }
    }
    Auth::None
}

/// Walk up from an item to the collection and collect the inherited auth chain.
pub fn auth_chain<'a>(
    item_auth: &'a Auth,
    parent_id: Option<&str>,
    items: &'a [Item],
    collection: &'a Collection,
) -> Vec<&'a Auth> {
    let mut chain = vec![item_auth];
    let mut cur = parent_id.map(|s| s.to_string());
    let mut guard = 0;
    while let Some(pid) = cur {
        guard += 1;
        if guard > 64 {
            break;
        }
        match items.iter().find(|i| i.id == pid) {
            Some(it) => {
                if let ItemData::Folder(f) = &it.data {
                    chain.push(&f.auth);
                }
                cur = it.parent_id.clone();
            }
            None => break,
        }
    }
    chain.push(&collection.auth);
    chain
}

fn has_header(headers: &[(String, String)], name: &str) -> bool {
    headers.iter().any(|(k, _)| k.eq_ignore_ascii_case(name))
}

/// Build the wire request: substitute variables, apply auth, set content type.
pub fn build_request(req: &RequestData, auth: &Auth, vars: &Vars) -> SendRequest {
    let mut url = vars.apply(req.url.trim());
    let has_scheme = match (url.find("://"), url.find(['/', '?', '#'])) {
        (Some(s), Some(first)) => s < first,
        (Some(_), None) => true,
        _ => false,
    };
    if !url.is_empty() && !has_scheme {
        url = format!("http://{url}");
    }
    let mut headers: Vec<(String, String)> = req
        .headers
        .iter()
        .filter(|h| h.enabled && !h.key.trim().is_empty())
        .map(|h| (vars.apply(h.key.trim()), vars.apply(&h.value)))
        .collect();

    let mut sign = None;
    match auth {
        Auth::Bearer { token } => {
            if !has_header(&headers, "authorization") {
                headers.push((
                    "Authorization".into(),
                    format!("Bearer {}", vars.apply(token)),
                ));
            }
        }
        Auth::OAuth2 {
            access_token,
            header_prefix,
            ..
        } => {
            let t = vars.apply(access_token);
            if !t.is_empty() && !has_header(&headers, "authorization") {
                let p = if header_prefix.trim().is_empty() {
                    "Bearer".to_string()
                } else {
                    vars.apply(header_prefix.trim())
                };
                headers.push(("Authorization".into(), format!("{p} {t}")));
            }
        }
        Auth::Digest { username, password } => {
            if !has_header(&headers, "authorization") {
                sign = Some(Sign::Digest {
                    username: vars.apply(username),
                    password: vars.apply(password),
                });
            }
        }
        Auth::AwsV4 {
            access_key,
            secret_key,
            session_token,
            region,
            service,
        } => {
            if !has_header(&headers, "authorization") {
                let or = |v: String, d: &str| {
                    if v.trim().is_empty() {
                        d.to_string()
                    } else {
                        v.trim().to_string()
                    }
                };
                sign = Some(Sign::Aws {
                    access_key: vars.apply(access_key).trim().into(),
                    secret_key: vars.apply(secret_key).trim().into(),
                    session_token: vars.apply(session_token).trim().into(),
                    region: or(vars.apply(region), "us-east-1"),
                    service: or(vars.apply(service), "execute-api"),
                });
            }
        }
        Auth::Basic { username, password } => {
            if !has_header(&headers, "authorization") {
                let raw = format!("{}:{}", vars.apply(username), vars.apply(password));
                let enc = base64::engine::general_purpose::STANDARD.encode(raw);
                headers.push(("Authorization".into(), format!("Basic {enc}")));
            }
        }
        Auth::ApiKey {
            key,
            value,
            location,
        } => {
            let (k, v) = (vars.apply(key), vars.apply(value));
            if !k.is_empty() {
                match location {
                    ApiKeyIn::Header => {
                        if !has_header(&headers, &k) {
                            headers.push((k, v));
                        }
                    }
                    ApiKeyIn::Query => {
                        let (base, frag) = match url.split_once('#') {
                            Some((b, f)) => (b.to_string(), format!("#{f}")),
                            None => (url.clone(), String::new()),
                        };
                        let sep = if base.contains('?') { '&' } else { '?' };
                        url = format!(
                            "{base}{sep}{}={}{frag}",
                            encode_component(&k),
                            encode_component(&v)
                        );
                    }
                }
            }
        }
        _ => {}
    }

    let mut files: Vec<SendFile> = Vec::new();
    let body = match &req.body {
        Body::None => SendBody::None,
        Body::Raw { text, lang } => {
            if !has_header(&headers, "content-type") {
                let ct = match lang.as_str() {
                    "json" => "application/json",
                    "xml" => "application/xml",
                    "html" => "text/html",
                    "javascript" => "application/javascript",
                    _ => "text/plain",
                };
                headers.push(("Content-Type".into(), ct.into()));
            }
            SendBody::Text(vars.apply(text))
        }
        Body::UrlEncoded { fields } => SendBody::Form(
            fields
                .iter()
                .filter(|f| f.enabled && !f.key.is_empty())
                .map(|f| (vars.apply(&f.key), vars.apply(&f.value)))
                .collect(),
        ),
        Body::FormData { fields } => {
            // the boundary is set by the HTTP client; a hand-written header would break it
            headers.retain(|(k, _)| !k.eq_ignore_ascii_case("content-type"));
            for f in fields.iter().filter(|f| {
                f.enabled && !f.key.is_empty() && f.kind == "file" && !f.data.is_empty()
            }) {
                files.push(SendFile {
                    field: Some(vars.apply(&f.key)),
                    file_name: f.value.clone(),
                    data: f.data.clone(),
                });
            }
            SendBody::Multipart(
                fields
                    .iter()
                    .filter(|f| f.enabled && !f.key.is_empty() && f.kind != "file")
                    .map(|f| (vars.apply(&f.key), vars.apply(&f.value)))
                    .collect(),
            )
        }
        Body::Binary { file_name, data } => {
            if !data.is_empty() {
                if !has_header(&headers, "content-type") {
                    headers.push(("Content-Type".into(), mime_for(file_name).into()));
                }
                files.push(SendFile {
                    field: None,
                    file_name: file_name.clone(),
                    data: data.clone(),
                });
            }
            SendBody::None
        }
        Body::GraphQl { query, variables } => {
            if !has_header(&headers, "content-type") {
                headers.push(("Content-Type".into(), "application/json".into()));
            }
            let vars_json: serde_json::Value =
                serde_json::from_str(&vars.apply(variables)).unwrap_or(serde_json::Value::Null);
            SendBody::Text(
                serde_json::json!({ "query": vars.apply(query), "variables": vars_json })
                    .to_string(),
            )
        }
    };

    if !has_header(&headers, "user-agent") {
        headers.push((
            "User-Agent".into(),
            concat!("Apiferry/", env!("CARGO_PKG_VERSION")).into(),
        ));
    }
    if !has_header(&headers, "accept") {
        headers.push(("Accept".into(), "*/*".into()));
    }

    SendRequest {
        method: req.method.trim().to_uppercase(),
        url: encode_url_loosely(&url),
        headers,
        body,
        // the request's Settings tab; the caller replaces these with app settings when unset
        insecure: req.settings.ssl_verify == Some(false),
        timeout_ms: req.settings.timeout_ms.unwrap_or(60_000),
        follow_redirects: req.settings.follow_redirects.unwrap_or(true),
        files,
        net: Default::default(),
        sign,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vault_entries_resolve_as_secrets() {
        let mut v = Vars::new(None, &[]);
        v.set_vault(&[KV::new("token", "s3"), KV::new("", "x")]);
        assert_eq!(
            v.apply("Bearer {{vault:token}} {{vault:none}}"),
            "Bearer s3 {{vault:none}}"
        );
        assert!(v.lookup("vault:token").unwrap().secret);
    }

    #[test]
    fn substitutes_and_prefers_env() {
        let v = Vars::new(
            Some(&[KV::new("host", "env.example")]),
            &[KV::new("host", "col.example"), KV::new("p", "1")],
        );
        assert_eq!(
            v.apply("https://{{host}}/x?p={{p}}&q={{missing}}"),
            "https://env.example/x?p=1&q={{missing}}"
        );
    }

    #[test]
    fn params_roundtrip() {
        let p = params_from_url(
            "http://a/b?x=1&y=2",
            &[KV {
                enabled: false,
                ..KV::new("z", "3")
            }],
        );
        assert_eq!(p.len(), 3);
        assert_eq!(
            url_with_params("http://a/b?x=1&y=2", &p),
            "http://a/b?x=1&y=2"
        );
    }

    #[test]
    fn bearer_and_json() {
        let req = RequestData {
            method: "post".into(),
            url: "{{base}}/users".into(),
            body: Body::Raw {
                text: "{\"a\":1}".into(),
                lang: "json".into(),
            },
            ..Default::default()
        };
        let v = Vars::new(
            None,
            &[KV::new("base", "localhost:8080"), KV::new("t", "abc")],
        );
        let r = build_request(
            &req,
            &Auth::Bearer {
                token: "{{t}}".into(),
            },
            &v,
        );
        assert_eq!(r.url, "http://localhost:8080/users");
        assert_eq!(r.method, "POST");
        assert!(r
            .headers
            .contains(&("Authorization".into(), "Bearer abc".into())));
        assert!(r
            .headers
            .contains(&("Content-Type".into(), "application/json".into())));
    }

    #[test]
    fn iso() {
        assert_eq!(iso_time(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso_time(1_700_000_000_123), "2023-11-14T22:13:20.123Z");
    }
}

/// Split text into plain parts and `{{name}}` parts: (text, Some(name) for a variable).
pub fn var_segments(s: &str) -> Vec<(String, Option<String>)> {
    let mut out = vec![];
    let mut rest = s;
    while let Some(i) = rest.find("{{") {
        match rest[i + 2..].find("}}") {
            Some(j) => {
                if i > 0 {
                    out.push((rest[..i].to_string(), None));
                }
                let name = rest[i + 2..i + 2 + j].trim().to_string();
                out.push((rest[i..i + 4 + j].to_string(), Some(name)));
                rest = &rest[i + 4 + j..];
            }
            None => break,
        }
    }
    if !rest.is_empty() {
        out.push((rest.to_string(), None));
    }
    out
}

/// When the caret is inside an unfinished `{{name`, the byte where `{{` starts and what is typed.
pub fn open_var_at(text: &str, caret: usize) -> Option<(usize, String)> {
    let before = text.get(..caret)?;
    let start = before.rfind("{{")?;
    let typed = &before[start + 2..];
    if typed.contains("}}")
        || typed
            .chars()
            .any(|c| c.is_whitespace() || c == '{' || c == '}')
    {
        return None;
    }
    Some((start, typed.to_string()))
}

/// The `{{name}}` under byte offset `at`: (start, end, trimmed name).
pub fn var_token_at(text: &str, at: usize) -> Option<(usize, usize, String)> {
    let mut pos = 0;
    for (seg, name) in var_segments(text) {
        let end = pos + seg.len();
        if let (Some(n), true) = (name, at >= pos && at < end) {
            return Some((pos, end, n));
        }
        pos = end;
    }
    None
}

#[cfg(test)]
mod var_ui_tests {
    use super::*;

    #[test]
    fn token_and_scope() {
        let t = "{{host}}/a/{{ id }}";
        assert_eq!(var_token_at(t, 0), Some((0, 8, "host".into())));
        assert_eq!(var_token_at(t, 7), Some((0, 8, "host".into())));
        assert_eq!(var_token_at(t, 8), None);
        assert_eq!(var_token_at(t, 15), Some((11, 19, "id".into())));
        let col = [KV::new("a", "c"), KV::new("b", "c")];
        let mut sec = KV::new("a", "e");
        sec.secret = true;
        let mut v = Vars::new(Some(&[sec]), &col);
        v.set_default("g", "1");
        v.set_default("b", "ignored");
        let a = v.lookup("a").unwrap();
        assert_eq!(
            (a.scope, a.secret, a.value.as_str()),
            (VarScope::Environment, true, "e")
        );
        assert_eq!(v.lookup("b").unwrap().scope, VarScope::Collection);
        assert_eq!(v.lookup("g").unwrap().scope, VarScope::Global);
        assert_eq!(v.lookup("$timestamp").unwrap().scope, VarScope::Dynamic);
        assert_eq!(v.lookup("nope"), None);
    }

    #[test]
    fn segments_and_open_var() {
        let s = var_segments("https://{{host}}/u/{{ id }}?x=1");
        assert_eq!(s.len(), 5);
        assert_eq!(s[1], ("{{host}}".to_string(), Some("host".to_string())));
        assert_eq!(s[3], ("{{ id }}".to_string(), Some("id".to_string())));
        assert_eq!(var_segments("a {{b"), vec![("a {{b".to_string(), None)]);
        assert_eq!(open_var_at("x/{{ba", 6), Some((2, "ba".into())));
        assert_eq!(open_var_at("x/{{ba}}", 8), None);
        assert_eq!(open_var_at("{{a}} {{", 8), Some((6, String::new())));
        assert_eq!(open_var_at("{{a b", 5), None);
    }
}
