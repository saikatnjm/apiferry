//! More ways to sign in, all optional and set up by an admin in Settings:
//! - **Single sign-on** with any OpenID Connect provider (Google Workspace, Microsoft Entra ID,
//!   Okta, Keycloak, Authentik...): the authorization code flow with PKCE.
//! - **Company directory (LDAP / Active Directory)**: the email and password are checked with
//!   a simple bind; the account is made on first sign-in.
//! - **Two-step sign-in** per person: a 6-digit code from an authenticator app (TOTP, RFC 6238).
//!
//! No new libraries: the provider is called with the same HTTP engine the app sends requests
//! with, the LDAP bind is a few bytes of BER over TCP (TLS by rustls, already in the server),
//! and TOTP is HMAC-SHA1 over sha1 (already in the build through WebSockets).
use crate::api::{new_session, ApiError, ApiResult, AuthUser, Peer, S};
use crate::db::{self, now};
use crate::AppState;
use apiferry_core::*;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::Json;
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Mutex;

// ---------------- settings ----------------

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SsoConfig {
    pub enabled: bool,
    /// The button says "Sign in with {name}".
    pub name: String,
    /// e.g. https://accounts.google.com, https://login.microsoftonline.com/{tenant}/v2.0
    pub issuer: String,
    pub client_id: String,
    pub client_secret: String,
    /// Only these email domains may sign in (comma separated; empty = any).
    pub domains: String,
    /// Make an account the first time someone from an allowed domain signs in.
    pub auto_create: bool,
    /// Keep email + password sign-in for everyone (admins can always use it).
    pub allow_password: bool,
    /// The address people open Apiferry at (for the redirect URI); empty = from the request.
    pub public_url: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LdapConfig {
    pub enabled: bool,
    /// ldap://dc.corp.local:389 or ldaps://dc.corp.local:636
    pub url: String,
    /// The name to bind as: `{user}@corp.local` (Active Directory) or
    /// `uid={user},ou=people,dc=corp,dc=local`. `{user}` is the part before @, `{email}` all of it.
    pub bind_dn: String,
    /// Email domain for people who sign in with a bare username.
    pub domain: String,
    pub auto_create: bool,
    /// Accept a directory server's self-signed certificate (ldaps).
    pub insecure: bool,
}

fn load<T: for<'a> Deserialize<'a> + Default>(st: &AppState, key: &str) -> T {
    db::setting(&st.conn(), key).ok().flatten().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn sso(st: &AppState) -> SsoConfig {
    load(st, "sso")
}

pub fn ldap(st: &AppState) -> LdapConfig {
    load(st, "ldap")
}

/// For /api/info: the sign-in button's label when single sign-on is on.
pub fn info(st: &AppState) -> Value {
    let s = sso(st);
    let l = ldap(st);
    json!({
        "sso": (s.enabled && !s.issuer.is_empty()).then(|| if s.name.trim().is_empty() { "single sign-on".to_string() } else { s.name.clone() }),
        "password_login": !s.enabled || s.allow_password,
        "ldap": l.enabled,
    })
}

fn need_admin(u: &User) -> Result<(), ApiError> {
    if u.is_admin { Ok(()) } else { Err(ApiError::forbidden()) }
}

const HIDDEN: &str = "********";

pub async fn get_settings(State(st): S, AuthUser(u): AuthUser, headers: HeaderMap) -> ApiResult<Value> {
    need_admin(&u)?;
    let mut s = sso(&st);
    if !s.client_secret.is_empty() {
        s.client_secret = HIDDEN.into();
    }
    Ok(Json(json!({ "sso": s, "ldap": ldap(&st), "redirect_uri": redirect_uri(&st, &headers) })))
}

#[derive(Deserialize)]
pub struct SaveSettings {
    sso: Option<SsoConfig>,
    ldap: Option<LdapConfig>,
}

pub async fn put_settings(State(st): S, AuthUser(u): AuthUser, Json(b): Json<SaveSettings>) -> ApiResult<Value> {
    need_admin(&u)?;
    if let Some(mut s) = b.sso {
        if s.client_secret == HIDDEN {
            s.client_secret = sso(&st).client_secret;
        }
        s.issuer = s.issuer.trim().trim_end_matches('/').to_string();
        if s.enabled && (s.issuer.is_empty() || s.client_id.trim().is_empty()) {
            return Err(ApiError::bad("Enter the issuer URL and the client ID."));
        }
        if s.enabled && !(s.issuer.starts_with("https://") || s.issuer.starts_with("http://")) {
            return Err(ApiError::bad("The issuer is a URL, e.g. https://accounts.google.com"));
        }
        db::set_setting(&st.conn(), "sso", &serde_json::to_string(&s).unwrap_or_default())?;
        DISCOVERY.lock().unwrap_or_else(|e| e.into_inner()).take();
        st.audit(&u, "server.settings", format!("single sign-on {}", if s.enabled { "on" } else { "off" }));
    }
    if let Some(l) = b.ldap {
        if l.enabled && !(l.url.starts_with("ldap://") || l.url.starts_with("ldaps://")) {
            return Err(ApiError::bad("The directory address starts with ldap:// or ldaps://"));
        }
        if l.enabled && !l.bind_dn.contains("{user}") && !l.bind_dn.contains("{email}") {
            return Err(ApiError::bad("The bind name needs {user} or {email}, e.g. {user}@corp.local"));
        }
        db::set_setting(&st.conn(), "ldap", &serde_json::to_string(&l).unwrap_or_default())?;
        st.audit(&u, "server.settings", format!("directory sign-in {}", if l.enabled { "on" } else { "off" }));
    }
    Ok(Json(json!({ "ok": true })))
}

// ---------------- OpenID Connect ----------------

#[derive(Clone, Debug, Default, PartialEq)]
struct Discovery {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
}

/// The provider's .well-known document, for the configured issuer.
static DISCOVERY: Mutex<Option<(String, Discovery)>> = Mutex::new(None);

struct Pending {
    /// Where the app runs (the web app here, or the desktop app's own origin).
    ret: String,
    verifier: String,
    nonce: String,
    at: i64,
}

/// Sign-ins in progress (state → PKCE verifier and nonce), 10 minutes at most.
static PENDING: Mutex<Option<HashMap<String, Pending>>> = Mutex::new(None);
/// Finished sign-ins waiting for the app to pick up its session (one-time code → user id).
static DONE: Mutex<Option<HashMap<String, (String, i64)>>> = Mutex::new(None);

fn random_token(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    let _ = getrandom::getrandom(&mut b);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

async fn http(method: &str, url: &str, headers: Vec<(String, String)>, body: SendBody) -> Result<Value, String> {
    let req = SendRequest { method: method.into(), url: url.into(), headers, body, timeout_ms: 15_000, follow_redirects: true, ..Default::default() };
    let r = apiferry_core::engine::send(req).await?;
    let v: Value = serde_json::from_str(&r.body).map_err(|_| format!("{url} answered {} {} without JSON", r.status, r.status_text))?;
    if r.status >= 400 {
        let why = v["error_description"].as_str().or(v["error"].as_str()).unwrap_or("no details");
        return Err(format!("{url} answered {}: {why}", r.status));
    }
    Ok(v)
}

async fn discovery(cfg: &SsoConfig) -> Result<Discovery, String> {
    if let Some((iss, d)) = DISCOVERY.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        if iss == cfg.issuer {
            return Ok(d);
        }
    }
    let v = http("GET", &format!("{}/.well-known/openid-configuration", cfg.issuer), vec![], SendBody::None).await?;
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    let d = Discovery { issuer: s("issuer"), authorization_endpoint: s("authorization_endpoint"), token_endpoint: s("token_endpoint") };
    if d.authorization_endpoint.is_empty() || d.token_endpoint.is_empty() {
        return Err("The provider's discovery document has no authorization or token endpoint".into());
    }
    *DISCOVERY.lock().unwrap_or_else(|e| e.into_inner()) = Some((cfg.issuer.clone(), d.clone()));
    Ok(d)
}

/// Where this server is reached, as the browser sees it.
fn public_base(st: &AppState, headers: &HeaderMap) -> String {
    let cfg = sso(st);
    if !cfg.public_url.trim().is_empty() {
        return cfg.public_url.trim().trim_end_matches('/').to_string();
    }
    let h = |k: &str| headers.get(k).and_then(|v| v.to_str().ok()).map(|v| v.split(',').next().unwrap_or("").trim().to_string());
    match h("x-forwarded-host").or_else(|| h("host")) {
        Some(host) if !host.is_empty() => format!("{}://{host}", h("x-forwarded-proto").unwrap_or_else(|| "http".into())),
        _ => st.team_url.clone().unwrap_or_else(|| "http://localhost:8080".into()),
    }
}

fn redirect_uri(st: &AppState, headers: &HeaderMap) -> String {
    format!("{}/api/sso/callback", public_base(st, headers))
}

fn back_to_app(st: &AppState, headers: &HeaderMap, fragment: &str) -> Response {
    back_to(&public_base(st, headers), fragment)
}

fn back_to(base: &str, fragment: &str) -> Response {
    Redirect::to(&format!("{base}/#{fragment}")).into_response()
}

/// The desktop app's own origins: the only other place a sign-in may return to.
fn return_to(st: &AppState, headers: &HeaderMap, asked: Option<&str>) -> String {
    match asked.map(|a| a.trim_end_matches('/')) {
        Some(a @ ("tauri://localhost" | "http://tauri.localhost" | "https://tauri.localhost")) => a.to_string(),
        _ => public_base(st, headers),
    }
}

#[derive(Deserialize)]
pub struct Start {
    #[serde(rename = "return")]
    ret: Option<String>,
}

fn fail(st: &AppState, headers: &HeaderMap, msg: &str) -> Response {
    back_to_app(st, headers, &format!("sso_error={}", pct(msg)))
}

fn pct(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

/// GET /api/sso/start: off to the provider.
pub async fn start(State(st): S, headers: HeaderMap, Query(q): Query<Start>) -> Response {
    let ret = return_to(&st, &headers, q.ret.as_deref());
    let cfg = sso(&st);
    if !cfg.enabled {
        return fail(&st, &headers, "Single sign-on is not set up on this server.");
    }
    let d = match discovery(&cfg).await {
        Ok(d) => d,
        Err(e) => return fail(&st, &headers, &format!("Could not reach the sign-in provider: {e}")),
    };
    let (state, nonce, verifier) = (random_token(24), random_token(24), random_token(48));
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    {
        let mut p = PENDING.lock().unwrap_or_else(|e| e.into_inner());
        let m = p.get_or_insert_with(HashMap::new);
        let t = now();
        m.retain(|_, x| t - x.at < 600);
        if m.len() > 10_000 {
            return fail(&st, &headers, "Too many sign-ins in progress. Try again in a few minutes.");
        }
        m.insert(state.clone(), Pending { ret, verifier, nonce: nonce.clone(), at: t });
    }
    let sep = if d.authorization_endpoint.contains('?') { '&' } else { '?' };
    let url = format!(
        "{}{sep}response_type=code&client_id={}&redirect_uri={}&scope=openid%20email%20profile&state={state}&nonce={nonce}&code_challenge={challenge}&code_challenge_method=S256",
        d.authorization_endpoint,
        pct(&cfg.client_id),
        pct(&redirect_uri(&st, &headers)),
    );
    Redirect::to(&url).into_response()
}

#[derive(Deserialize)]
pub struct Callback {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

/// The claims we use from an ID token.
#[derive(Debug, PartialEq)]
pub struct Claims {
    pub email: String,
    pub name: String,
}

/// Check an ID token that came straight from the token endpoint over TLS (OpenID Connect Core
/// 3.1.3.7: then the TLS connection stands in for the signature): issuer, audience, expiry,
/// nonce, and that the email is verified.
pub fn check_id_token(token: &str, issuer: &str, client_id: &str, nonce: &str, now: i64) -> Result<Claims, String> {
    let payload = token.split('.').nth(1).ok_or("The ID token is not a JWT")?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).map_err(|_| "The ID token is damaged")?;
    let c: Value = serde_json::from_slice(&bytes).map_err(|_| "The ID token is damaged")?;
    if c["iss"].as_str() != Some(issuer) {
        return Err(format!("The ID token is from {}, not {issuer}", c["iss"]));
    }
    let aud_ok = match &c["aud"] {
        Value::String(a) => a == client_id,
        Value::Array(a) => a.iter().any(|x| x.as_str() == Some(client_id)),
        _ => false,
    };
    if !aud_ok {
        return Err("The ID token is for another application".into());
    }
    if c["exp"].as_i64().is_none_or(|e| e + 60 < now) {
        return Err("The ID token has expired; sign in again".into());
    }
    if c["nonce"].as_str() != Some(nonce) {
        return Err("The sign-in did not match (nonce); start again".into());
    }
    let email = c["email"].as_str().or(c["preferred_username"].as_str().filter(|u| u.contains('@'))).unwrap_or("").trim().to_lowercase();
    if email.is_empty() {
        return Err("The provider did not share an email address. Add the email scope or claim for this app.".into());
    }
    if c["email_verified"] == Value::Bool(false) {
        return Err(format!("{email} is not verified at the provider"));
    }
    Ok(Claims { email, name: c["name"].as_str().unwrap_or("").trim().to_string() })
}

/// "corp.com, team.org": is this email in one of them?
pub fn domain_allowed(domains: &str, email: &str) -> bool {
    let d = email.rsplit('@').next().unwrap_or("");
    let list: Vec<&str> = domains.split([',', ' ', ';']).map(|x| x.trim().trim_start_matches('@')).filter(|x| !x.is_empty()).collect();
    list.is_empty() || list.iter().any(|x| x.eq_ignore_ascii_case(d))
}

/// GET /api/sso/callback: the provider sends the browser back here.
pub async fn callback(State(st): S, Peer(ip): Peer, headers: HeaderMap, Query(q): Query<Callback>) -> Response {
    if let Some(e) = q.error {
        return fail(&st, &headers, &format!("The provider said: {}", q.error_description.unwrap_or(e)));
    }
    let (Some(code), Some(state)) = (q.code, q.state) else { return fail(&st, &headers, "The sign-in was not finished.") };
    let Some(mut p) = PENDING.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).remove(&state) else {
        return fail(&st, &headers, "This sign-in link has expired or was already used. Start again.");
    };
    let ret = std::mem::take(&mut p.ret);
    let fail = |_: &AppState, _: &HeaderMap, msg: &str| back_to(&ret, &format!("sso_error={}", pct(msg)));
    if now() - p.at > 600 {
        return fail(&st, &headers, "The sign-in took too long. Start again.");
    }
    let cfg = sso(&st);
    let result = async {
        let d = discovery(&cfg).await?;
        let form = vec![
            ("grant_type".to_string(), "authorization_code".to_string()),
            ("code".into(), code),
            ("redirect_uri".into(), redirect_uri(&st, &headers)),
            ("client_id".into(), cfg.client_id.clone()),
            ("client_secret".into(), cfg.client_secret.clone()),
            ("code_verifier".into(), p.verifier),
        ];
        let v = http("POST", &d.token_endpoint, vec![("Accept".into(), "application/json".into())], SendBody::Form(form)).await?;
        let id = v["id_token"].as_str().ok_or("The provider sent no ID token (is the openid scope allowed?)")?;
        let iss = if d.issuer.is_empty() { cfg.issuer.clone() } else { d.issuer.clone() };
        let claims = check_id_token(id, &iss, &cfg.client_id, &p.nonce, now())?;
        if !domain_allowed(&cfg.domains, &claims.email) {
            return Err(format!("{} can't sign in here: only {} accounts can.", claims.email, cfg.domains.trim()));
        }
        Ok::<_, String>(claims)
    }
    .await;
    let claims = match result {
        Ok(c) => c,
        Err(e) => {
            st.audit_as("single sign-on", &ip, "signin.failed", e.chars().take(200).collect::<String>());
            return fail(&st, &headers, &e);
        }
    };
    match account_for(&st, &claims.email, &claims.name, cfg.auto_create).await {
        Ok(user) => {
            st.audit_as(crate::audit::label(&user), &ip, "signin", "single sign-on");
            let once = random_token(24);
            let mut m = DONE.lock().unwrap_or_else(|e| e.into_inner());
            let m = m.get_or_insert_with(HashMap::new);
            let t = now();
            m.retain(|_, (_, at)| t - *at < 120);
            m.insert(once.clone(), (user.id, t));
            back_to(&ret, &format!("sso={once}"))
        }
        Err(e) => fail(&st, &headers, &e),
    }
}

/// The local account for someone the provider or directory vouched for; made when allowed.
async fn account_for(st: &AppState, email: &str, name: &str, create: bool) -> Result<User, String> {
    if let Some((u, _)) = db::user_by_email(&st.conn(), email).map_err(|e| e.to_string())? {
        return Ok(u);
    }
    if !create {
        return Err(format!("{email} has no account on this server. Ask your admin to add you."));
    }
    // no password of its own: a random one nobody knows (they sign in the same way again)
    let pw = random_token(32);
    let hash = crate::api::hash_password_pub(pw).await.map_err(|_| "Could not make the account".to_string())?;
    let name = if name.trim().is_empty() { crate::api::name_from_email_pub(email) } else { name.trim().chars().take(100).collect() };
    let u = db::create_user(&st.conn(), &name, email, &hash, false, false).map_err(|e| e.to_string())?;
    st.audit_as(crate::audit::label(&u), "", "user.signup", "first sign-in");
    Ok(u)
}

#[derive(Deserialize)]
pub struct Exchange {
    code: String,
}

/// POST /api/sso/exchange: the app trades the one-time code from the URL for a session.
pub async fn exchange(State(st): S, Json(b): Json<Exchange>) -> ApiResult<Value> {
    let found = DONE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).remove(&b.code);
    let Some((uid, at)) = found.filter(|(_, at)| now() - at < 120) else {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "This sign-in has expired. Sign in again."));
    };
    let _ = at;
    let user = db::user_by_id(&st.conn(), &uid)?.ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "The account was removed."))?;
    let token = new_session(&st, &user)?;
    Ok(Json(json!({ "token": token, "user": user })))
}

// ---------------- LDAP ----------------

fn ber_len(n: usize) -> Vec<u8> {
    if n < 128 {
        vec![n as u8]
    } else if n < 256 {
        vec![0x81, n as u8]
    } else {
        vec![0x82, (n >> 8) as u8, n as u8]
    }
}

fn tlv(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut v = vec![tag];
    v.extend(ber_len(body.len()));
    v.extend_from_slice(body);
    v
}

/// LDAPMessage { id 1, BindRequest { version 3, name, simple password } }
pub fn bind_request(dn: &str, password: &str) -> Vec<u8> {
    let mut bind = tlv(0x02, &[3]);
    bind.extend(tlv(0x04, dn.as_bytes()));
    bind.extend(tlv(0x80, password.as_bytes()));
    let mut msg = tlv(0x02, &[1]);
    msg.extend(tlv(0x60, &bind));
    tlv(0x30, &msg)
}

/// One BER element at `b[i..]`: (tag, body range end, body start).
fn read_tlv(b: &[u8], i: usize) -> Option<(u8, usize, usize)> {
    let tag = *b.get(i)?;
    let l0 = *b.get(i + 1)? as usize;
    let (len, start) = if l0 < 128 {
        (l0, i + 2)
    } else {
        let n = l0 & 0x7f;
        if n == 0 || n > 4 {
            return None;
        }
        let mut len = 0usize;
        for k in 0..n {
            len = (len << 8) | *b.get(i + 2 + k)? as usize;
        }
        (len, i + 2 + n)
    };
    (start + len <= b.len()).then_some((tag, start + len, start))
}

/// The BindResponse's result code and message, or None if the bytes aren't one (yet).
pub fn bind_result(b: &[u8]) -> Option<(u8, String)> {
    let (t, _end, s) = read_tlv(b, 0)?;
    if t != 0x30 {
        return None;
    }
    let (_, id_end, _) = read_tlv(b, s)?; // message id
    let (op, _, os) = read_tlv(b, id_end)?;
    if op != 0x61 {
        return None;
    }
    let (rt, rend, rs) = read_tlv(b, os)?;
    if rt != 0x0a || rend <= rs {
        return None;
    }
    let code = b[rend - 1];
    // matchedDN, then diagnosticMessage
    let msg = read_tlv(b, rend).and_then(|(_, mend, _)| read_tlv(b, mend)).map(|(_, e, s)| String::from_utf8_lossy(&b[s..e]).to_string()).unwrap_or_default();
    Some((code, msg))
}

/// `{user}@corp.local` with `rahim@corp.com` → `rahim@corp.local`. Characters with a meaning in
/// DNs are escaped (RFC 4514), so a username can't change which entry is bound.
pub fn bind_name(template: &str, login: &str) -> String {
    let esc = |s: &str| {
        let mut o = String::new();
        for (i, c) in s.chars().enumerate() {
            if matches!(c, ',' | '+' | '"' | '\\' | '<' | '>' | ';' | '=' | '\0') || (i == 0 && (c == '#' || c == ' ')) {
                o.push('\\');
            }
            o.push(c);
        }
        o
    };
    let user = login.split('@').next().unwrap_or("");
    template.replace("{user}", &esc(user)).replace("{email}", &esc(login))
}

/// Check a password against the directory with a simple bind.
pub async fn ldap_check(cfg: &LdapConfig, login: &str, password: &str) -> Result<bool, String> {
    // an empty password is an "unauthenticated bind", which many servers accept: never a sign-in
    if password.is_empty() || login.trim().is_empty() {
        return Ok(false);
    }
    let dn = bind_name(&cfg.bind_dn, login.trim());
    let url = cfg.url.clone();
    let insecure = cfg.insecure;
    let req = bind_request(&dn, password);
    tokio::task::spawn_blocking(move || ldap_bind_blocking(&url, insecure, &req)).await.map_err(|e| e.to_string())?
}

fn ldap_bind_blocking(url: &str, insecure: bool, req: &[u8]) -> Result<bool, String> {
    let (tls, rest) = if let Some(r) = url.strip_prefix("ldaps://") { (true, r) } else { (false, url.strip_prefix("ldap://").ok_or("bad ldap url")?) };
    let hostport = rest.split('/').next().unwrap_or("");
    let host = hostport.rsplit_once(':').map(|(h, _)| h).unwrap_or(hostport).trim_matches(['[', ']']).to_string();
    let addr = if hostport.contains(':') && !hostport.ends_with(']') { hostport.to_string() } else { format!("{hostport}:{}", if tls { 636 } else { 389 }) };
    let sock = std::net::TcpStream::connect(&addr).map_err(|e| format!("Can't reach the directory at {addr}: {e}"))?;
    sock.set_read_timeout(Some(std::time::Duration::from_secs(10))).ok();
    sock.set_write_timeout(Some(std::time::Duration::from_secs(10))).ok();
    let exchange = |s: &mut dyn ReadWrite| -> Result<bool, String> {
        s.write_all(req).map_err(|e| e.to_string())?;
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let n = s.read(&mut chunk).map_err(|e| format!("The directory did not answer: {e}"))?;
            if n == 0 {
                return Err("The directory closed the connection".into());
            }
            buf.extend_from_slice(&chunk[..n]);
            if let Some((code, msg)) = bind_result(&buf) {
                return match code {
                    0 => Ok(true),
                    49 => Ok(false), // invalidCredentials
                    c => Err(format!("The directory refused the sign-in (code {c}{})", if msg.is_empty() { String::new() } else { format!(": {msg}") })),
                };
            }
            if buf.len() > 64 * 1024 {
                return Err("The directory's answer was not understood".into());
            }
        }
    };
    if !tls {
        let mut s = sock;
        return exchange(&mut s);
    }
    let config = crate::wsrelay::tls(insecure);
    let name = rustls::pki_types::ServerName::try_from(host).map_err(|_| "bad directory host name".to_string())?;
    let conn = rustls::ClientConnection::new(config, name).map_err(|e| e.to_string())?;
    let mut s = rustls::StreamOwned::new(conn, sock);
    exchange(&mut s)
}

trait ReadWrite: std::io::Read + std::io::Write {}
impl<T: std::io::Read + std::io::Write> ReadWrite for T {}

// ---------------- two-step sign-in (TOTP) ----------------

const B32: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

pub fn base32(bytes: &[u8]) -> String {
    let mut out = String::new();
    let (mut buf, mut bits) = (0u32, 0);
    for &b in bytes {
        buf = (buf << 8) | b as u32;
        bits += 8;
        while bits >= 5 {
            out.push(B32[((buf >> (bits - 5)) & 31) as usize] as char);
            bits -= 5;
        }
    }
    if bits > 0 {
        out.push(B32[((buf << (5 - bits)) & 31) as usize] as char);
    }
    out
}

fn unbase32(s: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let (mut buf, mut bits) = (0u32, 0);
    for c in s.chars().filter(|c| !matches!(c, ' ' | '=' | '-')) {
        let Some(v) = B32.iter().position(|x| *x as char == c.to_ascii_uppercase()) else { continue };
        buf = (buf << 5) | v as u32;
        bits += 5;
        if bits >= 8 {
            out.push((buf >> (bits - 8)) as u8);
            bits -= 8;
        }
    }
    out
}

fn hmac_sha1(key: &[u8], msg: &[u8]) -> [u8; 20] {
    use sha1::Sha1;
    let mut k = [0u8; 64];
    if key.len() > 64 {
        k[..20].copy_from_slice(&Sha1::digest(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha1::new();
    inner.update(k.map(|b| b ^ 0x36));
    inner.update(msg);
    let mut outer = Sha1::new();
    outer.update(k.map(|b| b ^ 0x5c));
    outer.update(inner.finalize());
    outer.finalize().into()
}

/// The 6-digit code for a 30-second step (RFC 6238 with SHA-1, as authenticator apps use).
pub fn totp(secret_b32: &str, step: i64) -> String {
    let h = hmac_sha1(&unbase32(secret_b32), &(step as u64).to_be_bytes());
    let o = (h[19] & 15) as usize;
    let n = (u32::from_be_bytes([h[o], h[o + 1], h[o + 2], h[o + 3]]) & 0x7fff_ffff) % 1_000_000;
    format!("{n:06}")
}

/// The step a code matches (this one, or one before or after for clock drift).
fn code_step(secret: &str, code: &str, at: i64) -> Option<i64> {
    let code: String = code.chars().filter(|c| c.is_ascii_digit()).collect();
    if code.len() != 6 {
        return None;
    }
    let step = at / 30;
    (step - 1..=step + 1).find(|s| totp(secret, *s) == code)
}

fn totp_row(st: &AppState, user_id: &str) -> Option<(String, bool, i64)> {
    st.conn()
        .query_row("SELECT secret, enabled, last_step FROM totp WHERE user_id=?", [user_id], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? == 1, r.get(2)?)))
        .ok()
}

pub fn has_totp(st: &AppState, user_id: &str) -> bool {
    totp_row(st, user_id).is_some_and(|(_, on, _)| on)
}

/// Check a sign-in code; a code works once (the step is remembered).
pub fn check_totp(st: &AppState, user_id: &str, code: &str) -> bool {
    let Some((secret, true, last)) = totp_row(st, user_id) else { return false };
    match code_step(&secret, code, now()) {
        Some(s) if s > last => st.conn().execute("UPDATE totp SET last_step=? WHERE user_id=?", rusqlite::params![s, user_id]).is_ok(),
        _ => false,
    }
}

/// GET /api/me/2fa: on or off.
pub async fn totp_status(State(st): S, AuthUser(u): AuthUser) -> ApiResult<Value> {
    Ok(Json(json!({ "enabled": has_totp(&st, &u.id) })))
}

/// POST /api/me/2fa/setup: a new secret to add to the authenticator app (not on until confirmed).
pub async fn totp_setup(State(st): S, AuthUser(u): AuthUser) -> ApiResult<Value> {
    if has_totp(&st, &u.id) {
        return Err(ApiError::bad("Two-step sign-in is already on. Turn it off first to use a new app."));
    }
    let mut raw = [0u8; 20];
    getrandom::getrandom(&mut raw).map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "random"))?;
    let secret = base32(&raw);
    st.conn().execute(
        "INSERT INTO totp(user_id, secret, enabled, last_step) VALUES(?,?,0,0) ON CONFLICT(user_id) DO UPDATE SET secret=excluded.secret, enabled=0, last_step=0",
        rusqlite::params![u.id, secret],
    )?;
    let uri = format!("otpauth://totp/Apiferry:{}?secret={secret}&issuer=Apiferry", pct(&u.email));
    Ok(Json(json!({ "secret": secret, "uri": uri })))
}

#[derive(Deserialize)]
pub struct Code {
    code: String,
}

/// POST /api/me/2fa/enable: the first code from the app turns it on.
pub async fn totp_enable(State(st): S, AuthUser(u): AuthUser, Json(b): Json<Code>) -> ApiResult<Value> {
    let Some((secret, false, _)) = totp_row(&st, &u.id) else { return Err(ApiError::bad("Start the setup first.")) };
    let Some(step) = code_step(&secret, &b.code, now()) else { return Err(ApiError::bad("That code is not right. Check the app and the clock on this device.")) };
    st.conn().execute("UPDATE totp SET enabled=1, last_step=? WHERE user_id=?", rusqlite::params![step, u.id])?;
    st.audit(&u, "account.2fa", "on");
    Ok(Json(json!({ "enabled": true })))
}

/// POST /api/me/2fa/disable: needs a current code.
pub async fn totp_disable(State(st): S, AuthUser(u): AuthUser, Json(b): Json<Code>) -> ApiResult<Value> {
    if !check_totp(&st, &u.id, &b.code) {
        return Err(ApiError::bad("That code is not right."));
    }
    st.conn().execute("DELETE FROM totp WHERE user_id=?", [&u.id])?;
    st.audit(&u, "account.2fa", "off");
    Ok(Json(json!({ "enabled": false })))
}

/// For admins: switch off someone's two-step sign-in (lost phone).
pub fn admin_reset_totp(st: &AppState, user_id: &str) -> rusqlite::Result<usize> {
    st.conn().execute("DELETE FROM totp WHERE user_id=?", [user_id])
}

/// For the directory sign-in in the password form.
pub async fn ldap_account(st: &AppState, login: &str, password: &str) -> Result<Option<User>, String> {
    let cfg = ldap(st);
    if !cfg.enabled {
        return Ok(None);
    }
    if !ldap_check(&cfg, login, password).await? {
        return Ok(None);
    }
    let login = login.trim().to_lowercase();
    let email = if login.contains('@') { login.clone() } else if cfg.domain.trim().is_empty() { return Err("Sign in with your email address.".into()) } else { format!("{login}@{}", cfg.domain.trim().trim_start_matches('@')) };
    account_for(st, &email, "", cfg.auto_create).await.map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jwt(claims: Value) -> String {
        let e = |v: &Value| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(v.to_string());
        format!("{}.{}.sig", e(&json!({"alg": "RS256"})), e(&claims))
    }

    #[test]
    fn id_token_checks() {
        let ok = json!({"iss": "https://idp", "aud": "app", "exp": 2000, "nonce": "n1", "email": "A@Corp.com", "email_verified": true, "name": "Ana"});
        assert_eq!(check_id_token(&jwt(ok.clone()), "https://idp", "app", "n1", 1000).unwrap(), Claims { email: "a@corp.com".into(), name: "Ana".into() });
        let with = |k: &str, v: Value| {
            let mut c = ok.clone();
            c[k] = v;
            check_id_token(&jwt(c), "https://idp", "app", "n1", 1000)
        };
        assert!(with("iss", json!("https://evil")).is_err());
        assert!(with("aud", json!("other")).is_err());
        assert!(with("aud", json!(["x", "app"])).is_ok());
        assert!(with("exp", json!(100)).is_err());
        assert!(with("nonce", json!("n2")).is_err());
        assert!(with("email_verified", json!(false)).is_err());
        assert!(with("email", Value::Null).is_err());
        assert!(check_id_token("garbage", "https://idp", "app", "n1", 1000).is_err());
    }

    #[test]
    fn domains() {
        assert!(domain_allowed("", "a@x.com"));
        assert!(domain_allowed("corp.com, @team.org", "a@team.org"));
        assert!(!domain_allowed("corp.com", "a@corp.com.evil.io"));
        assert!(!domain_allowed("corp.com", "a@evilcorp.com"));
    }

    #[test]
    fn totp_vectors() {
        // RFC 6238 test secret "12345678901234567890", SHA-1, 8 digits there; the last 6 here
        let secret = base32(b"12345678901234567890");
        assert_eq!(secret, "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ");
        assert_eq!(totp(&secret, 59 / 30), "287082");
        assert_eq!(totp(&secret, 1111111109 / 30), "081804");
        assert_eq!(totp(&secret, 2000000000 / 30), "279037");
        assert_eq!(code_step(&secret, "287 082", 59), Some(1));
        assert_eq!(code_step(&secret, "000000", 59), None);
        assert_eq!(unbase32(&secret), b"12345678901234567890");
    }

    #[test]
    fn ldap_bytes() {
        let r = bind_request("cn=a,dc=x", "pw");
        let mut want = vec![0x30, 0x17, 0x02, 0x01, 0x01, 0x60, 0x12, 0x02, 0x01, 0x03, 0x04, 0x09];
        want.extend(b"cn=a,dc=x");
        want.extend([0x80, 0x02, b'p', b'w']);
        assert_eq!(r, want);
        // BindResponse success / invalidCredentials with a message
        assert_eq!(bind_result(&[0x30, 0x0c, 0x02, 0x01, 0x01, 0x61, 0x07, 0x0a, 0x01, 0x00, 0x04, 0x00, 0x04, 0x00]), Some((0, String::new())));
        assert_eq!(bind_result(&[0x30, 0x0e, 0x02, 0x01, 0x01, 0x61, 0x09, 0x0a, 0x01, 0x31, 0x04, 0x00, 0x04, 0x02, b'n', b'o']), Some((49, "no".into())));
        assert_eq!(bind_result(&[0x30, 0x0e, 0x02]), None);
        assert_eq!(bind_name("uid={user},ou=p,dc=x", "ra,him@corp.com"), "uid=ra\\,him,ou=p,dc=x");
        assert_eq!(bind_name("{user}@corp.local", "rahim"), "rahim@corp.local");
    }
}
