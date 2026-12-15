//! REST API. Every write bumps a revision and broadcasts an Event to everyone in the workspace at once.
use crate::db::{self, now, new_id};
use crate::AppState;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use axum::extract::{FromRequestParts, Path, Query, State};
use axum::http::{request::Parts, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use apiferry_core::*;
use rusqlite::OptionalExtension;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub(crate) type S = State<Arc<AppState>>;
pub type ApiResult<T> = Result<Json<T>, ApiError>;

pub struct ApiError(pub StatusCode, pub Value);

impl ApiError {
    pub fn new(code: StatusCode, msg: impl Into<String>) -> Self {
        ApiError(code, json!({ "error": msg.into() }))
    }
    pub(crate) fn bad(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, msg)
    }
    pub(crate) fn forbidden() -> Self {
        Self::new(StatusCode::FORBIDDEN, "You don't have permission to do that.")
    }
    pub(crate) fn not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, "Not found. It may have been deleted.")
    }
    fn conflict(current: Value) -> Self {
        ApiError(StatusCode::CONFLICT, json!({ "error": "Someone else saved a newer version.", "current": current }))
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(self.1)).into_response()
    }
}

impl From<rusqlite::Error> for ApiError {
    fn from(e: rusqlite::Error) -> Self {
        eprintln!("db error: {e}");
        if let rusqlite::Error::SqliteFailure(f, _) = &e {
            if f.code == rusqlite::ErrorCode::ConstraintViolation {
                return ApiError::new(StatusCode::CONFLICT, "That already exists.");
            }
        }
        ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Database error")
    }
}

pub fn hash_token(token: &str) -> String {
    let d = Sha256::digest(token.as_bytes());
    d.iter().map(|b| format!("{b:02x}")).collect()
}

/// Argon2 is deliberately slow: run it on the blocking pool, not on async workers.
/// Argon2 uses ~19 MB and real CPU per hash: at most a few at once.
static HASH_PERMITS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);

pub fn setup_code() -> String {
    let mut b = [0u8; 5];
    let _ = getrandom::getrandom(&mut b);
    // 8 characters, no look-alikes
    const A: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let n = u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], 0, 0, 0]);
    (0..8).map(|i| A[((n >> (i * 5)) & 31) as usize] as char).collect()
}

/// 2: teams own workspaces.
pub const API_LEVEL: u32 = 2;

const MAX_PASSWORD: usize = 1024;
const LOGIN_WINDOW: i64 = 15 * 60;
const LOGIN_MAX_FAILS: u32 = 10;

fn too_many_attempts(st: &AppState, email: &str) -> bool {
    let m = st.failed_logins.lock().unwrap_or_else(|e| e.into_inner());
    m.get(email).is_some_and(|(n, t)| *n >= LOGIN_MAX_FAILS && now() - t < LOGIN_WINDOW)
}

fn note_login(st: &AppState, email: &str, ok: bool) {
    let mut m = st.failed_logins.lock().unwrap_or_else(|e| e.into_inner());
    if ok {
        m.remove(email);
        return;
    }
    let e = m.entry(email.to_string()).or_insert((0, now()));
    if now() - e.1 >= LOGIN_WINDOW {
        *e = (0, now());
    }
    e.0 += 1;
    if m.len() > 10_000 {
        let t = now();
        m.retain(|_, (_, start)| t - *start < LOGIN_WINDOW);
    }
}

pub(crate) async fn hash_password_async(pw: String) -> Result<String, ApiError> {
    if pw.len() > MAX_PASSWORD {
        return Err(ApiError::bad("That password is too long."));
    }
    let _permit = HASH_PERMITS.acquire().await;
    tokio::task::spawn_blocking(move || hash_password(&pw))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "hash task failed"))?
}

async fn check_password_async(pw: String, hash: String) -> bool {
    if pw.len() > MAX_PASSWORD {
        return false;
    }
    let _permit = HASH_PERMITS.acquire().await;
    tokio::task::spawn_blocking(move || check_password(&pw, &hash)).await.unwrap_or(false)
}

pub(crate) fn hash_password(pw: &str) -> Result<String, ApiError> {
    let mut raw = [0u8; 16];
    getrandom::getrandom(&mut raw).map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "random"))?;
    let salt = SaltString::encode_b64(&raw).map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "salt"))?;
    Argon2::default()
        .hash_password(pw.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not hash password"))
}

fn check_password(pw: &str, hash: &str) -> bool {
    PasswordHash::new(hash).map(|h| Argon2::default().verify_password(pw.as_bytes(), &h).is_ok()).unwrap_or(false)
}

/// The signed-in user (from `Authorization: Bearer <token>`).
pub struct AuthUser(pub User);

impl FromRequestParts<Arc<AppState>> for AuthUser {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, state: &Arc<AppState>) -> Result<Self, Self::Rejection> {
        let token = parts
            .headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "Please sign in."))?;
        user_for_token(state, token).map(AuthUser).ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "Your session has expired. Please sign in again."))
    }
}

pub fn user_for_token(state: &AppState, token: &str) -> Option<User> {
    let c = state.conn();
    db::session_user(&c, &hash_token(token)).ok().flatten()
}

/// The user's role in a workspace. "Not found" when they can't open it, so ids don't leak.
pub(crate) fn role(state: &AppState, workspace_id: &str, user: &User) -> Result<Role, ApiError> {
    let c = state.conn();
    db::role_in(&c, workspace_id, &user.id)?.ok_or_else(ApiError::not_found)
}

pub(crate) fn need_edit(state: &AppState, workspace_id: &str, user: &User) -> Result<(), ApiError> {
    if role(state, workspace_id, user)?.can_edit() {
        Ok(())
    } else {
        Err(ApiError::forbidden())
    }
}

fn need_manage(state: &AppState, workspace_id: &str, user: &User) -> Result<Role, ApiError> {
    let r = role(state, workspace_id, user)?;
    if r.can_manage() {
        Ok(r)
    } else {
        Err(ApiError::forbidden())
    }
}

fn team_role(state: &AppState, team_id: &str, user: &User) -> Result<Role, ApiError> {
    let c = state.conn();
    db::team_role(&c, team_id, &user.id)?.ok_or_else(ApiError::not_found)
}

fn need_team_manage(state: &AppState, team_id: &str, user: &User) -> Result<Role, ApiError> {
    let r = team_role(state, team_id, user)?;
    if r.can_manage() {
        Ok(r)
    } else {
        Err(ApiError::forbidden())
    }
}

fn clean_name(s: &str, what: &str) -> Result<String, ApiError> {
    let s = s.trim();
    if s.is_empty() {
        return Err(ApiError::bad(format!("{what} can't be empty.")));
    }
    Ok(s.chars().take(200).collect())
}

// ---------------- auth ----------------

#[derive(Deserialize)]
pub struct Register {
    name: String,
    email: String,
    password: String,
    /// Required for the very first account (printed by the server on first run).
    #[serde(default)]
    setup_code: String,
}

#[derive(Deserialize)]
pub struct Login {
    email: String,
    password: String,
    /// The authenticator app's code, when the person turned two-step sign-in on.
    #[serde(default)]
    code: String,
}

pub(crate) fn new_session(state: &AppState, user: &User) -> Result<String, ApiError> {
    let mut b = [0u8; 32];
    getrandom::getrandom(&mut b).map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "random"))?;
    let token: String = b.iter().map(|x| format!("{x:02x}")).collect();
    let c = state.conn();
    c.execute(
        "INSERT INTO sessions(token_hash,user_id,created_at,last_seen) VALUES(?,?,?,?)",
        rusqlite::params![hash_token(&token), user.id, now(), now()],
    )?;
    Ok(token)
}

pub(crate) fn validate_account(name: &str, email: &str, password: &str) -> Result<(String, String), ApiError> {
    let name = clean_name(name, "Name")?;
    let email = email.trim().to_lowercase();
    if !email.contains('@') || email.len() > 200 {
        return Err(ApiError::bad("Enter a valid email address."));
    }
    if password.chars().count() < 8 {
        return Err(ApiError::bad("Password must be at least 8 characters."));
    }
    Ok((name, email))
}

/// Whether a request comes from the server PC itself, directly (not through a proxy that
/// would make everyone look local).
pub struct Local(pub bool);

impl<S2: Send + Sync> FromRequestParts<S2> for Local {
    type Rejection = std::convert::Infallible;
    async fn from_request_parts(parts: &mut Parts, _: &S2) -> Result<Self, Self::Rejection> {
        let peer = parts.extensions.get::<axum::extract::ConnectInfo<std::net::SocketAddr>>().map(|c| c.0.ip());
        let proxied = ["x-forwarded-for", "forwarded", "x-real-ip"].iter().any(|h| parts.headers.contains_key(*h));
        Ok(Local(peer.is_some_and(|ip| ip.is_loopback()) && !proxied))
    }
}

/// The client's address for the audit log: the proxy's X-Forwarded-For when the request came
/// through one on this machine, otherwise the connection's own.
pub struct Peer(pub String);

impl<S2: Send + Sync> FromRequestParts<S2> for Peer {
    type Rejection = std::convert::Infallible;
    async fn from_request_parts(parts: &mut Parts, _: &S2) -> Result<Self, Self::Rejection> {
        let peer = parts.extensions.get::<axum::extract::ConnectInfo<std::net::SocketAddr>>().map(|c| c.0.ip());
        let fwd = parts.headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()).and_then(|v| v.split(',').next()).map(|v| v.trim().to_string());
        Ok(Peer(match (peer, fwd) {
            (Some(ip), Some(f)) if ip.is_loopback() && !f.is_empty() => f.chars().take(45).collect(),
            (Some(ip), _) => ip.to_string(),
            _ => String::new(),
        }))
    }
}

pub async fn server_info(State(st): S, Local(local): Local) -> ApiResult<Value> {
    let users = st.conn().query_row("SELECT COUNT(*) FROM users", [], |r| r.get::<_, i64>(0))?;
    Ok(Json(json!({
        "name": "Apiferry",
        "version": env!("CARGO_PKG_VERSION"),
        // Bumped when the API changes shape, so an app from another release can say so.
        "api": API_LEVEL,
        "needs_setup": users == 0,
        // opened on the server PC itself: the setup code isn't needed
        "setup_here": users == 0 && local,
        "signup_open": users == 0 || st.allow_signup,
        "team_url": st.team_url,
        // single sign-on button, directory sign-in, whether passwords still work
        "signin": crate::signin::info(&st),
    })))
}

pub async fn register(State(st): S, Local(local): Local, Peer(ip): Peer, Json(b): Json<Register>) -> ApiResult<Value> {
    let (name, email) = validate_account(&b.name, &b.email, &b.password)?;
    // Check before the (expensive) hash, so a closed server does no work for strangers.
    let first = db::user_count(&st.conn())? == 0;
    if first {
        let expected = st.setup_code.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(code) = expected.filter(|_| !local) {
            if !b.setup_code.trim().eq_ignore_ascii_case(&code) {
                return Err(ApiError::new(StatusCode::FORBIDDEN, "Wrong setup code. On the server PC, run: apiferry-server --setup-code (or open Apiferry there as http://localhost:8080, where no code is needed)."));
            }
        }
    } else if !st.allow_signup {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "Sign-up is closed. Ask your admin for an invite link."));
    }
    let hash = hash_password_async(b.password.clone()).await?;
    let user = {
        let c = st.conn();
        let first = db::user_count(&c)? == 0;
        if !first && !st.allow_signup {
            return Err(ApiError::new(StatusCode::FORBIDDEN, "Sign-up is closed. Ask your admin to create an account for you."));
        }
        let u = db::create_user(&c, &name, &email, &hash, first, false)?;
        if first {
            // used: the code (and its file) are no longer needed
            *st.setup_code.lock().unwrap_or_else(|e| e.into_inner()) = None;
            if let Some(f) = &st.setup_file {
                let _ = std::fs::remove_file(f);
            }
        }
        u
    };
    st.audit_as(crate::audit::label(&user), &ip, if user.is_admin { "server.setup" } else { "user.signup" }, "");
    let token = new_session(&st, &user)?;
    Ok(Json(json!({ "token": token, "user": user })))
}

pub async fn login(State(st): S, Peer(ip): Peer, Json(b): Json<Login>) -> ApiResult<Value> {
    let email = b.email.trim().to_lowercase();
    if too_many_attempts(&st, &email) {
        st.audit_as(email.chars().take(120).collect::<String>(), &ip, "signin.blocked", "too many failed sign-ins");
        return Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, "Too many failed sign-ins. Wait 15 minutes and try again."));
    }
    let found = db::user_by_email(&st.conn(), &email)?;
    // verify even when the user is missing, so timing does not reveal which emails exist
    let dummy = "$argon2id$v=19$m=19456,t=2,p=1$c29tZXNhbHRzb21lc2FsdA$2GbBlG9oLPnZWkG2nqRQqxFJ3EGB5m4sY1n5aRrGXNo";
    let ok = check_password_async(b.password.clone(), found.as_ref().map(|(_, h)| h.clone()).unwrap_or_else(|| dummy.to_string())).await;
    // the company directory, when the password isn't this server's own
    let found = match (ok, &found) {
        (true, _) => found.map(|(u, _)| u),
        _ => match crate::signin::ldap_account(&st, &email, &b.password).await {
            Ok(Some(u)) => {
                st.audit_as(crate::audit::label(&u), &ip, "signin.directory", "");
                Some(u)
            }
            Ok(None) => None,
            Err(e) => {
                note_login(&st, &email, false);
                return Err(ApiError::new(StatusCode::UNAUTHORIZED, e));
            }
        },
    };
    let ok = found.is_some();
    let sso = crate::signin::sso(&st);
    if let Some(user) = found.as_ref().filter(|u| ok && sso.enabled && !sso.allow_password && !u.is_admin) {
        st.audit_as(crate::audit::label(user), &ip, "signin.failed", "password sign-in is off");
        let name = if sso.name.trim().is_empty() { "single sign-on" } else { sso.name.trim() };
        return Err(ApiError::new(StatusCode::FORBIDDEN, format!("This server uses {name}. Use the \"Sign in with {name}\" button.")));
    }
    // two-step sign-in: the password was right, now the code
    if let Some(user) = found.as_ref().filter(|u| ok && crate::signin::has_totp(&st, &u.id)) {
        if b.code.trim().is_empty() {
            return Err(ApiError(StatusCode::UNAUTHORIZED, json!({ "error": "Enter the 6-digit code from your authenticator app.", "need_code": true })));
        }
        if !crate::signin::check_totp(&st, &user.id, &b.code) {
            note_login(&st, &email, false);
            st.audit_as(crate::audit::label(user), &ip, "signin.failed", "wrong two-step code");
            return Err(ApiError(StatusCode::UNAUTHORIZED, json!({ "error": "That code is not right (or was already used). Wait for the next one.", "need_code": true })));
        }
    }
    match found {
        Some(user) if ok => {
            note_login(&st, &email, true);
            st.audit_as(crate::audit::label(&user), &ip, "signin", "");
            let token = new_session(&st, &user)?;
            Ok(Json(json!({ "token": token, "user": user })))
        }
        _ => {
            note_login(&st, &email, false);
            st.audit_as(email.chars().take(120).collect::<String>(), &ip, "signin.failed", "wrong email or password");
            Err(ApiError::new(StatusCode::UNAUTHORIZED, "Wrong email or password."))
        }
    }
}

pub async fn logout(State(st): S, parts: axum::http::HeaderMap) -> ApiResult<Value> {
    if let Some(t) = parts.get("authorization").and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")) {
        st.conn().execute("DELETE FROM sessions WHERE token_hash=?", [hash_token(t)])?;
    }
    Ok(Json(json!({ "ok": true })))
}

pub async fn me(State(st): S, AuthUser(u): AuthUser) -> ApiResult<Me> {
    let (workspaces, teams, must_change) = {
        let c = st.conn();
        (db::workspaces_of(&c, &u.id)?, db::teams_of(&c, &u.id)?, db::must_change(&c, &u.id)?)
    };
    // no team yet: the admins get a request to add them (admins can make their own). Someone
    // added by an admin asks once they've chosen their own password, so the request means they
    // really signed in.
    let waiting_for_team = if teams.is_empty() && !u.is_admin && !must_change {
        crate::reset::ask_access(&st, &u)
    } else {
        if !teams.is_empty() || u.is_admin {
            crate::reset::access_granted(&st, &u.id);
        }
        false
    };
    Ok(Json(Me { user: u, workspaces, teams, notices: st.notices_on(), must_change, waiting_for_team }))
}

#[derive(Deserialize)]
pub struct UpdateMe {
    name: String,
}

/// Change your own name.
pub async fn update_me(State(st): S, AuthUser(u): AuthUser, Json(b): Json<UpdateMe>) -> ApiResult<User> {
    let name = clean_name(&b.name, "Name")?;
    st.conn().execute("UPDATE users SET name=? WHERE id=?", [name.clone(), u.id.clone()])?;
    // the same person's other windows pick up the new name
    st.emit(Event::TeamsChanged { user_ids: vec![u.id.clone()] });
    Ok(Json(User { name, ..u }))
}

#[derive(Deserialize)]
pub struct ChangePassword {
    current: String,
    new: String,
}

pub async fn change_password(State(st): S, AuthUser(u): AuthUser, headers: axum::http::HeaderMap, Json(b): Json<ChangePassword>) -> ApiResult<Value> {
    let (_, hash) = db::user_by_email(&st.conn(), &u.email)?.ok_or_else(ApiError::not_found)?;
    if !check_password_async(b.current.clone(), hash).await {
        return Err(ApiError::bad("Current password is wrong."));
    }
    // (otherwise "choose your own" could be answered with the one that was handed over)
    if b.new == b.current {
        return Err(ApiError::bad("Choose a password different from the current one."));
    }
    validate_account(&u.name, &u.email, &b.new)?;
    let h = hash_password_async(b.new.clone()).await?;
    let c = st.conn();
    let was_temporary = db::must_change(&c, &u.id)?;
    c.execute("UPDATE users SET pw_hash=?, must_change=0 WHERE id=?", [h, u.id.clone()])?;
    // Sign out everywhere else (a stolen session must not survive a password change).
    if let Some(t) = headers.get("authorization").and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")) {
        c.execute("DELETE FROM sessions WHERE user_id=? AND token_hash<>?", [u.id.clone(), hash_token(t)])?;
    }
    if was_temporary {
        // Whoever handed over the temporary password could have signed in with it. Nothing
        // they made then may keep working as this person.
        c.execute("DELETE FROM api_tokens WHERE user_id=?", [u.id.clone()])?;
    }
    st.audit(&u, "password.change", "");
    Ok(Json(json!({ "ok": true })))
}

// ---------------- admin: users ----------------

pub(crate) fn need_admin(u: &User) -> Result<(), ApiError> {
    if u.is_admin {
        Ok(())
    } else {
        Err(ApiError::forbidden())
    }
}

pub async fn admin_users(State(st): S, AuthUser(u): AuthUser) -> ApiResult<Vec<Value>> {
    need_admin(&u)?;
    let c = st.conn();
    let users = db::list_users(&c)?;
    // "invited": added, hasn't signed in and chosen a password yet; "waiting": signed in, asking to
    // join a team (Requests). Either way not in any team, so nobody sees them in chat or Members.
    let mut q = c.prepare(
        "SELECT u.id, CASE WHEN u.must_change=1 THEN 'invited' ELSE 'waiting' END FROM users u
         WHERE u.is_admin=0 AND NOT EXISTS(SELECT 1 FROM team_members m WHERE m.user_id=u.id)
           AND (u.must_change=1 OR EXISTS(SELECT 1 FROM access_requests a WHERE a.user_id=u.id AND a.status='pending'))",
    )?;
    let status: std::collections::HashMap<String, String> =
        q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
    Ok(Json(
        users
            .into_iter()
            .map(|x| {
                let mut v = json!(x);
                if let Some(s) = status.get(&x.id) {
                    v["status"] = json!(s);
                }
                v
            })
            .collect(),
    ))
}

#[derive(Deserialize)]
pub struct NewUser {
    /// Left out: taken from the email address.
    #[serde(default)]
    name: String,
    email: String,
    /// Left out: the server makes a temporary one and returns it, once, as `temp_password`.
    #[serde(default)]
    password: String,
    #[serde(default)]
    is_admin: bool,
}

pub async fn admin_create_user(State(st): S, AuthUser(u): AuthUser, Json(b): Json<NewUser>) -> ApiResult<Value> {
    need_admin(&u)?;
    let (user, temp) = create_account(&st, &b.name, &b.email, &b.password, b.is_admin).await?;
    st.audit(&u, "user.create", format!("{}{}", crate::audit::label(&user), if b.is_admin { " as server admin" } else { "" }));
    let mut v = json!(user);
    v["temp_password"] = json!(temp);
    Ok(Json(v))
}

/// An account made for someone else. With no password given, a temporary one is generated
/// and returned to pass on. Either way the person is asked to set their own at first sign-in.
async fn create_account(st: &AppState, name: &str, email: &str, password: &str, is_admin: bool) -> Result<(User, Option<String>), ApiError> {
    let temp = if password.is_empty() { Some(temp_password()?) } else { None };
    let password = temp.clone().unwrap_or_else(|| password.to_string());
    let name = if name.trim().is_empty() { name_from_email(email) } else { name.to_string() };
    let (name, email) = validate_account(&name, email, &password)?;
    // checked before the (slow) hash; the UNIQUE column settles a race
    if db::user_by_email(&st.conn(), &email)?.is_some() {
        return Err(ApiError::new(StatusCode::CONFLICT, "That email already has an account."));
    }
    let hash = hash_password_async(password).await?;
    let user = db::create_user(&st.conn(), &name, &email, &hash, is_admin, true)?;
    Ok((user, temp))
}

/// 12 characters without look-alikes (about 69 bits): easy to read out or paste once.
pub(crate) fn temp_password() -> Result<String, ApiError> {
    const A: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnpqrstuvwxyz23456789";
    let mut out = String::with_capacity(12);
    let mut buf = [0u8; 32];
    while out.len() < 12 {
        getrandom::getrandom(&mut buf).map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "random"))?;
        let need = 12 - out.len();
        // rejection sampling: every character stays equally likely
        let fair = 256 - 256 % A.len();
        out.extend(buf.iter().filter(|b| (**b as usize) < fair).map(|b| A[*b as usize % A.len()] as char).take(need));
    }
    Ok(out)
}

/// "rahim.uddin@example.com" becomes "Rahim Uddin": a sensible name until the person sets their own.
fn name_from_email(email: &str) -> String {
    let local = email.trim().split('@').next().unwrap_or("").split('+').next().unwrap_or("");
    let words: Vec<String> = local
        .split(|c: char| matches!(c, '.' | '_' | '-') || c.is_whitespace())
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut cs = w.chars();
            cs.next().map(|f| f.to_uppercase().chain(cs).collect()).unwrap_or_default()
        })
        .collect();
    if words.is_empty() {
        "New member".into()
    } else {
        words.join(" ")
    }
}

#[derive(Deserialize)]
pub struct UpdateUser {
    name: Option<String>,
    password: Option<String>,
    is_admin: Option<bool>,
}

pub async fn admin_update_user(State(st): S, AuthUser(u): AuthUser, headers: axum::http::HeaderMap, Path(id): Path<String>, Json(b): Json<UpdateUser>) -> ApiResult<Value> {
    need_admin(&u)?;
    // everything is checked before anything is changed
    if b.is_admin == Some(false) && id == u.id {
        return Err(ApiError::bad("You can't remove your own admin rights."));
    }
    let name = match &b.name {
        Some(n) => Some(clean_name(n, "Name")?),
        None => None,
    };
    let new_hash = match &b.password {
        Some(p) => {
            if p.chars().count() < 8 {
                return Err(ApiError::bad("Password must be at least 8 characters."));
            }
            Some(hash_password_async(p.clone()).await?)
        }
        None => None,
    };
    let c = st.conn();
    let tx = c.unchecked_transaction()?;
    db::user_by_id(&tx, &id)?.ok_or_else(ApiError::not_found)?;
    if let Some(n) = name {
        tx.execute("UPDATE users SET name=? WHERE id=?", [n, id.clone()])?;
    }
    if let Some(h) = new_hash {
        // a password chosen by someone else is temporary: the person sets their own next
        tx.execute("UPDATE users SET pw_hash=?1, must_change=?2 WHERE id=?3", rusqlite::params![h, (id != u.id) as i64, id])?;
        if id == u.id {
            // their own: as in Account, every other session ends and the one in use stays
            let mine = headers.get("authorization").and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).map(hash_token).unwrap_or_default();
            tx.execute("DELETE FROM sessions WHERE user_id=? AND token_hash<>?", [id.clone(), mine])?;
        } else {
            // a reset is also how a taken-over account is recovered: sessions and API tokens go
            tx.execute("DELETE FROM sessions WHERE user_id=?", [id.clone()])?;
            tx.execute("DELETE FROM api_tokens WHERE user_id=?", [id.clone()])?;
        }
    }
    if let Some(a) = b.is_admin {
        tx.execute("UPDATE users SET is_admin=? WHERE id=?", rusqlite::params![a as i64, id])?;
    }
    tx.commit()?;
    let mut what: Vec<&str> = vec![];
    if b.name.is_some() { what.push("name") }
    if b.password.is_some() { what.push("password reset") }
    if let Some(a) = b.is_admin { what.push(if a { "made server admin" } else { "server admin removed" }) }
    st.audit(&u, "user.update", format!("user:{id} ({})", what.join(", ")));
    Ok(Json(json!({ "ok": true })))
}

/// An admin turns off someone's two-step sign-in (a lost phone).
pub async fn admin_reset_2fa(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>) -> ApiResult<Value> {
    need_admin(&u)?;
    let target = db::user_by_id(&st.conn(), &id)?.ok_or_else(ApiError::not_found)?;
    crate::signin::admin_reset_totp(&st, &id)?;
    st.audit(&u, "account.2fa", format!("off for {}", crate::audit::label(&target)));
    Ok(Json(json!({ "ok": true })))
}

pub(crate) async fn hash_password_pub(pw: String) -> Result<String, ApiError> {
    hash_password_async(pw).await
}

pub(crate) fn name_from_email_pub(email: &str) -> String {
    name_from_email(email)
}

pub async fn admin_delete_user(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>) -> ApiResult<Value> {
    need_admin(&u)?;
    if id == u.id {
        return Err(ApiError::bad("You can't delete your own account."));
    }
    let c = st.conn();
    let gone = db::user_by_id(&c, &id)?.ok_or_else(ApiError::not_found)?;
    let sole_owner: i64 = c.query_row(
        "SELECT COUNT(*) FROM team_members m
         WHERE m.user_id=?1 AND m.role='owner'
           AND (SELECT COUNT(*) FROM team_members o WHERE o.team_id=m.team_id AND o.role='owner') = 1
           AND (SELECT COUNT(*) FROM team_members o WHERE o.team_id=m.team_id) > 1",
        [id.clone()],
        |r| r.get(0),
    )?;
    if sole_owner > 0 {
        return Err(ApiError::bad("This user is the only owner of a team. Make someone else owner of that team first."));
    }
    let tx = c.unchecked_transaction()?;
    // a team with nobody else in it, and their personal workspaces, go with them
    tx.execute(
        "DELETE FROM teams WHERE id IN (SELECT team_id FROM team_members WHERE user_id=?1)
           AND (SELECT COUNT(*) FROM team_members o WHERE o.team_id=teams.id) = 1",
        [id.clone()],
    )?;
    tx.execute(
        "DELETE FROM workspaces WHERE team_id IS NULL AND id IN (SELECT workspace_id FROM workspace_members WHERE user_id=?)",
        [id.clone()],
    )?;
    tx.execute("DELETE FROM users WHERE id=?", [id.clone()])?;
    crate::chat::forget_gone(&tx)?;
    tx.commit()?;
    drop(c);
    st.audit(&u, "user.delete", crate::audit::label(&gone));
    st.emit(Event::TeamsChanged { user_ids: vec![id] });
    Ok(Json(json!({ "ok": true })))
}

// ---------------- server-wide switches ----------------

#[derive(Deserialize)]
pub struct ServerSettings {
    notices: Option<bool>,
}

/// Admins only. Everyone connected hears about a change at once.
pub async fn admin_update_settings(State(st): S, AuthUser(u): AuthUser, Json(b): Json<ServerSettings>) -> ApiResult<Value> {
    need_admin(&u)?;
    if let Some(on) = b.notices {
        db::set_setting(&st.conn(), "notices", if on { "1" } else { "0" })?;
        st.notices.store(on, Ordering::Relaxed);
        st.emit(Event::ServerSettings { notices: on });
        st.audit(&u, "server.settings", format!("team updates {}", if on { "on" } else { "off" }));
    }
    Ok(Json(json!({ "notices": st.notices_on() })))
}

// ---------------- teams ----------------

#[derive(Deserialize)]
pub struct TeamName {
    name: String,
}

/// A new team, with a first workspace open to everyone in it.
pub async fn create_team(State(st): S, AuthUser(u): AuthUser, Json(b): Json<TeamName>) -> ApiResult<Value> {
    if !u.is_admin && !st.users_create_teams {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "Only admins can create teams on this server."));
    }
    let name = clean_name(&b.name, "Team name")?;
    let (tid, wid) = {
        let c = st.conn();
        let tx = c.unchecked_transaction()?;
        let tid = new_id();
        tx.execute("INSERT INTO teams(id,name,created_at) VALUES(?,?,?)", rusqlite::params![tid, name, now()])?;
        tx.execute("INSERT INTO team_members(team_id,user_id,role) VALUES(?,?,'owner')", [tid.clone(), u.id.clone()])?;
        let wid = db::create_workspace(&tx, &name, Some(&tid), false, None)?;
        tx.commit()?;
        (tid, wid)
    };
    st.emit(Event::TeamsChanged { user_ids: vec![u.id.clone()] });
    Ok(Json(json!({
        "team": TeamInfo { id: tid.clone(), name: name.clone(), role: Role::Owner },
        "workspace": WorkspaceInfo { id: wid, name, role: Role::Owner, team_id: Some(tid), private: false },
    })))
}

pub async fn rename_team(State(st): S, AuthUser(u): AuthUser, Path(tid): Path<String>, Json(b): Json<TeamName>) -> ApiResult<Value> {
    need_team_manage(&st, &tid, &u)?;
    let name = clean_name(&b.name, "Team name")?;
    let ids = {
        let c = st.conn();
        c.execute("UPDATE teams SET name=? WHERE id=?", [name, tid.clone()])?;
        db::team_user_ids(&c, &tid)?
    };
    st.emit(Event::TeamsChanged { user_ids: ids });
    st.audit(&u, "team.rename", format!("team:{tid}"));
    Ok(Json(json!({ "ok": true })))
}

/// Deleting a team deletes its workspaces and everything in them.
pub async fn delete_team(State(st): S, AuthUser(u): AuthUser, Path(tid): Path<String>) -> ApiResult<Value> {
    if team_role(&st, &tid, &u)? != Role::Owner {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "Only the team owner can delete a team."));
    }
    let ids = {
        let c = st.conn();
        let name = db::team_name(&c, &tid)?.ok_or_else(ApiError::not_found)?;
        let ids = db::team_user_ids(&c, &tid)?;
        c.execute("DELETE FROM teams WHERE id=?", [tid.clone()])?;
        crate::chat::forget_gone(&c)?;
        st.audit(&u, "team.delete", format!("\"{name}\" and its workspaces"));
        ids
    };
    st.emit(Event::TeamsChanged { user_ids: ids });
    Ok(Json(json!({ "ok": true })))
}

pub async fn team_members(State(st): S, AuthUser(u): AuthUser, Path(tid): Path<String>) -> ApiResult<Vec<Member>> {
    team_role(&st, &tid, &u)?;
    Ok(Json(db::team_members(&st.conn(), &tid)?))
}

#[derive(Deserialize)]
pub struct AddMember {
    email: String,
    role: Role,
    /// For an email with no account yet (otherwise taken from the address).
    #[serde(default)]
    name: String,
}

/// Add someone by email. If the email has no account yet, one is created with a temporary
/// password, returned once as `temp_password` for the admin to pass on.
pub async fn add_member(State(st): S, AuthUser(u): AuthUser, Path(tid): Path<String>, Json(b): Json<AddMember>) -> ApiResult<Value> {
    let my = need_team_manage(&st, &tid, &u)?;
    if b.role > my {
        return Err(ApiError::forbidden());
    }
    let email = b.email.trim().to_lowercase();
    // No account for that email yet. A server admin may make one, with a temporary password
    // to pass on. Everyone else sends an invite link, where the newcomer chooses their own:
    // otherwise any team owner could make accounts for other people's addresses and keep
    // the key to whatever those addresses are given later.
    let newcomer = if db::user_by_email(&st.conn(), &email)?.is_some() {
        None
    } else {
        if !u.is_admin {
            return Err(ApiError::new(
                StatusCode::NOT_FOUND,
                "No account with that email yet. Send them an invite link (they choose their own password), or ask a server admin to create the account.",
            ));
        }
        let temp = temp_password()?;
        let name = if b.name.trim().is_empty() { name_from_email(&email) } else { b.name.clone() };
        let (name, email) = validate_account(&name, &email, &temp)?;
        // (slow, so before the lock)
        let hash = hash_password_async(temp.clone()).await?;
        Some((name, email, hash, temp))
    };
    // One step: the account is never left behind without its place in the team.
    let (target, temp, ids) = {
        let c = st.conn();
        let tx = c.unchecked_transaction()?;
        // read again: the hash took a moment, and this person's own role may have changed
        let my = db::team_role(&tx, &tid, &u.id)?.filter(|r| r.can_manage() && b.role <= *r).ok_or_else(ApiError::forbidden)?;
        let (target, temp) = match (db::user_by_email(&tx, &email)?, newcomer) {
            (Some((t, _)), _) => (t, None),
            (None, Some((name, email, hash, temp))) => (db::insert_user(&tx, &name, &email, &hash, false, true)?, Some(temp)),
            (None, None) => return Err(ApiError::not_found()),
        };
        if let Some(cur) = db::team_role(&tx, &tid, &target.id)? {
            if cur > my {
                return Err(ApiError::forbidden());
            }
            if cur == Role::Owner && b.role != Role::Owner && owners(&tx, &tid)? <= 1 {
                return Err(ApiError::bad("A team needs at least one owner."));
            }
        }
        tx.execute(
            "INSERT INTO team_members(team_id,user_id,role) VALUES(?1,?2,?3) ON CONFLICT(team_id,user_id) DO UPDATE SET role=?3",
            [tid.clone(), target.id.clone(), b.role.as_str().into()],
        )?;
        // an admin's own decision: whatever happened before, this person belongs again
        db::forget_left(&tx, &tid, &target.id)?;
        db::drop_invites_beyond(&tx, &tid, &target.id, Some(b.role))?;
        let ids = db::team_user_ids(&tx, &tid)?;
        tx.commit()?;
        (target, temp, ids)
    };
    st.emit(Event::TeamsChanged { user_ids: ids });
    crate::reset::access_granted(&st, &target.id);
    st.audit(&u, "member.add", format!("{} as {} to team:{tid}{}", crate::audit::label(&target), b.role.as_str(), if temp.is_some() { " (new account)" } else { "" }));
    Ok(Json(json!({ "ok": true, "user": target, "created": temp.is_some(), "temp_password": temp })))
}

#[derive(Deserialize)]
pub struct SetRole {
    role: Role,
}

fn owners(c: &rusqlite::Connection, tid: &str) -> rusqlite::Result<i64> {
    c.query_row("SELECT COUNT(*) FROM team_members WHERE team_id=? AND role='owner'", [tid], |r| r.get(0))
}

pub async fn set_member_role(
    State(st): S,
    AuthUser(u): AuthUser,
    Path((tid, uid)): Path<(String, String)>,
    Json(b): Json<SetRole>,
) -> ApiResult<Value> {
    let my = need_team_manage(&st, &tid, &u)?;
    let ids = {
        let c = st.conn();
        let cur = db::team_role(&c, &tid, &uid)?.ok_or_else(ApiError::not_found)?;
        if b.role > my || cur > my {
            return Err(ApiError::forbidden());
        }
        if cur == Role::Owner && b.role != Role::Owner && owners(&c, &tid)? <= 1 {
            return Err(ApiError::bad("A team needs at least one owner."));
        }
        c.execute("UPDATE team_members SET role=? WHERE team_id=? AND user_id=?", [b.role.as_str().to_string(), tid.clone(), uid.clone()])?;
        db::drop_invites_beyond(&c, &tid, &uid, Some(b.role))?;
        db::team_user_ids(&c, &tid)?
    };
    st.emit(Event::TeamsChanged { user_ids: ids });
    st.audit(&u, "member.role", format!("user:{uid} is now {} in team:{tid}", b.role.as_str()));
    Ok(Json(json!({ "ok": true })))
}

/// Remove someone from the team, or leave it yourself. They lose its workspaces too.
pub async fn remove_member(State(st): S, AuthUser(u): AuthUser, Path((tid, uid)): Path<(String, String)>) -> ApiResult<Value> {
    let leaving = uid == u.id;
    let my = if leaving { team_role(&st, &tid, &u)? } else { need_team_manage(&st, &tid, &u)? };
    let mut ids = {
        let c = st.conn();
        let cur = db::team_role(&c, &tid, &uid)?.ok_or_else(ApiError::not_found)?;
        if !leaving && cur > my {
            return Err(ApiError::forbidden());
        }
        if cur == Role::Owner && owners(&c, &tid)? <= 1 {
            return Err(ApiError::bad("A team needs at least one owner. Make someone else owner first."));
        }
        let tx = c.unchecked_transaction()?;
        tx.execute("DELETE FROM team_members WHERE team_id=? AND user_id=?", [tid.clone(), uid.clone()])?;
        tx.execute(
            "DELETE FROM workspace_members WHERE user_id=?1 AND workspace_id IN (SELECT id FROM workspaces WHERE team_id=?2)",
            [uid.clone(), tid.clone()],
        )?;
        // Out means out: no invite link brings them back (an admin adds them again), and
        // the links they made stop working.
        db::mark_left(&tx, &tid, &uid)?;
        db::drop_invites_beyond(&tx, &tid, &uid, None)?;
        tx.commit()?;
        db::team_user_ids(&c, &tid)?
    };
    st.audit(&u, if leaving { "member.leave" } else { "member.remove" }, format!("user:{uid} from team:{tid}"));
    ids.push(uid);
    st.emit(Event::TeamsChanged { user_ids: ids });
    Ok(Json(json!({ "ok": true })))
}

// ---------------- workspaces ----------------

#[derive(Deserialize)]
pub struct NewWorkspace {
    name: String,
    /// Left out: a personal workspace.
    #[serde(default)]
    team_id: Option<String>,
    /// In a team: only for the people added to it.
    #[serde(default)]
    private: bool,
}

pub async fn create_workspace(State(st): S, AuthUser(u): AuthUser, Json(b): Json<NewWorkspace>) -> ApiResult<WorkspaceInfo> {
    let name = clean_name(&b.name, "Workspace name")?;
    let team_id = b.team_id.filter(|t| !t.is_empty());
    if let Some(t) = &team_id {
        if !team_role(&st, t, &u)?.can_edit() {
            return Err(ApiError::new(StatusCode::FORBIDDEN, "Viewers can't create workspaces in this team."));
        }
    }
    let private = b.private && team_id.is_some();
    let (id, ids) = {
        let c = st.conn();
        let tx = c.unchecked_transaction()?;
        let id = db::create_workspace(&tx, &name, team_id.as_deref(), private, Some(&u.id))?;
        tx.commit()?;
        let ids = db::access_ids(&c, &id)?;
        (id, ids)
    };
    st.emit(Event::TeamsChanged { user_ids: ids });
    Ok(Json(WorkspaceInfo { id, name, role: Role::Owner, team_id, private }))
}

#[derive(Deserialize)]
pub struct UpdateWorkspace {
    name: Option<String>,
    private: Option<bool>,
    /// A team id moves the workspace into that team; null makes it personal.
    #[serde(default, with = "double_option")]
    team_id: Option<Option<String>>,
}

/// Rename a workspace, open or close it to its team, or move it: into a team (sharing a
/// personal workspace with a team), to another team, or back to personal.
pub async fn update_workspace(State(st): S, AuthUser(u): AuthUser, Path(wid): Path<String>, Json(b): Json<UpdateWorkspace>) -> ApiResult<Value> {
    let my = need_manage(&st, &wid, &u)?;
    let name = b.name.as_deref().map(|n| clean_name(n, "Workspace name")).transpose()?;
    let ids = {
        let c = st.conn();
        // everyone who could open it before or can after hears about the change
        let mut ids = db::access_ids(&c, &wid)?;
        let (cur_team, _) = db::workspace_place(&c, &wid)?.ok_or_else(ApiError::not_found)?;
        let tx = c.unchecked_transaction()?;
        if let Some(n) = name {
            tx.execute("UPDATE workspaces SET name=? WHERE id=?", [n, wid.clone()])?;
        }
        let mut team = cur_team.clone();
        if let Some(to) = b.team_id.map(|t| t.filter(|x| !x.is_empty())) {
            if to != cur_team {
                if my != Role::Owner {
                    return Err(ApiError::new(StatusCode::FORBIDDEN, "Only the workspace owner can move it."));
                }
                match &to {
                    Some(tid) => {
                        if !db::team_role(&tx, tid, &u.id)?.ok_or_else(ApiError::not_found)?.can_edit() {
                            return Err(ApiError::new(StatusCode::FORBIDDEN, "Viewers can't add workspaces to this team."));
                        }
                        // everyone keeps one personal workspace
                        if cur_team.is_none() && db::personal_count(&tx, &u.id)? <= 1 {
                            db::create_workspace(&tx, "My Workspace", None, false, Some(&u.id))?;
                        }
                        tx.execute(
                            "DELETE FROM workspace_members WHERE workspace_id=?1 AND user_id NOT IN (SELECT user_id FROM team_members WHERE team_id=?2)",
                            [wid.clone(), tid.clone()],
                        )?;
                    }
                    None => {
                        // personal: only the person who took it out of the team keeps it
                        tx.execute("DELETE FROM workspace_members WHERE workspace_id=?1 AND user_id<>?2", [wid.clone(), u.id.clone()])?;
                        tx.execute("UPDATE workspaces SET private=0 WHERE id=?", [wid.clone()])?;
                    }
                }
                tx.execute(
                    "INSERT INTO workspace_members(workspace_id,user_id,role) VALUES(?1,?2,'owner')
                     ON CONFLICT(workspace_id,user_id) DO UPDATE SET role='owner'",
                    [wid.clone(), u.id.clone()],
                )?;
                tx.execute("UPDATE workspaces SET team_id=?1 WHERE id=?2", rusqlite::params![to, wid])?;
                team = to;
            }
        }
        if let Some(p) = b.private {
            tx.execute("UPDATE workspaces SET private=?1 WHERE id=?2", rusqlite::params![(p && team.is_some()) as i64, wid])?;
        }
        tx.commit()?;
        ids.extend(db::access_ids(&c, &wid)?);
        ids.sort();
        ids.dedup();
        ids
    };
    st.emit(Event::TeamsChanged { user_ids: ids });
    Ok(Json(json!({ "ok": true })))
}

pub async fn delete_workspace(State(st): S, AuthUser(u): AuthUser, Path(wid): Path<String>) -> ApiResult<Value> {
    if role(&st, &wid, &u)? != Role::Owner {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "Only the workspace owner can delete it."));
    }
    let ids = {
        let c = st.conn();
        let (team, _) = db::workspace_place(&c, &wid)?.ok_or_else(ApiError::not_found)?;
        if team.is_none() && db::personal_count(&c, &u.id)? <= 1 {
            return Err(ApiError::bad("This is your only personal workspace, so it can't be deleted."));
        }
        let ids = db::access_ids(&c, &wid)?;
        let name: String = c.query_row("SELECT name FROM workspaces WHERE id=?", [wid.clone()], |r| r.get(0))?;
        c.execute("DELETE FROM workspaces WHERE id=?", [wid.clone()])?;
        crate::chat::forget_gone(&c)?;
        st.audit(&u, "workspace.delete", format!("\"{name}\""));
        ids
    };
    st.emit(Event::TeamsChanged { user_ids: ids });
    Ok(Json(json!({ "ok": true })))
}

/// Everyone who can open the workspace. `via_team` marks access that comes from the team.
pub async fn workspace_members(State(st): S, AuthUser(u): AuthUser, Path(wid): Path<String>) -> ApiResult<Vec<Member>> {
    role(&st, &wid, &u)?;
    Ok(Json(db::workspace_members(&st.conn(), &wid)?))
}

#[derive(Deserialize)]
pub struct AddWorkspaceMember {
    #[serde(default)]
    email: String,
    #[serde(default)]
    user_id: String,
    role: Role,
}

/// Give a teammate their own role in this workspace (needed for a private workspace;
/// in an open one it can raise someone above their team role).
pub async fn add_workspace_member(State(st): S, AuthUser(u): AuthUser, Path(wid): Path<String>, Json(b): Json<AddWorkspaceMember>) -> ApiResult<Value> {
    let my = need_manage(&st, &wid, &u)?;
    if b.role > my {
        return Err(ApiError::forbidden());
    }
    let ids = {
        let c = st.conn();
        let (team, _) = db::workspace_place(&c, &wid)?.ok_or_else(ApiError::not_found)?;
        let Some(team) = team else {
            return Err(ApiError::bad("A personal workspace is just for you. Move it to a team to share it."));
        };
        let target = if b.user_id.is_empty() {
            db::user_by_email(&c, &b.email.trim().to_lowercase())?.map(|(t, _)| t)
        } else {
            db::user_by_id(&c, &b.user_id)?
        };
        let target = target.filter(|t| db::team_role(&c, &team, &t.id).ok().flatten().is_some());
        let Some(target) = target else {
            return Err(ApiError::bad("That person isn't in this team yet. Add them to the team first."));
        };
        if db::role_in(&c, &wid, &target.id)?.is_some_and(|cur| cur > my) {
            return Err(ApiError::forbidden());
        }
        c.execute(
            "INSERT INTO workspace_members(workspace_id,user_id,role) VALUES(?1,?2,?3) ON CONFLICT(workspace_id,user_id) DO UPDATE SET role=?3",
            [wid.clone(), target.id.clone(), b.role.as_str().into()],
        )?;
        let mut ids = db::access_ids(&c, &wid)?;
        ids.push(target.id);
        ids
    };
    st.emit(Event::TeamsChanged { user_ids: ids });
    Ok(Json(json!({ "ok": true })))
}

pub async fn set_workspace_member(
    st: S,
    u: AuthUser,
    Path((wid, uid)): Path<(String, String)>,
    Json(b): Json<SetRole>,
) -> ApiResult<Value> {
    add_workspace_member(st, u, Path(wid), Json(AddWorkspaceMember { email: String::new(), user_id: uid, role: b.role })).await
}

/// Take away the role someone was given in this workspace (or step out yourself). In a
/// workspace open to the team they keep their team role; in a private one they lose access.
pub async fn remove_workspace_member(State(st): S, AuthUser(u): AuthUser, Path((wid, uid)): Path<(String, String)>) -> ApiResult<Value> {
    let leaving = uid == u.id;
    let my = if leaving { role(&st, &wid, &u)? } else { need_manage(&st, &wid, &u)? };
    let mut ids = {
        let c = st.conn();
        let (team, _) = db::workspace_place(&c, &wid)?.ok_or_else(ApiError::not_found)?;
        if team.is_none() {
            return Err(ApiError::bad("You can't leave your personal workspace."));
        }
        let cur = db::own_role(&c, &wid, &uid)?.ok_or_else(ApiError::not_found)?;
        if !leaving && cur > my {
            return Err(ApiError::forbidden());
        }
        c.execute("DELETE FROM workspace_members WHERE workspace_id=? AND user_id=?", [wid.clone(), uid.clone()])?;
        db::access_ids(&c, &wid)?
    };
    ids.push(uid);
    st.emit(Event::TeamsChanged { user_ids: ids });
    Ok(Json(json!({ "ok": true })))
}

// ---------------- team updates ----------------

const NOTICE_MAX_CHARS: usize = 4000;
/// A workspace's feed keeps its newest posts; older ones are dropped.
const NOTICE_KEEP: i64 = 500;
const NOTICE_PAGE: i64 = 50;
/// Posts per person per minute.
const NOTICE_RATE: u32 = 20;

fn notices_on(st: &AppState) -> Result<(), ApiError> {
    if st.notices_on() {
        Ok(())
    } else {
        Err(ApiError::new(StatusCode::FORBIDDEN, "Team updates are switched off on this server. An admin can switch them on in Settings."))
    }
}

fn posting_too_fast(st: &AppState, user_id: &str) -> bool {
    let mut m = st.notice_posts.lock().unwrap_or_else(|e| e.into_inner());
    let t = now();
    if m.len() > 10_000 {
        m.retain(|_, (_, start)| t - *start < 60);
    }
    let e = m.entry(user_id.to_string()).or_insert((0, t));
    if t - e.1 >= 60 {
        *e = (0, t);
    }
    e.0 += 1;
    e.0 > NOTICE_RATE
}

#[derive(Deserialize)]
pub struct NoticesQuery {
    /// Posts older than this id ("Show earlier").
    before: Option<i64>,
}

pub async fn list_notices(State(st): S, AuthUser(u): AuthUser, Path(wid): Path<String>, Query(q): Query<NoticesQuery>) -> ApiResult<Value> {
    notices_on(&st)?;
    role(&st, &wid, &u)?;
    let c = st.conn();
    let list = db::notices(&c, &wid, q.before, NOTICE_PAGE)?;
    Ok(Json(json!({ "more": list.len() as i64 == NOTICE_PAGE, "last_read": db::last_read(&c, &wid, &u.id)?, "notices": list })))
}

#[derive(Deserialize)]
pub struct NewNotice {
    #[serde(default)]
    body: String,
    /// The request this is about; teammates open it with a click.
    #[serde(default)]
    item_id: Option<String>,
}

/// Post to a workspace's Team updates. Anyone who can open the workspace may post.
pub async fn post_notice(State(st): S, AuthUser(u): AuthUser, Path(wid): Path<String>, Json(b): Json<NewNotice>) -> ApiResult<Notice> {
    notices_on(&st)?;
    role(&st, &wid, &u)?;
    let body = b.body.trim();
    let item_id = b.item_id.filter(|i| !i.is_empty());
    if body.is_empty() && item_id.is_none() {
        return Err(ApiError::bad("Write a message first."));
    }
    if body.chars().count() > NOTICE_MAX_CHARS {
        return Err(ApiError::bad("That message is too long (4,000 characters at most)."));
    }
    if posting_too_fast(&st, &u.id) {
        return Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, "You're posting very fast. Wait a minute and try again."));
    }
    let notice = {
        let c = st.conn();
        let label = match &item_id {
            Some(id) => {
                let it = db::get_item(&c, id)?.ok_or_else(|| ApiError::bad("That request no longer exists."))?;
                if db::get_collection(&c, &it.collection_id)?.is_none_or(|col| col.workspace_id != wid) {
                    return Err(ApiError::bad("That request is in another workspace."));
                }
                let label = match &it.data {
                    ItemData::Request(r) => format!("{} {}", r.method, it.name),
                    ItemData::Folder(_) => it.name.clone(),
                };
                label.chars().take(200).collect()
            }
            None => String::new(),
        };
        db::add_notice(&c, &wid, &u, body, item_id.as_deref(), &label, NOTICE_KEEP)?
    };
    st.emit(Event::NoticePosted { workspace_id: wid, notice: notice.clone() });
    Ok(Json(notice))
}

/// Your own post, or anyone's if you manage the workspace.
pub async fn delete_notice(State(st): S, AuthUser(u): AuthUser, Path(id): Path<i64>) -> ApiResult<Value> {
    notices_on(&st)?;
    let (wid, author) = db::notice_owner(&st.conn(), id)?.ok_or_else(ApiError::not_found)?;
    let my = role(&st, &wid, &u)?;
    if author != u.id && !my.can_manage() {
        return Err(ApiError::forbidden());
    }
    st.conn().execute("DELETE FROM notices WHERE id=?", [id])?;
    st.emit(Event::NoticeDeleted { workspace_id: wid, id });
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct ReadUpTo {
    last_id: i64,
}

pub async fn read_notices(State(st): S, AuthUser(u): AuthUser, Path(wid): Path<String>, Json(b): Json<ReadUpTo>) -> ApiResult<Value> {
    notices_on(&st)?;
    role(&st, &wid, &u)?;
    db::mark_read(&st.conn(), &wid, &u.id, b.last_id)?;
    Ok(Json(json!({ "ok": true })))
}

/// Unread posts per workspace: `{ "<workspace id>": 3 }`. Empty while the feature is off.
pub async fn unread_notices(State(st): S, AuthUser(u): AuthUser) -> ApiResult<Value> {
    if !st.notices_on() {
        return Ok(Json(json!({})));
    }
    Ok(Json(json!(db::unread_counts(&st.conn(), &u.id)?)))
}

// ---------------- workspace data ----------------

pub async fn snapshot(State(st): S, AuthUser(u): AuthUser, Path(wid): Path<String>) -> ApiResult<Snapshot> {
    role(&st, &wid, &u)?;
    Ok(Json(db::snapshot(&st.conn(), &wid)?))
}

#[derive(Deserialize)]
pub struct NewCollection {
    name: String,
}

pub async fn create_collection(State(st): S, AuthUser(u): AuthUser, Path(wid): Path<String>, Json(b): Json<NewCollection>) -> ApiResult<Collection> {
    need_edit(&st, &wid, &u)?;
    let col = Collection {
        id: new_id(),
        workspace_id: wid.clone(),
        name: clean_name(&b.name, "Collection name")?,
        description: String::new(),
        auth: Auth::None,
        variables: vec![],
        pre_request_script: String::new(),
        test_script: String::new(),
        rev: 1,
        updated_by: u.name.clone(),
        updated_at: now(),
    };
    db::save_collection(&st.conn(), &col)?;
    st.emit(Event::CollectionUpserted { workspace_id: wid, collection: col.clone() });
    Ok(Json(col))
}

#[derive(Deserialize)]
pub struct UpdateCollection {
    name: Option<String>,
    description: Option<String>,
    auth: Option<Auth>,
    variables: Option<Vec<KV>>,
    pre_request_script: Option<String>,
    test_script: Option<String>,
    base_rev: Option<i64>,
    #[serde(default)]
    force: bool,
}

pub async fn update_collection(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>, Json(b): Json<UpdateCollection>) -> ApiResult<Collection> {
    let cur = db::get_collection(&st.conn(), &id)?.ok_or_else(ApiError::not_found)?;
    need_edit_col(&st, &cur.workspace_id, &id, &u)?;
    let col = {
        let c = st.conn();
        let cur = db::get_collection(&c, &id)?.ok_or_else(ApiError::not_found)?;
        if !b.force && b.base_rev.is_some_and(|r| r != cur.rev) {
            return Err(ApiError::conflict(json!(cur)));
        }
        let col = Collection {
            name: match &b.name { Some(n) => clean_name(n, "Collection name")?, None => cur.name.clone() },
            description: b.description.unwrap_or_else(|| cur.description.clone()),
            auth: b.auth.unwrap_or_else(|| cur.auth.clone()),
            variables: match b.variables { Some(v) => v.into_iter().filter(|v| !v.is_blank()).collect(), None => cur.variables.clone() },
            pre_request_script: b.pre_request_script.unwrap_or_else(|| cur.pre_request_script.clone()),
            test_script: b.test_script.unwrap_or_else(|| cur.test_script.clone()),
            rev: cur.rev + 1,
            updated_by: u.name.clone(),
            updated_at: now(),
            ..cur
        };
        db::save_collection(&c, &col)?;
        col
    };
    st.emit(Event::CollectionUpserted { workspace_id: col.workspace_id.clone(), collection: col.clone() });
    Ok(Json(col))
}

pub async fn delete_collection(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>) -> ApiResult<Value> {
    let cur = db::get_collection(&st.conn(), &id)?.ok_or_else(ApiError::not_found)?;
    need_edit_col(&st, &cur.workspace_id, &id, &u)?;
    {
        let c = st.conn();
        let items = db::collection_items(&c, &id)?;
        db::record_version(&c, &cur.workspace_id, "collection", &id, &cur.name, &json!({ "collection": cur, "items": items }).to_string(), cur.rev, "delete", &u.name)?;
        c.execute("DELETE FROM collections WHERE id=?", [id.clone()])?;
    }
    st.emit(Event::CollectionDeleted { workspace_id: cur.workspace_id, id });
    Ok(Json(json!({ "ok": true })))
}

pub async fn duplicate_collection(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>) -> ApiResult<Collection> {
    let (cur, items) = {
        let c = st.conn();
        let cur = db::get_collection(&c, &id)?.ok_or_else(ApiError::not_found)?;
        let items = db::collection_items(&c, &id)?;
        (cur, items)
    };
    need_edit(&st, &cur.workspace_id, &u)?;
    let mut map = std::collections::HashMap::new();
    for it in &items {
        map.insert(it.id.clone(), new_id());
    }
    let col = Collection { id: new_id(), name: format!("{} Copy", cur.name), rev: 1, updated_by: u.name.clone(), updated_at: now(), ..cur };
    let new_items: Vec<Item> = items
        .into_iter()
        .map(|it| Item {
            id: map[&it.id].clone(),
            collection_id: col.id.clone(),
            parent_id: it.parent_id.as_ref().and_then(|p| map.get(p).cloned()),
            rev: 1,
            updated_by: u.name.clone(),
            updated_at: now(),
            ..it
        })
        .collect();
    {
        let c = st.conn();
        let tx = c.unchecked_transaction()?;
        db::save_collection(&tx, &col)?;
        for it in &new_items {
            db::save_item(&tx, it)?;
        }
        tx.commit()?;
    }
    st.emit(Event::CollectionImported { workspace_id: col.workspace_id.clone(), collection: col.clone(), items: new_items });
    Ok(Json(col))
}

#[derive(Deserialize)]
pub struct NewItem {
    parent_id: Option<String>,
    name: String,
    data: ItemData,
    sort: Option<f64>,
}

/// Editing inside one collection: the workspace role, unless the person has their own role on
/// this collection. Workspace admins and owners can always edit.
pub(crate) fn need_edit_col(st: &AppState, workspace_id: &str, collection_id: &str, user: &User) -> Result<(), ApiError> {
    let r = role(st, workspace_id, user)?;
    if r.can_manage() {
        return Ok(());
    }
    let own: Option<String> = st
        .conn()
        .query_row("SELECT role FROM collection_roles WHERE collection_id=?1 AND user_id=?2", [collection_id, &user.id], |x| x.get(0))
        .optional()?;
    let can = match own.as_deref() {
        Some("editor") => true,
        Some(_) => false,
        None => r.can_edit(),
    };
    if can {
        Ok(())
    } else {
        Err(ApiError::new(StatusCode::FORBIDDEN, "You can view this collection but not change it."))
    }
}

fn workspace_of_collection(st: &AppState, collection_id: &str) -> Result<String, ApiError> {
    let c = st.conn();
    Ok(db::get_collection(&c, collection_id)?.ok_or_else(ApiError::not_found)?.workspace_id)
}

pub async fn create_item(State(st): S, AuthUser(u): AuthUser, Path(cid): Path<String>, Json(b): Json<NewItem>) -> ApiResult<Item> {
    let workspace_id = workspace_of_collection(&st, &cid)?;
    need_edit_col(&st, &workspace_id, &cid, &u)?;
    let item = {
        let c = st.conn();
        if let Some(p) = &b.parent_id {
            let parent = db::get_item(&c, p)?.ok_or_else(ApiError::not_found)?;
            if parent.collection_id != cid || !parent.data.is_folder() {
                return Err(ApiError::bad("Parent must be a folder in the same collection."));
            }
        }
        let sort = match b.sort {
            Some(s) => s,
            None => {
                let max: Option<f64> = c.query_row(
                    "SELECT MAX(sort) FROM items WHERE collection_id=? AND parent_id IS ?",
                    rusqlite::params![cid, b.parent_id],
                    |r| r.get(0),
                )?;
                max.unwrap_or(0.0) + 1024.0
            }
        };
        let item = Item {
            id: new_id(),
            collection_id: cid,
            parent_id: b.parent_id,
            name: clean_name(&b.name, "Name")?,
            sort,
            data: strip_private(b.data),
            rev: 1,
            updated_by: u.name.clone(),
            updated_at: now(),
        };
        db::save_item(&c, &item)?;
        item
    };
    st.emit(Event::ItemUpserted { workspace_id, item: item.clone() });
    Ok(Json(item))
}

#[derive(Deserialize)]
pub struct UpdateItem {
    name: Option<String>,
    /// Some(None) moves to the collection root.
    #[serde(default, with = "double_option")]
    parent_id: Option<Option<String>>,
    sort: Option<f64>,
    data: Option<ItemData>,
    base_rev: Option<i64>,
    #[serde(default)]
    force: bool,
}

mod double_option {
    use serde::{Deserialize, Deserializer};
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
        Ok(Some(Option::<String>::deserialize(d)?))
    }
}

/// Values a request keeps "only on this device" are never stored here, whoever sends them.
fn strip_private(mut d: ItemData) -> ItemData {
    if let ItemData::Request(r) = &mut d {
        r.strip_private();
    }
    d
}

pub async fn update_item(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>, Json(b): Json<UpdateItem>) -> ApiResult<Item> {
    let cur = db::get_item(&st.conn(), &id)?.ok_or_else(ApiError::not_found)?;
    let workspace_id = workspace_of_collection(&st, &cur.collection_id)?;
    need_edit_col(&st, &workspace_id, &cur.collection_id, &u)?;
    let item = {
        let c = st.conn();
        let cur = db::get_item(&c, &id)?.ok_or_else(ApiError::not_found)?;
        if !b.force && b.data.is_some() && b.base_rev.is_some_and(|r| r != cur.rev) {
            return Err(ApiError::conflict(json!(cur)));
        }
        let mut next = cur.clone();
        if let Some(n) = &b.name {
            next.name = clean_name(n, "Name")?;
        }
        if let Some(p) = b.parent_id {
            if let Some(pid) = &p {
                let all = db::collection_items(&c, &cur.collection_id)?;
                let parent = all.iter().find(|i| &i.id == pid).ok_or_else(|| ApiError::bad("Folder not found."))?;
                if !parent.data.is_folder() || db::subtree_ids(&all, &cur.id).contains(pid) {
                    return Err(ApiError::bad("Can't move an item into itself."));
                }
            }
            next.parent_id = p;
        }
        if let Some(s) = b.sort {
            next.sort = s;
        }
        if let Some(d) = b.data {
            if d.is_folder() != cur.data.is_folder() {
                return Err(ApiError::bad("Can't change a folder into a request."));
            }
            next.data = strip_private(d);
        }
        next.rev = cur.rev + 1;
        next.updated_by = u.name.clone();
        next.updated_at = now();
        db::save_item(&c, &next)?;
        next
    };
    st.emit(Event::ItemUpserted { workspace_id, item: item.clone() });
    Ok(Json(item))
}

pub async fn delete_item(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>) -> ApiResult<Value> {
    let cur = db::get_item(&st.conn(), &id)?.ok_or_else(ApiError::not_found)?;
    let workspace_id = workspace_of_collection(&st, &cur.collection_id)?;
    need_edit_col(&st, &workspace_id, &cur.collection_id, &u)?;
    let ids = {
        let c = st.conn();
        let all = db::collection_items(&c, &cur.collection_id)?;
        let ids = db::subtree_ids(&all, &id);
        let gone: Vec<&Item> = ids.iter().filter_map(|i| all.iter().find(|x| &x.id == i)).collect();
        let kind = if cur.data.is_folder() { "folder" } else { "request" };
        db::record_version(&c, &workspace_id, kind, &id, &cur.name, &json!({ "items": gone }).to_string(), cur.rev, "delete", &u.name)?;
        let tx = c.unchecked_transaction()?;
        for i in &ids {
            tx.execute("DELETE FROM items WHERE id=?", [i])?;
        }
        tx.commit()?;
        ids
    };
    st.emit(Event::ItemsDeleted { workspace_id, ids });
    Ok(Json(json!({ "ok": true })))
}

pub async fn duplicate_item(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>) -> ApiResult<Vec<Item>> {
    let cur = db::get_item(&st.conn(), &id)?.ok_or_else(ApiError::not_found)?;
    let workspace_id = workspace_of_collection(&st, &cur.collection_id)?;
    need_edit_col(&st, &workspace_id, &cur.collection_id, &u)?;
    let created = {
        let c = st.conn();
        let all = db::collection_items(&c, &cur.collection_id)?;
        let ids = db::subtree_ids(&all, &id);
        let mut map = std::collections::HashMap::new();
        for i in &ids {
            map.insert(i.clone(), new_id());
        }
        // place the copy right after the original
        let next_sort: Option<f64> = all
            .iter()
            .filter(|i| i.parent_id == cur.parent_id && i.sort > cur.sort)
            .map(|i| i.sort)
            .fold(None, |a: Option<f64>, s| Some(a.map_or(s, |a| a.min(s))));
        let sort = match next_sort {
            Some(n) => (cur.sort + n) / 2.0,
            None => cur.sort + 1024.0,
        };
        let created: Vec<Item> = all
            .iter()
            .filter(|i| ids.contains(&i.id))
            .map(|i| Item {
                id: map[&i.id].clone(),
                parent_id: if i.id == id { i.parent_id.clone() } else { i.parent_id.as_ref().and_then(|p| map.get(p).cloned()) },
                name: if i.id == id { format!("{} Copy", i.name) } else { i.name.clone() },
                sort: if i.id == id { sort } else { i.sort },
                rev: 1,
                updated_by: u.name.clone(),
                updated_at: now(),
                ..i.clone()
            })
            .collect();
        let tx = c.unchecked_transaction()?;
        for it in &created {
            db::save_item(&tx, it)?;
        }
        tx.commit()?;
        created
    };
    st.emit(Event::ItemsUpserted { workspace_id, items: created.clone() });
    Ok(Json(created))
}

// environments

#[derive(Deserialize)]
pub struct EnvBody {
    name: Option<String>,
    variables: Option<Vec<KV>>,
    base_rev: Option<i64>,
    #[serde(default)]
    force: bool,
}

pub async fn create_env(State(st): S, AuthUser(u): AuthUser, Path(wid): Path<String>, Json(b): Json<EnvBody>) -> ApiResult<Environment> {
    need_edit(&st, &wid, &u)?;
    let env = Environment {
        id: new_id(),
        workspace_id: wid.clone(),
        name: clean_name(b.name.as_deref().unwrap_or("New Environment"), "Environment name")?,
        variables: b.variables.unwrap_or_default().into_iter().filter(|v| !v.is_blank()).collect(),
        rev: 1,
        updated_by: u.name.clone(),
        updated_at: now(),
    };
    db::save_env(&st.conn(), &env)?;
    st.emit(Event::EnvironmentUpserted { workspace_id: wid, environment: env.clone() });
    Ok(Json(env))
}

pub async fn update_env(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>, Json(b): Json<EnvBody>) -> ApiResult<Environment> {
    let cur = db::get_env(&st.conn(), &id)?.ok_or_else(ApiError::not_found)?;
    need_edit(&st, &cur.workspace_id, &u)?;
    let env = {
        let c = st.conn();
        let cur = db::get_env(&c, &id)?.ok_or_else(ApiError::not_found)?;
        if !b.force && b.base_rev.is_some_and(|r| r != cur.rev) {
            return Err(ApiError::conflict(json!(cur)));
        }
        let env = Environment {
            name: match &b.name { Some(n) => clean_name(n, "Environment name")?, None => cur.name.clone() },
            variables: match b.variables { Some(v) => v.into_iter().filter(|v| !v.is_blank()).collect(), None => cur.variables.clone() },
            rev: cur.rev + 1,
            updated_by: u.name.clone(),
            updated_at: now(),
            ..cur
        };
        db::save_env(&c, &env)?;
        env
    };
    st.emit(Event::EnvironmentUpserted { workspace_id: env.workspace_id.clone(), environment: env.clone() });
    Ok(Json(env))
}

pub async fn delete_env(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>) -> ApiResult<Value> {
    let cur = db::get_env(&st.conn(), &id)?.ok_or_else(ApiError::not_found)?;
    need_edit(&st, &cur.workspace_id, &u)?;
    {
        let c = st.conn();
        db::record_version(&c, &cur.workspace_id, "environment", &id, &cur.name, &json!(cur).to_string(), cur.rev, "delete", &u.name)?;
        c.execute("DELETE FROM environments WHERE id=?", [id.clone()])?;
    }
    st.emit(Event::EnvironmentDeleted { workspace_id: cur.workspace_id, id });
    Ok(Json(json!({ "ok": true })))
}

// import / export

#[derive(Deserialize)]
pub struct ImportBody {
    text: String,
}

pub async fn import(State(st): S, AuthUser(u): AuthUser, Path(wid): Path<String>, Json(b): Json<ImportBody>) -> ApiResult<Value> {
    need_edit(&st, &wid, &u)?;
    let result = apiferry_core::import::import_any(&b.text).map_err(ApiError::bad)?;
    let (summary, _) = store_import(&st, &wid, &u, &result)?;
    Ok(Json(json!({ "format": result.format, "imported": summary, "warnings": result.warnings })))
}

#[derive(Deserialize)]
pub struct ImportUrlBody {
    url: String,
    #[serde(default)]
    insecure: bool,
}

/// Import from a link: a spec / export URL or a Swagger UI / ReDoc docs page.
pub async fn import_url(State(st): S, AuthUser(u): AuthUser, Path(wid): Path<String>, Json(b): Json<ImportUrlBody>) -> ApiResult<Value> {
    need_edit(&st, &wid, &u)?;
    let r = apiferry_core::import::remote::import_url(&b.url, b.insecure).await.map_err(ApiError::bad)?;
    // the fetch can take a while: this person may have lost the workspace meanwhile
    need_edit(&st, &wid, &u)?;
    let (summary, ids) = store_import(&st, &wid, &u, &r.result)?;
    // remember where an API definition came from, so the collection can be re-synced
    if ids.len() == 1 && matches!(r.result.format, "OpenAPI 3" | "Swagger 2.0") {
        crate::resync::save_link(&st.conn(), &ids[0], b.url.trim(), b.insecure)?;
    }
    Ok(Json(json!({ "format": r.result.format, "imported": summary, "sources": r.sources, "warnings": r.result.warnings })))
}

fn store_import(st: &AppState, wid: &str, u: &User, result: &apiferry_core::import::ImportResult) -> Result<(Vec<Value>, Vec<String>), ApiError> {
    let mut summary = vec![];
    let mut ids = vec![];
    for imp in &result.collections {
        let (col, items) = db::insert_imported(&st.conn(), wid, imp, &u.name)?;
        summary.push(json!({ "kind": "collection", "name": col.name, "requests": imp.request_count() }));
        ids.push(col.id.clone());
        st.emit(Event::CollectionImported { workspace_id: wid.to_string(), collection: col, items });
    }
    for e in &result.environments {
        let env = Environment {
            id: new_id(),
            workspace_id: wid.to_string(),
            name: if e.name.trim().is_empty() { "Imported environment".into() } else { e.name.clone() },
            variables: e.variables.clone(),
            rev: 1,
            updated_by: u.name.clone(),
            updated_at: now(),
        };
        db::save_env(&st.conn(), &env)?;
        summary.push(json!({ "kind": "environment", "name": env.name }));
        st.emit(Event::EnvironmentUpserted { workspace_id: wid.to_string(), environment: env });
    }
    Ok((summary, ids))
}

pub async fn export_collection(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>) -> ApiResult<Value> {
    let (col, items) = {
        let c = st.conn();
        let col = db::get_collection(&c, &id)?.ok_or_else(ApiError::not_found)?;
        let items = db::collection_items(&c, &id)?;
        (col, items)
    };
    role(&st, &col.workspace_id, &u)?;
    Ok(Json(apiferry_core::import::postman::export_collection(&col, &items)))
}

pub async fn export_env(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>) -> ApiResult<Value> {
    let env = db::get_env(&st.conn(), &id)?.ok_or_else(ApiError::not_found)?;
    role(&st, &env.workspace_id, &u)?;
    Ok(Json(apiferry_core::import::postman::export_environment(&env)))
}

// ---------------- request proxy (for the web app) ----------------

pub async fn send(AuthUser(_u): AuthUser, Json(req): Json<SendRequest>) -> Response {
    match apiferry_core::engine::send(req).await {
        Ok(r) => Json(json!({ "ok": r })).into_response(),
        Err(e) => Json(json!({ "error": e })).into_response(),
    }
}

// ---------------- personal API tokens (MCP clients, scripts) ----------------

pub(crate) fn random_hex(bytes: usize) -> Result<String, ApiError> {
    let mut b = vec![0u8; bytes];
    getrandom::getrandom(&mut b).map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "random"))?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

pub async fn list_tokens(State(st): S, AuthUser(u): AuthUser) -> ApiResult<Value> {
    let c = st.conn();
    let mut q = c.prepare("SELECT id,name,created_at,last_used FROM api_tokens WHERE user_id=? ORDER BY created_at DESC")?;
    let mut rows: Vec<Value> = q
        .query_map([u.id.clone()], |r| {
            Ok(json!({ "id": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?, "created_at": r.get::<_, i64>(2)?, "last_used": r.get::<_, i64>(3)?, "clients": [] }))
        })?
        .collect::<Result<_, _>>()?;
    // the AI tools that used each token, most recent first
    let mut q = c.prepare(
        "SELECT a.token_id,a.client,a.version,a.last_seen FROM ai_clients a JOIN api_tokens t ON t.id=a.token_id
         WHERE t.user_id=? ORDER BY a.last_seen DESC",
    )?;
    for r in q.query_map([u.id.clone()], |r| Ok((r.get::<_, String>(0)?, ai_client(r, 1)?)))? {
        let (tid, client) = r?;
        if let Some(t) = rows.iter_mut().find(|t| t["id"] == tid.as_str()) {
            t["clients"].as_array_mut().map(|a| a.push(client));
        }
    }
    Ok(Json(json!(rows)))
}

/// `seen_ago` is in seconds, so a laptop clock that is off doesn't make a tool look active.
fn ai_client(r: &rusqlite::Row, i: usize) -> rusqlite::Result<Value> {
    let seen: i64 = r.get(i + 2)?;
    Ok(json!({ "name": r.get::<_, String>(i)?, "version": r.get::<_, String>(i + 1)?, "seen_ago": (now() - seen).max(0) }))
}

/// Server admins: every AI tool connected with anyone's token, most recent first.
pub async fn admin_ai_tools(State(st): S, AuthUser(u): AuthUser) -> ApiResult<Value> {
    need_admin(&u)?;
    let c = st.conn();
    let mut q = c.prepare(
        "SELECT u.id,u.name,u.email,t.id,t.name,a.client,a.version,a.last_seen FROM ai_clients a
         JOIN api_tokens t ON t.id=a.token_id JOIN users u ON u.id=t.user_id ORDER BY a.last_seen DESC",
    )?;
    let rows: Vec<Value> = q
        .query_map([], |r| {
            let mut v = ai_client(r, 5)?;
            v["user_id"] = json!(r.get::<_, String>(0)?);
            v["user_name"] = json!(r.get::<_, String>(1)?);
            v["email"] = json!(r.get::<_, String>(2)?);
            v["token_id"] = json!(r.get::<_, String>(3)?);
            v["token_name"] = json!(r.get::<_, String>(4)?);
            Ok(v)
        })?
        .collect::<Result<_, _>>()?;
    Ok(Json(json!(rows)))
}

/// Server admins: revoke anyone's API token (the AI tools using it stop working).
pub async fn admin_delete_token(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>) -> ApiResult<Value> {
    need_admin(&u)?;
    let owner: Option<String> = st
        .conn()
        .query_row("SELECT u.email FROM api_tokens t JOIN users u ON u.id=t.user_id WHERE t.id=?", [&id], |r| r.get(0))
        .optional()?;
    let Some(owner) = owner else { return Err(ApiError::not_found()) };
    st.conn().execute("DELETE FROM api_tokens WHERE id=?", [&id])?;
    st.audit(&u, "token.revoke", format!("{owner}'s token"));
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct NewToken {
    name: String,
}

/// The token is shown once; only its hash is stored.
pub async fn create_token(State(st): S, AuthUser(u): AuthUser, Json(b): Json<NewToken>) -> ApiResult<Value> {
    let name = clean_name(&b.name, "Token name")?;
    // A token outlives sessions. With a password someone else still knows, it would let
    // them keep acting as this person afterwards.
    if db::must_change(&st.conn(), &u.id)? {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "Choose your own password first (user menu → Account)."));
    }
    let token = format!("af_{}", random_hex(24)?);
    let id = new_id();
    st.conn().execute(
        "INSERT INTO api_tokens(id,token_hash,user_id,name,created_at) VALUES(?,?,?,?,?)",
        rusqlite::params![id, hash_token(&token), u.id, name, now()],
    )?;
    st.audit(&u, "token.create", format!("\"{name}\""));
    Ok(Json(json!({ "id": id, "name": name, "token": token })))
}

pub async fn delete_token(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>) -> ApiResult<Value> {
    let n = st.conn().execute("DELETE FROM api_tokens WHERE id=? AND user_id=?", [id, u.id.clone()])?;
    if n == 0 {
        return Err(ApiError::not_found());
    }
    st.audit(&u, "token.delete", "");
    Ok(Json(json!({ "ok": true })))
}

// ---------------- invite links ----------------

#[derive(Deserialize)]
pub struct NewInvite {
    role: Role,
    /// Days until the link expires (1..=30, default 7).
    days: Option<i64>,
    /// How many people may use it (1..=500, default 25).
    max_uses: Option<i64>,
}

pub async fn create_invite(State(st): S, AuthUser(u): AuthUser, Path(tid): Path<String>, Json(b): Json<NewInvite>) -> ApiResult<Value> {
    let my = need_team_manage(&st, &tid, &u)?;
    if b.role > my || b.role == Role::Owner {
        return Err(ApiError::bad("Invite links can give at most the Admin role, and not more than your own."));
    }
    let days = b.days.unwrap_or(7).clamp(1, 30);
    let max_uses = b.max_uses.unwrap_or(25).clamp(1, 500);
    let token = random_hex(18)?;
    let id = new_id();
    st.conn().execute(
        "INSERT INTO invites(id,token_hash,team_id,role,created_by,created_at,expires_at,max_uses,created_by_id) VALUES(?,?,?,?,?,?,?,?,?)",
        rusqlite::params![id, hash_token(&token), tid, b.role.as_str(), u.name, now(), now() + days * 86400, max_uses, u.id],
    )?;
    st.audit(&u, "invite.create", format!("{} link for team:{tid}, {days} days, {max_uses} uses", b.role.as_str()));
    Ok(Json(json!({ "id": id, "token": token, "role": b.role, "expires_at": now() + days * 86400, "max_uses": max_uses })))
}

pub async fn list_invites(State(st): S, AuthUser(u): AuthUser, Path(tid): Path<String>) -> ApiResult<Value> {
    need_team_manage(&st, &tid, &u)?;
    let c = st.conn();
    let mut q = c.prepare("SELECT id,role,created_by,created_at,expires_at,max_uses,uses FROM invites WHERE team_id=? AND expires_at > ? AND uses < max_uses ORDER BY created_at DESC")?;
    let rows: Vec<Value> = q
        .query_map(rusqlite::params![tid, now()], |r| {
            Ok(json!({ "id": r.get::<_, String>(0)?, "role": r.get::<_, String>(1)?, "created_by": r.get::<_, String>(2)?,
                "created_at": r.get::<_, i64>(3)?, "expires_at": r.get::<_, i64>(4)?, "max_uses": r.get::<_, i64>(5)?, "uses": r.get::<_, i64>(6)? }))
        })?
        .collect::<Result<_, _>>()?;
    Ok(Json(json!(rows)))
}

pub async fn delete_invite(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>) -> ApiResult<Value> {
    let tid: Option<String> = st.conn().query_row("SELECT team_id FROM invites WHERE id=?", [id.clone()], |r| r.get(0)).optional()?;
    let tid = tid.ok_or_else(ApiError::not_found)?;
    need_team_manage(&st, &tid, &u)?;
    st.conn().execute("DELETE FROM invites WHERE id=?", [id])?;
    st.audit(&u, "invite.delete", format!("link for team:{tid}"));
    Ok(Json(json!({ "ok": true })))
}

/// (invite id, team id, team name, role) of a usable invite. A link is only as good as its
/// maker's place in the team: once they can no longer give that role, it stops working.
fn find_invite(c: &rusqlite::Connection, token: &str) -> Result<(String, String, String, Role), ApiError> {
    let gone = || ApiError::new(StatusCode::NOT_FOUND, "This invite link is invalid, used up or expired. Ask for a new one.");
    let row: Option<(String, String, String, String, Option<String>)> = c
        .query_row(
            "SELECT i.id,i.team_id,t.name,i.role,i.created_by_id FROM invites i JOIN teams t ON t.id=i.team_id WHERE i.token_hash=? AND i.expires_at > ? AND i.uses < i.max_uses",
            rusqlite::params![hash_token(token), now()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?;
    let (id, tid, name, role, maker) = row.ok_or_else(gone)?;
    let role = Role::parse(&role).unwrap_or(Role::Viewer);
    // (links from before makers were recorded have none: they run until they expire)
    if let Some(maker) = maker {
        if !db::team_role(c, &tid, &maker)?.is_some_and(|r| r.can_manage() && r >= role) {
            return Err(gone());
        }
    }
    Ok((id, tid, name, role))
}

/// Public: what an invite link is for (shown before joining).
pub async fn invite_info(State(st): S, Path(token): Path<String>) -> ApiResult<Value> {
    let (_, _, team, role) = find_invite(&st.conn(), &token)?;
    Ok(Json(json!({ "team": team, "role": role })))
}

#[derive(Deserialize)]
pub struct AcceptInvite {
    /// For people without an account: create one (works even when sign-up is closed).
    name: Option<String>,
    email: Option<String>,
    password: Option<String>,
}

/// Join with an invite link: signed in → join; otherwise create the account and join.
/// A link adds people to a team. It never changes the role of someone already in it, and it
/// does not bring back someone who left or was removed (a team admin adds them again).
pub async fn accept_invite(State(st): S, headers: axum::http::HeaderMap, Path(token): Path<String>, Json(b): Json<AcceptInvite>) -> ApiResult<Value> {
    // (looked up first so a dead link says so before anyone fills in a form; what counts is
    // the second look below, under the lock)
    find_invite(&st.conn(), &token)?;
    let signed_in = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .and_then(|t| user_for_token(&st, t));
    // someone without an account: everything is checked, and the (slow) password hash made,
    // before the link is used
    let newcomer = match &signed_in {
        Some(_) => None,
        None => {
            let (Some(name), Some(email), Some(password)) = (b.name, b.email, b.password) else {
                return Err(ApiError::bad("Enter your name, email and a password to join."));
            };
            let (name, email) = validate_account(&name, &email, &password)?;
            if db::user_by_email(&st.conn(), &email)?.is_some() {
                return Err(ApiError::new(StatusCode::CONFLICT, "That email already has an account. Sign in first, then open the invite link again."));
            }
            Some((name, email, hash_password_async(password).await?))
        }
    };
    let created = newcomer.is_some();
    let (user, ids, workspace_id, role, tid, team) = {
        let c = st.conn();
        let tx = c.unchecked_transaction()?;
        let (invite_id, tid, team, role) = find_invite(&tx, &token)?;
        // where to land: the team's first workspace that is open to everyone
        let first = |c: &rusqlite::Connection| -> rusqlite::Result<Option<String>> {
            c.query_row("SELECT id FROM workspaces WHERE team_id=? AND private=0 ORDER BY created_at LIMIT 1", [tid.clone()], |r| r.get(0)).optional()
        };
        if let Some(u) = &signed_in {
            if let Some(cur) = db::team_role(&tx, &tid, &u.id)? {
                // already in: nothing to do, and the link keeps its use for someone else
                let workspace_id = first(&tx)?;
                return Ok(Json(json!({ "team_id": tid, "team": team, "workspace_id": workspace_id, "role": cur, "token": Value::Null, "user": u, "already": true })));
            }
            if db::has_left(&tx, &tid, &u.id)? {
                return Err(ApiError::new(StatusCode::FORBIDDEN, "You left this team or were removed from it. Ask one of its admins to add you again."));
            }
        }
        // Use the invite atomically (two people racing for the last use: one wins), and
        // before any account is made: a link never yields more accounts than it has uses.
        let n = tx.execute("UPDATE invites SET uses=uses+1 WHERE id=? AND uses < max_uses AND expires_at > ?", rusqlite::params![invite_id, now()])?;
        if n == 0 {
            return Err(ApiError::new(StatusCode::GONE, "This invite link was just used up. Ask for a new one."));
        }
        let user = match (signed_in, newcomer) {
            (Some(u), _) => u,
            (None, Some((name, email, hash))) => {
                // (the email was free a moment ago; the UNIQUE column settles a race, and
                // dropping the transaction gives the link its use back)
                if db::user_by_email(&tx, &email)?.is_some() {
                    return Err(ApiError::new(StatusCode::CONFLICT, "That email already has an account. Sign in first, then open the invite link again."));
                }
                db::insert_user(&tx, &name, &email, &hash, false, false)?
            }
            (None, None) => return Err(ApiError::bad("Enter your name, email and a password to join.")),
        };
        tx.execute("INSERT INTO team_members(team_id,user_id,role) VALUES(?1,?2,?3)", [tid.clone(), user.id.clone(), role.as_str().into()])?;
        let workspace_id = first(&tx)?;
        let ids = db::team_user_ids(&tx, &tid)?;
        tx.commit()?;
        (user, ids, workspace_id, role, tid, team)
    };
    // a session only for an account made just now (someone signed in keeps their own)
    let session = if created { Some(new_session(&st, &user)?) } else { None };
    st.emit(Event::TeamsChanged { user_ids: ids });
    st.audit(&user, "invite.accept", format!("joined team:{tid} as {}{}", role.as_str(), if created { " (new account)" } else { "" }));
    Ok(Json(json!({ "team_id": tid, "team": team, "workspace_id": workspace_id, "role": role, "token": session, "user": user })))
}

// ---------------- move between collections ----------------

#[derive(Deserialize)]
pub struct MoveItem {
    collection_id: String,
    parent_id: Option<String>,
    sort: Option<f64>,
}

/// Move a request or folder (with everything inside) to another collection, possibly in
/// another workspace where the user can also edit.
pub async fn move_item(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>, Json(b): Json<MoveItem>) -> ApiResult<Vec<Item>> {
    let cur = db::get_item(&st.conn(), &id)?.ok_or_else(ApiError::not_found)?;
    let from_ws = workspace_of_collection(&st, &cur.collection_id)?;
    let to_ws = workspace_of_collection(&st, &b.collection_id)?;
    need_edit_col(&st, &from_ws, &cur.collection_id, &u)?;
    need_edit_col(&st, &to_ws, &b.collection_id, &u)?;
    let (moved, removed) = {
        let c = st.conn();
        let all = db::collection_items(&c, &cur.collection_id)?;
        let ids = db::subtree_ids(&all, &cur.id);
        if let Some(pid) = &b.parent_id {
            let target = db::collection_items(&c, &b.collection_id)?;
            let parent = target.iter().find(|i| &i.id == pid).ok_or_else(|| ApiError::bad("Folder not found."))?;
            if !parent.data.is_folder() || ids.contains(pid) {
                return Err(ApiError::bad("Can't move an item into itself."));
            }
        }
        let tx = c.unchecked_transaction()?;
        let mut moved = vec![];
        for it in all.iter().filter(|i| ids.contains(&i.id)) {
            let mut n = it.clone();
            n.collection_id = b.collection_id.clone();
            if n.id == cur.id {
                n.parent_id = b.parent_id.clone();
                if let Some(s) = b.sort {
                    n.sort = s;
                }
            }
            n.rev += 1;
            n.updated_by = u.name.clone();
            n.updated_at = now();
            db::save_item(&tx, &n)?;
            moved.push(n);
        }
        tx.commit()?;
        (moved, ids)
    };
    if from_ws != to_ws {
        st.emit(Event::ItemsDeleted { workspace_id: from_ws, ids: removed });
    }
    st.emit(Event::ItemsUpserted { workspace_id: to_ws, items: moved.clone() });
    Ok(Json(moved))
}

// ---------------- packages (pm.require): shared script code of a workspace ----------------

pub async fn list_packages(State(st): S, AuthUser(u): AuthUser, Path(wid): Path<String>) -> ApiResult<Value> {
    role(&st, &wid, &u)?;
    let c = st.conn();
    let mut q = c.prepare("SELECT name, code, updated_by, updated_at FROM packages WHERE workspace_id=? ORDER BY name")?;
    let rows: Vec<Value> = q
        .query_map([wid], |r| Ok(json!({ "name": r.get::<_, String>(0)?, "code": r.get::<_, String>(1)?, "updated_by": r.get::<_, String>(2)?, "updated_at": r.get::<_, i64>(3)? })))?
        .collect::<Result<_, _>>()?;
    Ok(Json(json!(rows)))
}

#[derive(Deserialize)]
pub struct PackageBody {
    code: String,
}

pub async fn put_package(State(st): S, AuthUser(u): AuthUser, Path((wid, name)): Path<(String, String)>, Json(b): Json<PackageBody>) -> ApiResult<Value> {
    need_edit(&st, &wid, &u)?;
    let name = name.trim().to_string();
    if name.is_empty() || name.len() > 100 || !name.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) {
        return Err(ApiError::bad("A package name uses letters, digits, - _ and . (up to 100)"));
    }
    if b.code.len() > 512 * 1024 {
        return Err(ApiError::bad("A package can be up to 512 KB"));
    }
    st.conn().execute(
        "INSERT INTO packages(workspace_id, name, code, updated_by, updated_at) VALUES(?1,?2,?3,?4,?5)
         ON CONFLICT(workspace_id, name) DO UPDATE SET code=excluded.code, updated_by=excluded.updated_by, updated_at=excluded.updated_at",
        rusqlite::params![wid, name, b.code, u.name, db::now()],
    )?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn delete_package(State(st): S, AuthUser(u): AuthUser, Path((wid, name)): Path<(String, String)>) -> ApiResult<Value> {
    need_edit(&st, &wid, &u)?;
    st.conn().execute("DELETE FROM packages WHERE workspace_id=?1 AND name=?2", rusqlite::params![wid, name])?;
    Ok(Json(json!({ "ok": true })))
}
