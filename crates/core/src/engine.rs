//! Native HTTP engine (reqwest + rustls). Used by the server's proxy for the web app and
//! directly by the desktop app, so requests to internal hosts go straight from the user's PC.
use crate::model::{mime_for, SendBody, SendRequest, SendResponse};
use base64::Engine;
use std::sync::OnceLock;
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

pub async fn send(req: SendRequest) -> Result<SendResponse, String> {
    let method = reqwest::Method::from_bytes(req.method.as_bytes()).map_err(|_| format!("Invalid method: {}", req.method))?;
    let url = reqwest::Url::parse(&req.url).map_err(|e| format!("Invalid URL \"{}\": {e}", req.url))?;
    let mut b = client(req.insecure, req.follow_redirects)?.request(method, url).timeout(Duration::from_millis(req.timeout_ms.max(1000)));
    for (k, v) in &req.headers {
        b = b.header(k.as_str(), v.as_str());
    }
    let decode = |d: &str| base64::engine::general_purpose::STANDARD.decode(d).map_err(|_| "A file attached to this request is damaged; choose it again.".to_string());
    b = match req.body {
        SendBody::None => match req.files.iter().find(|f| f.field.is_none()) {
            Some(f) => b.body(decode(&f.data)?),
            None => b,
        },
        SendBody::Text(t) => b.body(t),
        SendBody::Form(f) => b.form(&f),
        SendBody::Multipart(f) => {
            let mut form = reqwest::multipart::Form::new();
            for (k, v) in f {
                form = form.text(k, v);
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
    };

    let started = Instant::now();
    let resp = b.send().await.map_err(describe)?;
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
    })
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
