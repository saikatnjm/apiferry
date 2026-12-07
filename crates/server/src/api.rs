//! REST API. Every write bumps a revision and broadcasts an Event to the team at once.
use crate::db::{self, now, new_id};
use crate::AppState;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use axum::extract::{FromRequestParts, Path, State};
use axum::http::{request::Parts, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use apiferry_core::*;
use rusqlite::OptionalExtension;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::Arc;

type S = State<Arc<AppState>>;
pub type ApiResult<T> = Result<Json<T>, ApiError>;

pub struct ApiError(pub StatusCode, pub Value);

impl ApiError {
    pub fn new(code: StatusCode, msg: impl Into<String>) -> Self {
        ApiError(code, json!({ "error": msg.into() }))
    }
    fn bad(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, msg)
    }
    fn forbidden() -> Self {
        Self::new(StatusCode::FORBIDDEN, "You don't have permission to do that.")
    }
    fn not_found() -> Self {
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

async fn hash_password_async(pw: String) -> Result<String, ApiError> {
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

fn hash_password(pw: &str) -> Result<String, ApiError> {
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

pub(crate) fn role(state: &AppState, team_id: &str, user: &User) -> Result<Role, ApiError> {
    let c = state.conn();
    db::role_in(&c, team_id, &user.id)?.ok_or_else(ApiError::not_found)
}

fn need_edit(state: &AppState, team_id: &str, user: &User) -> Result<(), ApiError> {
    if role(state, team_id, user)?.can_edit() {
        Ok(())
    } else {
        Err(ApiError::forbidden())
    }
}

fn need_manage(state: &AppState, team_id: &str, user: &User) -> Result<Role, ApiError> {
    let r = role(state, team_id, user)?;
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
}

fn new_session(state: &AppState, user: &User) -> Result<String, ApiError> {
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

fn validate_account(name: &str, email: &str, password: &str) -> Result<(String, String), ApiError> {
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

pub async fn server_info(State(st): S) -> ApiResult<Value> {
    let users = st.conn().query_row("SELECT COUNT(*) FROM users", [], |r| r.get::<_, i64>(0))?;
    Ok(Json(json!({
        "name": "Apiferry",
        "version": env!("CARGO_PKG_VERSION"),
        "needs_setup": users == 0,
        "signup_open": users == 0 || st.allow_signup,
        "team_url": st.team_url,
    })))
}

pub async fn register(State(st): S, Json(b): Json<Register>) -> ApiResult<Value> {
    let (name, email) = validate_account(&b.name, &b.email, &b.password)?;
    // Check before the (expensive) hash, so a closed server does no work for strangers.
    let first = db::user_count(&st.conn())? == 0;
    if first {
        let expected = st.setup_code.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(code) = expected {
            if !b.setup_code.trim().eq_ignore_ascii_case(&code) {
                return Err(ApiError::new(StatusCode::FORBIDDEN, "Wrong setup code. It's printed in the server's console (or log) on first start."));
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
        db::create_user(&c, &name, &email, &hash, first)?
    };
    let token = new_session(&st, &user)?;
    Ok(Json(json!({ "token": token, "user": user })))
}

pub async fn login(State(st): S, Json(b): Json<Login>) -> ApiResult<Value> {
    let email = b.email.trim().to_lowercase();
    if too_many_attempts(&st, &email) {
        return Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, "Too many failed sign-ins. Wait 15 minutes and try again."));
    }
    let found = db::user_by_email(&st.conn(), &email)?;
    // verify even when the user is missing, so timing does not reveal which emails exist
    let dummy = "$argon2id$v=19$m=19456,t=2,p=1$c29tZXNhbHRzb21lc2FsdA$2GbBlG9oLPnZWkG2nqRQqxFJ3EGB5m4sY1n5aRrGXNo";
    let ok = check_password_async(b.password.clone(), found.as_ref().map(|(_, h)| h.clone()).unwrap_or_else(|| dummy.to_string())).await;
    match found {
        Some((user, _)) if ok => {
            note_login(&st, &email, true);
            let token = new_session(&st, &user)?;
            Ok(Json(json!({ "token": token, "user": user })))
        }
        _ => {
            note_login(&st, &email, false);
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
    let teams = db::teams_of(&st.conn(), &u.id)?;
    Ok(Json(Me { user: u, teams }))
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
    validate_account(&u.name, &u.email, &b.new)?;
    let h = hash_password_async(b.new.clone()).await?;
    st.conn().execute("UPDATE users SET pw_hash=? WHERE id=?", [h, u.id.clone()])?;
    // Sign out everywhere else (a stolen session must not survive a password change).
    if let Some(t) = headers.get("authorization").and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")) {
        st.conn().execute("DELETE FROM sessions WHERE user_id=? AND token_hash<>?", [u.id.clone(), hash_token(t)])?;
    }
    Ok(Json(json!({ "ok": true })))
}

// ---------------- admin: users ----------------

fn need_admin(u: &User) -> Result<(), ApiError> {
    if u.is_admin {
        Ok(())
    } else {
        Err(ApiError::forbidden())
    }
}

pub async fn admin_users(State(st): S, AuthUser(u): AuthUser) -> ApiResult<Vec<User>> {
    need_admin(&u)?;
    Ok(Json(db::list_users(&st.conn())?))
}

#[derive(Deserialize)]
pub struct NewUser {
    name: String,
    email: String,
    password: String,
    #[serde(default)]
    is_admin: bool,
}

pub async fn admin_create_user(State(st): S, AuthUser(u): AuthUser, Json(b): Json<NewUser>) -> ApiResult<User> {
    need_admin(&u)?;
    let (name, email) = validate_account(&b.name, &b.email, &b.password)?;
    let hash = hash_password_async(b.password.clone()).await?;
    Ok(Json(db::create_user(&st.conn(), &name, &email, &hash, b.is_admin)?))
}

#[derive(Deserialize)]
pub struct UpdateUser {
    name: Option<String>,
    password: Option<String>,
    is_admin: Option<bool>,
}

pub async fn admin_update_user(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>, Json(b): Json<UpdateUser>) -> ApiResult<Value> {
    need_admin(&u)?;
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
    db::user_by_id(&c, &id)?.ok_or_else(ApiError::not_found)?;
    if let Some(n) = &b.name {
        c.execute("UPDATE users SET name=? WHERE id=?", [clean_name(n, "Name")?, id.clone()])?;
    }
    if let Some(h) = new_hash {
        c.execute("UPDATE users SET pw_hash=? WHERE id=?", [h, id.clone()])?;
        c.execute("DELETE FROM sessions WHERE user_id=?", [id.clone()])?;
    }
    if let Some(a) = b.is_admin {
        if !a && id == u.id {
            return Err(ApiError::bad("You can't remove your own admin rights."));
        }
        c.execute("UPDATE users SET is_admin=? WHERE id=?", rusqlite::params![a as i64, id])?;
    }
    Ok(Json(json!({ "ok": true })))
}

pub async fn admin_delete_user(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>) -> ApiResult<Value> {
    need_admin(&u)?;
    if id == u.id {
        return Err(ApiError::bad("You can't delete your own account."));
    }
    let c = st.conn();
    let sole_owner: i64 = c.query_row(
        "SELECT COUNT(*) FROM team_members m JOIN teams t ON t.id=m.team_id
         WHERE m.user_id=?1 AND m.role='owner' AND t.personal=0
           AND (SELECT COUNT(*) FROM team_members o WHERE o.team_id=m.team_id AND o.role='owner') = 1",
        [id.clone()],
        |r| r.get(0),
    )?;
    if sole_owner > 0 {
        return Err(ApiError::bad("This user is the only owner of a team. Make someone else owner of that team first."));
    }
    // their personal workspace goes with them
    c.execute(
        "DELETE FROM teams WHERE personal=1 AND id IN (SELECT team_id FROM team_members WHERE user_id=?)",
        [id.clone()],
    )?;
    c.execute("DELETE FROM users WHERE id=?", [id.clone()])?;
    drop(c);
    st.emit(Event::TeamsChanged { user_ids: vec![id] });
    Ok(Json(json!({ "ok": true })))
}

// ---------------- teams ----------------

#[derive(Deserialize)]
pub struct TeamName {
    name: String,
}

pub async fn create_team(State(st): S, AuthUser(u): AuthUser, Json(b): Json<TeamName>) -> ApiResult<TeamInfo> {
    if !u.is_admin && !st.users_create_teams {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "Only admins can create teams on this server."));
    }
    let name = clean_name(&b.name, "Team name")?;
    let id = new_id();
    {
        let c = st.conn();
        let tx = c.unchecked_transaction()?;
        tx.execute("INSERT INTO teams(id,name,personal,created_at) VALUES(?,?,0,?)", rusqlite::params![id, name, now()])?;
        tx.execute("INSERT INTO team_members(team_id,user_id,role) VALUES(?,?,'owner')", [id.clone(), u.id.clone()])?;
        tx.commit()?;
    }
    st.emit(Event::TeamsChanged { user_ids: vec![u.id.clone()] });
    Ok(Json(TeamInfo { id, name, role: Role::Owner, personal: false }))
}

pub async fn rename_team(State(st): S, AuthUser(u): AuthUser, Path(tid): Path<String>, Json(b): Json<TeamName>) -> ApiResult<Value> {
    need_manage(&st, &tid, &u)?;
    let name = clean_name(&b.name, "Team name")?;
    let ids = {
        let c = st.conn();
        c.execute("UPDATE teams SET name=? WHERE id=?", [name, tid.clone()])?;
        db::member_ids(&c, &tid)?
    };
    st.emit(Event::TeamsChanged { user_ids: ids });
    Ok(Json(json!({ "ok": true })))
}

pub async fn delete_team(State(st): S, AuthUser(u): AuthUser, Path(tid): Path<String>) -> ApiResult<Value> {
    if !u.is_admin && role(&st, &tid, &u)? != Role::Owner {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "Only the team owner can delete a team."));
    }
    let ids = {
        let c = st.conn();
        let personal: Option<i64> = c.query_row("SELECT personal FROM teams WHERE id=?", [tid.clone()], |r| r.get(0)).optional()?;
        if personal.ok_or_else(ApiError::not_found)? == 1 {
            return Err(ApiError::bad("Your personal workspace can't be deleted."));
        }
        let ids = db::member_ids(&c, &tid)?;
        c.execute("DELETE FROM teams WHERE id=?", [tid.clone()])?;
        ids
    };
    st.emit(Event::TeamsChanged { user_ids: ids });
    Ok(Json(json!({ "ok": true })))
}

pub async fn team_members(State(st): S, AuthUser(u): AuthUser, Path(tid): Path<String>) -> ApiResult<Vec<Member>> {
    role(&st, &tid, &u)?;
    Ok(Json(db::members(&st.conn(), &tid)?))
}

#[derive(Deserialize)]
pub struct AddMember {
    email: String,
    role: Role,
}

pub async fn add_member(State(st): S, AuthUser(u): AuthUser, Path(tid): Path<String>, Json(b): Json<AddMember>) -> ApiResult<Value> {
    let my = need_manage(&st, &tid, &u)?;
    if b.role > my {
        return Err(ApiError::forbidden());
    }
    let ids = {
        let c = st.conn();
        let personal: i64 = c.query_row("SELECT personal FROM teams WHERE id=?", [tid.clone()], |r| r.get(0))?;
        if personal == 1 {
            return Err(ApiError::bad("Create a team to share with others; your personal workspace is just for you."));
        }
        let (target, _) = db::user_by_email(&c, b.email.trim())?
            .ok_or_else(|| ApiError::bad("No user with that email. Ask an admin to create the account first."))?;
        if let Some(cur) = db::role_in(&c, &tid, &target.id)? {
            if cur > my {
                return Err(ApiError::forbidden());
            }
            if cur == Role::Owner && b.role != Role::Owner && owners(&c, &tid)? <= 1 {
                return Err(ApiError::bad("A team needs at least one owner."));
            }
        }
        c.execute(
            "INSERT INTO team_members(team_id,user_id,role) VALUES(?1,?2,?3) ON CONFLICT(team_id,user_id) DO UPDATE SET role=?3",
            [tid.clone(), target.id.clone(), b.role.as_str().into()],
        )?;
        db::member_ids(&c, &tid)?
    };
    st.emit(Event::TeamsChanged { user_ids: ids });
    Ok(Json(json!({ "ok": true })))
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
    let my = need_manage(&st, &tid, &u)?;
    let ids = {
        let c = st.conn();
        let cur = db::role_in(&c, &tid, &uid)?.ok_or_else(ApiError::not_found)?;
        if b.role > my || cur > my {
            return Err(ApiError::forbidden());
        }
        if cur == Role::Owner && b.role != Role::Owner && owners(&c, &tid)? <= 1 {
            return Err(ApiError::bad("A team needs at least one owner."));
        }
        c.execute("UPDATE team_members SET role=? WHERE team_id=? AND user_id=?", [b.role.as_str().to_string(), tid.clone(), uid])?;
        db::member_ids(&c, &tid)?
    };
    st.emit(Event::TeamsChanged { user_ids: ids });
    Ok(Json(json!({ "ok": true })))
}

pub async fn remove_member(State(st): S, AuthUser(u): AuthUser, Path((tid, uid)): Path<(String, String)>) -> ApiResult<Value> {
    let leaving = uid == u.id;
    let my = if leaving { role(&st, &tid, &u)? } else { need_manage(&st, &tid, &u)? };
    let mut ids = {
        let c = st.conn();
        let cur = db::role_in(&c, &tid, &uid)?.ok_or_else(ApiError::not_found)?;
        if !leaving && cur > my {
            return Err(ApiError::forbidden());
        }
        if cur == Role::Owner && owners(&c, &tid)? <= 1 {
            return Err(ApiError::bad("A team needs at least one owner. Make someone else owner first."));
        }
        let personal: i64 = c.query_row("SELECT personal FROM teams WHERE id=?", [tid.clone()], |r| r.get(0))?;
        if personal == 1 {
            return Err(ApiError::bad("You can't leave your personal workspace."));
        }
        c.execute("DELETE FROM team_members WHERE team_id=? AND user_id=?", [tid.clone(), uid.clone()])?;
        db::member_ids(&c, &tid)?
    };
    ids.push(uid);
    st.emit(Event::TeamsChanged { user_ids: ids });
    Ok(Json(json!({ "ok": true })))
}

// ---------------- workspace data ----------------

pub async fn snapshot(State(st): S, AuthUser(u): AuthUser, Path(tid): Path<String>) -> ApiResult<Snapshot> {
    role(&st, &tid, &u)?;
    Ok(Json(db::snapshot(&st.conn(), &tid)?))
}

#[derive(Deserialize)]
pub struct NewCollection {
    name: String,
}

pub async fn create_collection(State(st): S, AuthUser(u): AuthUser, Path(tid): Path<String>, Json(b): Json<NewCollection>) -> ApiResult<Collection> {
    need_edit(&st, &tid, &u)?;
    let col = Collection {
        id: new_id(),
        team_id: tid.clone(),
        name: clean_name(&b.name, "Collection name")?,
        description: String::new(),
        auth: Auth::None,
        variables: vec![],
        rev: 1,
        updated_by: u.name.clone(),
        updated_at: now(),
    };
    db::save_collection(&st.conn(), &col)?;
    st.emit(Event::CollectionUpserted { team_id: tid, collection: col.clone() });
    Ok(Json(col))
}

#[derive(Deserialize)]
pub struct UpdateCollection {
    name: Option<String>,
    description: Option<String>,
    auth: Option<Auth>,
    variables: Option<Vec<KV>>,
    base_rev: Option<i64>,
    #[serde(default)]
    force: bool,
}

pub async fn update_collection(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>, Json(b): Json<UpdateCollection>) -> ApiResult<Collection> {
    let cur = db::get_collection(&st.conn(), &id)?.ok_or_else(ApiError::not_found)?;
    need_edit(&st, &cur.team_id, &u)?;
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
            rev: cur.rev + 1,
            updated_by: u.name.clone(),
            updated_at: now(),
            ..cur
        };
        db::save_collection(&c, &col)?;
        col
    };
    st.emit(Event::CollectionUpserted { team_id: col.team_id.clone(), collection: col.clone() });
    Ok(Json(col))
}

pub async fn delete_collection(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>) -> ApiResult<Value> {
    let cur = db::get_collection(&st.conn(), &id)?.ok_or_else(ApiError::not_found)?;
    need_edit(&st, &cur.team_id, &u)?;
    st.conn().execute("DELETE FROM collections WHERE id=?", [id.clone()])?;
    st.emit(Event::CollectionDeleted { team_id: cur.team_id, id });
    Ok(Json(json!({ "ok": true })))
}

pub async fn duplicate_collection(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>) -> ApiResult<Collection> {
    let (cur, items) = {
        let c = st.conn();
        let cur = db::get_collection(&c, &id)?.ok_or_else(ApiError::not_found)?;
        let items = db::collection_items(&c, &id)?;
        (cur, items)
    };
    need_edit(&st, &cur.team_id, &u)?;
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
    st.emit(Event::CollectionImported { team_id: col.team_id.clone(), collection: col.clone(), items: new_items });
    Ok(Json(col))
}

#[derive(Deserialize)]
pub struct NewItem {
    parent_id: Option<String>,
    name: String,
    data: ItemData,
    sort: Option<f64>,
}

fn team_of_collection(st: &AppState, collection_id: &str) -> Result<String, ApiError> {
    let c = st.conn();
    Ok(db::get_collection(&c, collection_id)?.ok_or_else(ApiError::not_found)?.team_id)
}

pub async fn create_item(State(st): S, AuthUser(u): AuthUser, Path(cid): Path<String>, Json(b): Json<NewItem>) -> ApiResult<Item> {
    let team_id = team_of_collection(&st, &cid)?;
    need_edit(&st, &team_id, &u)?;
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
            data: b.data,
            rev: 1,
            updated_by: u.name.clone(),
            updated_at: now(),
        };
        db::save_item(&c, &item)?;
        item
    };
    st.emit(Event::ItemUpserted { team_id, item: item.clone() });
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

pub async fn update_item(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>, Json(b): Json<UpdateItem>) -> ApiResult<Item> {
    let cur = db::get_item(&st.conn(), &id)?.ok_or_else(ApiError::not_found)?;
    let team_id = team_of_collection(&st, &cur.collection_id)?;
    need_edit(&st, &team_id, &u)?;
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
            next.data = d;
        }
        next.rev = cur.rev + 1;
        next.updated_by = u.name.clone();
        next.updated_at = now();
        db::save_item(&c, &next)?;
        next
    };
    st.emit(Event::ItemUpserted { team_id, item: item.clone() });
    Ok(Json(item))
}

pub async fn delete_item(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>) -> ApiResult<Value> {
    let cur = db::get_item(&st.conn(), &id)?.ok_or_else(ApiError::not_found)?;
    let team_id = team_of_collection(&st, &cur.collection_id)?;
    need_edit(&st, &team_id, &u)?;
    let ids = {
        let c = st.conn();
        let all = db::collection_items(&c, &cur.collection_id)?;
        let ids = db::subtree_ids(&all, &id);
        let tx = c.unchecked_transaction()?;
        for i in &ids {
            tx.execute("DELETE FROM items WHERE id=?", [i])?;
        }
        tx.commit()?;
        ids
    };
    st.emit(Event::ItemsDeleted { team_id, ids });
    Ok(Json(json!({ "ok": true })))
}

pub async fn duplicate_item(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>) -> ApiResult<Vec<Item>> {
    let cur = db::get_item(&st.conn(), &id)?.ok_or_else(ApiError::not_found)?;
    let team_id = team_of_collection(&st, &cur.collection_id)?;
    need_edit(&st, &team_id, &u)?;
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
    st.emit(Event::ItemsUpserted { team_id, items: created.clone() });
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

pub async fn create_env(State(st): S, AuthUser(u): AuthUser, Path(tid): Path<String>, Json(b): Json<EnvBody>) -> ApiResult<Environment> {
    need_edit(&st, &tid, &u)?;
    let env = Environment {
        id: new_id(),
        team_id: tid.clone(),
        name: clean_name(b.name.as_deref().unwrap_or("New Environment"), "Environment name")?,
        variables: b.variables.unwrap_or_default().into_iter().filter(|v| !v.is_blank()).collect(),
        rev: 1,
        updated_by: u.name.clone(),
        updated_at: now(),
    };
    db::save_env(&st.conn(), &env)?;
    st.emit(Event::EnvironmentUpserted { team_id: tid, environment: env.clone() });
    Ok(Json(env))
}

pub async fn update_env(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>, Json(b): Json<EnvBody>) -> ApiResult<Environment> {
    let cur = db::get_env(&st.conn(), &id)?.ok_or_else(ApiError::not_found)?;
    need_edit(&st, &cur.team_id, &u)?;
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
    st.emit(Event::EnvironmentUpserted { team_id: env.team_id.clone(), environment: env.clone() });
    Ok(Json(env))
}

pub async fn delete_env(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>) -> ApiResult<Value> {
    let cur = db::get_env(&st.conn(), &id)?.ok_or_else(ApiError::not_found)?;
    need_edit(&st, &cur.team_id, &u)?;
    st.conn().execute("DELETE FROM environments WHERE id=?", [id.clone()])?;
    st.emit(Event::EnvironmentDeleted { team_id: cur.team_id, id });
    Ok(Json(json!({ "ok": true })))
}

// import / export

#[derive(Deserialize)]
pub struct ImportBody {
    text: String,
}

pub async fn import(State(st): S, AuthUser(u): AuthUser, Path(tid): Path<String>, Json(b): Json<ImportBody>) -> ApiResult<Value> {
    need_edit(&st, &tid, &u)?;
    let result = apiferry_core::import::import_any(&b.text).map_err(ApiError::bad)?;
    let summary = store_import(&st, &tid, &u, &result)?;
    Ok(Json(json!({ "format": result.format, "imported": summary, "warnings": result.warnings })))
}

#[derive(Deserialize)]
pub struct ImportUrlBody {
    url: String,
    #[serde(default)]
    insecure: bool,
}

/// Import from a link: a spec / export URL or a Swagger UI / ReDoc docs page.
pub async fn import_url(State(st): S, AuthUser(u): AuthUser, Path(tid): Path<String>, Json(b): Json<ImportUrlBody>) -> ApiResult<Value> {
    need_edit(&st, &tid, &u)?;
    let r = apiferry_core::import::remote::import_url(&b.url, b.insecure).await.map_err(ApiError::bad)?;
    let summary = store_import(&st, &tid, &u, &r.result)?;
    Ok(Json(json!({ "format": r.result.format, "imported": summary, "sources": r.sources, "warnings": r.result.warnings })))
}

fn store_import(st: &AppState, tid: &str, u: &User, result: &apiferry_core::import::ImportResult) -> Result<Vec<Value>, ApiError> {
    let mut summary = vec![];
    for imp in &result.collections {
        let (col, items) = db::insert_imported(&st.conn(), tid, imp, &u.name)?;
        summary.push(json!({ "kind": "collection", "name": col.name, "requests": imp.request_count() }));
        st.emit(Event::CollectionImported { team_id: tid.to_string(), collection: col, items });
    }
    for e in &result.environments {
        let env = Environment {
            id: new_id(),
            team_id: tid.to_string(),
            name: if e.name.trim().is_empty() { "Imported environment".into() } else { e.name.clone() },
            variables: e.variables.clone(),
            rev: 1,
            updated_by: u.name.clone(),
            updated_at: now(),
        };
        db::save_env(&st.conn(), &env)?;
        summary.push(json!({ "kind": "environment", "name": env.name }));
        st.emit(Event::EnvironmentUpserted { team_id: tid.to_string(), environment: env });
    }
    Ok(summary)
}

pub async fn export_collection(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>) -> ApiResult<Value> {
    let (col, items) = {
        let c = st.conn();
        let col = db::get_collection(&c, &id)?.ok_or_else(ApiError::not_found)?;
        let items = db::collection_items(&c, &id)?;
        (col, items)
    };
    role(&st, &col.team_id, &u)?;
    Ok(Json(apiferry_core::import::postman::export_collection(&col, &items)))
}

pub async fn export_env(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>) -> ApiResult<Value> {
    let env = db::get_env(&st.conn(), &id)?.ok_or_else(ApiError::not_found)?;
    role(&st, &env.team_id, &u)?;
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

fn random_hex(bytes: usize) -> Result<String, ApiError> {
    let mut b = vec![0u8; bytes];
    getrandom::getrandom(&mut b).map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "random"))?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

pub async fn list_tokens(State(st): S, AuthUser(u): AuthUser) -> ApiResult<Value> {
    let c = st.conn();
    let mut q = c.prepare("SELECT id,name,created_at,last_used FROM api_tokens WHERE user_id=? ORDER BY created_at DESC")?;
    let rows: Vec<Value> = q
        .query_map([u.id.clone()], |r| {
            Ok(json!({ "id": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?, "created_at": r.get::<_, i64>(2)?, "last_used": r.get::<_, i64>(3)? }))
        })?
        .collect::<Result<_, _>>()?;
    Ok(Json(json!(rows)))
}

#[derive(Deserialize)]
pub struct NewToken {
    name: String,
}

/// The token is shown once; only its hash is stored.
pub async fn create_token(State(st): S, AuthUser(u): AuthUser, Json(b): Json<NewToken>) -> ApiResult<Value> {
    let name = clean_name(&b.name, "Token name")?;
    let token = format!("af_{}", random_hex(24)?);
    let id = new_id();
    st.conn().execute(
        "INSERT INTO api_tokens(id,token_hash,user_id,name,created_at) VALUES(?,?,?,?,?)",
        rusqlite::params![id, hash_token(&token), u.id, name, now()],
    )?;
    Ok(Json(json!({ "id": id, "name": name, "token": token })))
}

pub async fn delete_token(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>) -> ApiResult<Value> {
    let n = st.conn().execute("DELETE FROM api_tokens WHERE id=? AND user_id=?", [id, u.id])?;
    if n == 0 {
        return Err(ApiError::not_found());
    }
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
    let my = need_manage(&st, &tid, &u)?;
    if b.role > my || b.role == Role::Owner {
        return Err(ApiError::bad("Invite links can give at most the Admin role, and not more than your own."));
    }
    let days = b.days.unwrap_or(7).clamp(1, 30);
    let max_uses = b.max_uses.unwrap_or(25).clamp(1, 500);
    let token = random_hex(18)?;
    let id = new_id();
    {
        let c = st.conn();
        let personal: i64 = c.query_row("SELECT personal FROM teams WHERE id=?", [tid.clone()], |r| r.get(0))?;
        if personal == 1 {
            return Err(ApiError::bad("Create a team to invite people; your personal workspace is just for you."));
        }
        c.execute(
            "INSERT INTO invites(id,token_hash,team_id,role,created_by,created_at,expires_at,max_uses) VALUES(?,?,?,?,?,?,?,?)",
            rusqlite::params![id, hash_token(&token), tid, b.role.as_str(), u.name, now(), now() + days * 86400, max_uses],
        )?;
    }
    Ok(Json(json!({ "id": id, "token": token, "role": b.role, "expires_at": now() + days * 86400, "max_uses": max_uses })))
}

pub async fn list_invites(State(st): S, AuthUser(u): AuthUser, Path(tid): Path<String>) -> ApiResult<Value> {
    need_manage(&st, &tid, &u)?;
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
    need_manage(&st, &tid, &u)?;
    st.conn().execute("DELETE FROM invites WHERE id=?", [id])?;
    Ok(Json(json!({ "ok": true })))
}

/// (invite id, team id, team name, role) of a usable invite.
fn find_invite(st: &AppState, token: &str) -> Result<(String, String, String, Role), ApiError> {
    let c = st.conn();
    let row: Option<(String, String, String, String)> = c
        .query_row(
            "SELECT i.id,i.team_id,t.name,i.role FROM invites i JOIN teams t ON t.id=i.team_id WHERE i.token_hash=? AND i.expires_at > ? AND i.uses < i.max_uses",
            rusqlite::params![hash_token(token), now()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let (id, tid, name, role) = row.ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "This invite link is invalid, used up or expired. Ask for a new one."))?;
    Ok((id, tid, name, Role::parse(&role).unwrap_or(Role::Viewer)))
}

/// Public: what an invite link is for (shown before joining).
pub async fn invite_info(State(st): S, Path(token): Path<String>) -> ApiResult<Value> {
    let (_, _, team, role) = find_invite(&st, &token)?;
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
pub async fn accept_invite(State(st): S, headers: axum::http::HeaderMap, Path(token): Path<String>, Json(b): Json<AcceptInvite>) -> ApiResult<Value> {
    let (invite_id, tid, team, role) = find_invite(&st, &token)?;
    let signed_in = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .and_then(|t| user_for_token(&st, t));
    let (user, session) = match signed_in {
        Some(u) => (u, None),
        None => {
            let (Some(name), Some(email), Some(password)) = (b.name, b.email, b.password) else {
                return Err(ApiError::bad("Enter your name, email and a password to join."));
            };
            let (name, email) = validate_account(&name, &email, &password)?;
            if db::user_by_email(&st.conn(), &email)?.is_some() {
                return Err(ApiError::new(StatusCode::CONFLICT, "That email already has an account. Sign in first, then open the invite link again."));
            }
            let hash = hash_password_async(password).await?;
            let user = db::create_user(&st.conn(), &name, &email, &hash, false)?;
            let s = new_session(&st, &user)?;
            (user, Some(s))
        }
    };
    let ids = {
        let c = st.conn();
        let tx = c.unchecked_transaction()?;
        // Use the invite atomically (two people racing for the last use: one wins).
        let n = tx.execute("UPDATE invites SET uses=uses+1 WHERE id=? AND uses < max_uses AND expires_at > ?", rusqlite::params![invite_id, now()])?;
        if n == 0 {
            return Err(ApiError::new(StatusCode::GONE, "This invite link was just used up. Ask for a new one."));
        }
        // Never lower an existing role through an invite.
        let cur = db::role_in(&tx, &tid, &user.id)?;
        if cur.is_none_or(|r| r < role) {
            tx.execute(
                "INSERT INTO team_members(team_id,user_id,role) VALUES(?1,?2,?3) ON CONFLICT(team_id,user_id) DO UPDATE SET role=?3",
                [tid.clone(), user.id.clone(), role.as_str().into()],
            )?;
        }
        tx.commit()?;
        db::member_ids(&c, &tid)?
    };
    st.emit(Event::TeamsChanged { user_ids: ids });
    Ok(Json(json!({ "team_id": tid, "team": team, "role": role, "token": session, "user": user })))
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
    let from_team = team_of_collection(&st, &cur.collection_id)?;
    let to_team = team_of_collection(&st, &b.collection_id)?;
    need_edit(&st, &from_team, &u)?;
    need_edit(&st, &to_team, &u)?;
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
    if from_team != to_team {
        st.emit(Event::ItemsDeleted { team_id: from_team, ids: removed });
    }
    st.emit(Event::ItemsUpserted { team_id: to_team, items: moved.clone() });
    Ok(Json(moved))
}
