//! Native HTTP engine (reqwest + rustls). Used by the server's proxy for the web app and
//! directly by the desktop app, so requests to internal hosts go straight from the user's PC.
use crate::model::{mime_for, SendBody, SendRequest, SendResponse, Sign};
use base64::Engine;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const MAX_BODY: usize = 50 * 1024 * 1024;

fn client(insecure: bool, follow: bool) -> Result<reqwest::Client, String> {
    // four shared clients (SSL check on/off × follow redirects on/off): connections are reused
    static CLIENTS: [OnceLock<reqwest::Client>; 4] = [OnceLock::new(), OnceLock::new(), OnceLock::new(), OnceLock::new()];
    let build = |insecure: bool| {
        reqwest::Client::builder()
            .danger_accept_invalid_certs(insecure)
            .redirect(if follow { reqwest::redirect::Policy::limited(10) } else { reqwest::redirect::Policy::none() })
            .pool_idle_timeout(Duration::from_secs(60))
            .tcp_nodelay(true)
            .build()
    };
    let cell = &CLIENTS[insecure as usize * 2 + follow as usize];
    if let Some(c) = cell.get() {
        return Ok(c.clone());
    }
    let c = build(insecure).map_err(|e| e.to_string())?;
    Ok(cell.get_or_init(|| c).clone())
}

/// A client for a proxy or certificate setup; kept so its connections are reused.
fn custom_client(insecure: bool, follow: bool, net: &crate::model::NetConfig) -> Result<reqwest::Client, String> {
    use std::collections::HashMap;
    static CACHE: OnceLock<Mutex<HashMap<(bool, bool, crate::model::NetConfig), reqwest::Client>>> = OnceLock::new();
    let key = (insecure, follow, net.clone());
    let cache = CACHE.get_or_init(Default::default);
    if let Some(c) = cache.lock().map_err(|_| "busy")?.get(&key) {
        return Ok(c.clone());
    }
    let mut b = reqwest::Client::builder()
        .danger_accept_invalid_certs(insecure)
        .redirect(if follow { reqwest::redirect::Policy::limited(10) } else { reqwest::redirect::Policy::none() })
        .pool_idle_timeout(Duration::from_secs(60))
        .tcp_nodelay(true);
    match net.proxy.trim() {
        "" => {}
        "none" => b = b.no_proxy(),
        url => {
            let p = reqwest::Proxy::all(url).map_err(|e| format!("Proxy \"{url}\" is not valid: {e}"))?;
            b = b.proxy(p.no_proxy(reqwest::NoProxy::from_string(&net.no_proxy)));
        }
    }
    if !net.ca_pem.trim().is_empty() {
        for c in reqwest::Certificate::from_pem_bundle(net.ca_pem.as_bytes()).map_err(|e| format!("The CA certificate could not be read: {e}"))? {
            b = b.add_root_certificate(c);
        }
    }
    if !net.client_cert.trim().is_empty() {
        let pem = format!("{}\n{}", net.client_cert.trim(), net.client_key.trim());
        let id = reqwest::Identity::from_pem(pem.as_bytes()).map_err(|e| format!("The client certificate or its key could not be read: {e}"))?;
        b = b.identity(id);
    }
    let c = b.build().map_err(|e| e.to_string())?;
    let mut m = cache.lock().map_err(|_| "busy")?;
    if m.len() > 16 {
        m.clear();
    }
    m.insert(key, c.clone());
    Ok(c)
}

/// How long the host name takes to look up (the OS cache makes repeats near zero).
async fn dns_time(url: &reqwest::Url) -> u64 {
    let Some(host) = url.host_str() else { return 0 };
    if host.parse::<std::net::IpAddr>().is_ok() || host.starts_with('[') {
        return 0;
    }
    let port = url.port_or_known_default().unwrap_or(80);
    let t = Instant::now();
    let _ = tokio::time::timeout(Duration::from_secs(5), tokio::net::lookup_host((host, port))).await;
    t.elapsed().as_millis() as u64
}

pub async fn send(req: SendRequest) -> Result<SendResponse, String> {
    let method = reqwest::Method::from_bytes(req.method.as_bytes()).map_err(|_| format!("Invalid method: {}", req.method))?;
    let url = reqwest::Url::parse(&req.url).map_err(|e| format!("Invalid URL \"{}\": {e}", req.url))?;
    let dns_ms = if req.net.proxy.trim().is_empty() || req.net.proxy.trim() == "none" { dns_time(&url).await } else { 0 };
    let c = if req.net.is_default() { client(req.insecure, req.follow_redirects)? } else { custom_client(req.insecure, req.follow_redirects, &req.net)? };
    let decode = |d: &str| base64::engine::general_purpose::STANDARD.decode(d).map_err(|_| "A file attached to this request is damaged; choose it again.".to_string());
    // a request with these extra headers (Digest asks twice; a multipart form can't be reused)
    let make = |extra: &[(String, String)]| -> Result<reqwest::RequestBuilder, String> {
        let mut b = c.request(method.clone(), url.clone()).timeout(Duration::from_millis(req.timeout_ms.max(1000)));
        for (k, v) in req.headers.iter().chain(extra.iter()) {
            b = b.header(k.as_str(), v.as_str());
        }
        Ok(match &req.body {
            SendBody::None => match req.files.iter().find(|f| f.field.is_none()) {
                Some(f) => b.body(decode(&f.data)?),
                None => b,
            },
            SendBody::Text(t) => b.body(t.clone()),
            SendBody::Form(f) => b.form(f),
            SendBody::Multipart(f) => {
                let mut form = reqwest::multipart::Form::new();
                for (k, v) in f {
                    form = form.text(k.clone(), v.clone());
                }
                for file in req.files.iter() {
                    if let Some(k) = &file.field {
                        let part = reqwest::multipart::Part::bytes(decode(&file.data)?)
                            .file_name(file.file_name.clone())
                            .mime_str(mime_for(&file.file_name))
                            .map_err(|e| e.to_string())?;
                        form = form.part(k.clone(), part);
                    }
                }
                b.multipart(form)
            }
        })
    };
    let mut extra: Vec<(String, String)> = vec![];
    if let Some(Sign::Aws { access_key, secret_key, session_token, region, service }) = &req.sign {
        // the exact bytes sent; multipart boundaries are random, so those are sent unsigned
        let body: Option<Vec<u8>> = match &req.body {
            SendBody::None => match req.files.iter().find(|f| f.field.is_none()) {
                Some(f) => Some(decode(&f.data)?),
                None => Some(vec![]),
            },
            SendBody::Text(t) => Some(t.as_bytes().to_vec()),
            SendBody::Form(f) => Some(form_urlencoded(f).into_bytes()),
            SendBody::Multipart(_) => None,
        };
        let mut hs = req.headers.clone();
        if matches!(req.body, SendBody::Form(_)) && !hs.iter().any(|(k, _)| k.eq_ignore_ascii_case("content-type")) {
            hs.push(("Content-Type".into(), "application/x-www-form-urlencoded".into()));
        }
        let creds = crate::sign::AwsCreds { access_key, secret_key, session_token, region, service };
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        extra = crate::sign::aws_headers(method.as_str(), &url, &hs, body.as_deref(), &creds, now);
    }

    let started = Instant::now();
    let mut resp = make(&extra)?.send().await.map_err(describe)?;
    if let Some(Sign::Digest { username, password }) = &req.sign {
        let challenge = resp.headers().get_all("www-authenticate").iter().filter_map(|v| v.to_str().ok()).find(|v| v.trim_start().to_ascii_lowercase().starts_with("digest")).map(String::from);
        if let (401, Some(ch)) = (resp.status().as_u16(), challenge) {
            let uri = match url.query() {
                Some(q) => format!("{}?{q}", url.path()),
                None => url.path().to_string(),
            };
            let cnonce = format!("{:016x}", started.elapsed().as_nanos() as u64 ^ (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(7)));
            if let Some(h) = crate::sign::digest_authorization(&ch, method.as_str(), &uri, username, password, &cnonce) {
                resp = make(&[("Authorization".into(), h)])?.send().await.map_err(describe)?;
            }
        }
    }
    let wait_ms = started.elapsed().as_millis() as u64;
    let status = resp.status();
    let headers: Vec<(String, String)> = resp
        .headers()
        .iter()
        .map(|(k, v)| (k.as_str().to_string(), String::from_utf8_lossy(v.as_bytes()).into_owned()))
        .collect();
    let mut resp = resp;
    let mut bytes: Vec<u8> = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(describe)? {
        if bytes.len() + chunk.len() > MAX_BODY {
            return Err(format!("Response is larger than {} MB.", MAX_BODY / 1024 / 1024));
        }
        bytes.extend_from_slice(&chunk);
    }
    let time_ms = started.elapsed().as_millis() as u64;
    let timings = Some(crate::model::Timings { dns_ms, wait_ms, download_ms: time_ms.saturating_sub(wait_ms) });
    let size = bytes.len() as u64;
    let (body, body_is_base64) = match String::from_utf8(bytes) {
        Ok(s) => (s, false),
        Err(e) => (base64::engine::general_purpose::STANDARD.encode(e.into_bytes()), true),
    };
    Ok(SendResponse {
        status: status.as_u16(),
        status_text: status.canonical_reason().unwrap_or("").to_string(),
        headers,
        body,
        body_is_base64,
        size,
        time_ms,
        timings,
    })
}

/// A form body as reqwest sends it (for signing).
fn form_urlencoded(f: &[(String, String)]) -> String {
    let enc = |s: &str| -> String {
        s.bytes()
            .map(|b| match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => (b as char).to_string(),
                b' ' => "+".to_string(),
                _ => format!("%{b:02X}"),
            })
            .collect()
    };
    f.iter().map(|(k, v)| format!("{}={}", enc(k), enc(v))).collect::<Vec<_>>().join("&")
}

fn describe(e: reqwest::Error) -> String {
    use std::error::Error;
    let mut msg = if e.is_timeout() {
        "Request timed out".to_string()
    } else if e.is_connect() {
        "Could not connect".to_string()
    } else {
        "Request failed".to_string()
    };
    let mut src = e.source();
    let mut last = String::new();
    while let Some(s) = src {
        last = s.to_string();
        src = s.source();
    }
    if !last.is_empty() {
        msg.push_str(": ");
        msg.push_str(&last);
    }
    msg
}
