//! Forgot password, without email.
//!
//! A person clicks "Forgot password?" and types their email. Admins see the request at once
//! (Server admin → Requests) with the time and the address it came from. An admin who knows it
//! is really that person clicks Approve and gets a short code to tell them in person or in chat.
//! The person types the code and a new password. An admin can also make a code straight from
//! Users ("Reset password"), with no request first.
//!
//! The code goes from the admin to the real person, never back to whoever asked, so a stranger
//! on the network who asks in someone else's name gets nothing. A code works once, for 15
//! minutes, and for at most 5 tries. Only its hash is stored.
use crate::api::{self, hash_token, ApiError, ApiResult, AuthUser, Peer, S};
use crate::db::{self, new_id, now};
use apiferry_core::Event;
use axum::extract::Path;
use axum::http::StatusCode;
use axum::Json;
use rusqlite::OptionalExtension;
use serde::Deserialize;
use serde_json::{json, Value};

/// How long an approved code works.
pub const CODE_TTL: i64 = 15 * 60;
/// Wrong codes before a code stops working.
const MAX_TRIES: i64 = 5;
/// One open request per person within this time; asking again just keeps the first one.
const REQUEST_GAP: i64 = 10 * 60;
/// Requests older than this are no longer shown.
const REQUEST_TTL: i64 = 24 * 3600;
/// Requests from one address per hour (forgot-password is open to anyone on the network).
const PER_IP_HOUR: usize = 10;
/// No 0/O, 1/I/L: a code is read out loud or copied by hand.
const ALPHABET: &[u8] = b"23456789ABCDEFGHJKMNPQRSTUVWXYZ";

pub const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS reset_requests(
       id TEXT PRIMARY KEY,
       user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
       ip TEXT NOT NULL DEFAULT '',
       created_at INTEGER NOT NULL,
       -- pending | approved | used | denied
       status TEXT NOT NULL DEFAULT 'pending',
       code_hash TEXT,
       approved_by TEXT NOT NULL DEFAULT '',
       expires_at INTEGER NOT NULL DEFAULT 0,
       tries INTEGER NOT NULL DEFAULT 0);
    CREATE INDEX IF NOT EXISTS reset_requests_by_user ON reset_requests(user_id, status);
    -- someone with an account but no team: one request per person (a denial is remembered)
    CREATE TABLE IF NOT EXISTS access_requests(
       user_id TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
       created_at INTEGER NOT NULL,
       -- pending | denied
       status TEXT NOT NULL DEFAULT 'pending');";

/// `K7M-P2X`: 6 characters, about 30 bits. With 5 tries a guess has a 1 in 200 million chance.
fn new_code() -> Result<String, ApiError> {
    let hex = api::random_hex(6)?;
    let bytes: Vec<u8> = (0..6)
        .map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap_or(0))
        .collect();
    let s: String = bytes.iter().map(|b| ALPHABET[*b as usize % ALPHABET.len()] as char).collect();
    Ok(format!("{}-{}", &s[..3], &s[3..]))
}

/// What a person types: any case, with or without the dash or spaces.
fn normalize(code: &str) -> String {
    let s: String = code
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_uppercase();
    if s.len() == 6 {
        format!("{}-{}", &s[..3], &s[3..])
    } else {
        s
    }
}

/// Everything waiting for an admin: password resets and team access.
fn pending_count(c: &rusqlite::Connection) -> u32 {
    c.query_row(
        "SELECT (SELECT COUNT(*) FROM reset_requests WHERE status='pending' AND created_at>?)
              + (SELECT COUNT(*) FROM access_requests WHERE status='pending')",
        [now() - REQUEST_TTL],
        |r| r.get::<_, i64>(0),
    )
    .unwrap_or(0) as u32
}

/// Someone signed in with no team: ask the admins (once) to add them to one. Returns whether
/// the request is still waiting (false once denied).
pub fn ask_access(st: &crate::AppState, u: &apiferry_core::User) -> bool {
    let (added, status) = {
        let c = st.conn();
        let added = c
            .execute("INSERT OR IGNORE INTO access_requests(user_id, created_at) VALUES(?, ?)", rusqlite::params![u.id, now()])
            .unwrap_or(0);
        let status: String = c
            .query_row("SELECT status FROM access_requests WHERE user_id=?", [&u.id], |r| r.get(0))
            .unwrap_or_default();
        (added, status)
    };
    if added > 0 {
        st.audit(u, "access.request", "asked to join a team");
        announce(st);
    }
    status == "pending"
}

/// They are in a team now: the request is done.
pub fn access_granted(st: &crate::AppState, user_id: &str) {
    let gone = st.conn().execute("DELETE FROM access_requests WHERE user_id=?", [user_id]).unwrap_or(0);
    if gone > 0 {
        announce(st);
    }
}

/// `DELETE /admin/access-requests/{user_id}`: say no (remembered, so it isn't asked again).
pub async fn deny_access(axum::extract::State(st): S, AuthUser(u): AuthUser, Path(uid): Path<String>) -> ApiResult<Value> {
    api::need_admin(&u)?;
    let n = st.conn().execute("UPDATE access_requests SET status='denied' WHERE user_id=? AND status='pending'", [&uid])?;
    if n > 0 {
        st.audit(&u, "access.deny", format!("user:{uid}"));
        announce(&st);
    }
    Ok(Json(json!({ "ok": true })))
}

/// Tell connected admins how many requests wait (the badge on Server admin).
fn announce(st: &crate::AppState) {
    let pending = pending_count(&st.conn());
    st.emit(Event::ResetRequests { pending });
}

#[derive(Deserialize)]
pub struct Forgot {
    email: String,
}

/// `POST /auth/forgot`. Always the same answer, so it can't be used to find out who has an account.
pub async fn forgot(axum::extract::State(st): S, Peer(ip): Peer, Json(b): Json<Forgot>) -> ApiResult<Value> {
    let email = b.email.trim().to_lowercase();
    let answer = Json(json!({ "ok": true, "minutes": CODE_TTL / 60 }));
    if email.is_empty() || email.len() > 200 {
        return Err(ApiError::bad("Enter your email."));
    }
    {
        let mut seen = st.reset_ips.lock().unwrap_or_else(|e| e.into_inner());
        let list = seen.entry(ip.clone()).or_default();
        list.retain(|t| now() - t < 3600);
        if list.len() >= PER_IP_HOUR {
            return Err(ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "Too many requests from this computer. Try again in an hour, or ask your admin directly.",
            ));
        }
        list.push(now());
        if seen.len() > 10_000 {
            seen.retain(|_, l| l.iter().any(|t| now() - t < 3600));
        }
    }
    let user = db::user_by_email(&st.conn(), &email)?.map(|(u, _)| u);
    let Some(user) = user else {
        st.audit_as(
            email.chars().take(120).collect::<String>(),
            &ip,
            "password.forgot",
            "no such account",
        );
        return Ok(answer);
    };
    let fresh = {
        let c = st.conn();
        let open: Option<String> = c
            .query_row(
                "SELECT id FROM reset_requests WHERE user_id=? AND status='pending' AND created_at>?",
                rusqlite::params![user.id, now() - REQUEST_GAP],
                |r| r.get(0),
            )
            .optional()?;
        if open.is_none() {
            c.execute(
                "INSERT INTO reset_requests(id,user_id,ip,created_at) VALUES(?,?,?,?)",
                rusqlite::params![new_id(), user.id, ip, now()],
            )?;
        }
        open.is_none()
    };
    if fresh {
        st.audit_as(
            crate::audit::label(&user),
            &ip,
            "password.forgot",
            "asked the admins for a reset code",
        );
        announce(&st);
    }
    Ok(answer)
}

#[derive(Deserialize)]
pub struct Reset {
    email: String,
    code: String,
    password: String,
}

/// `POST /auth/reset`: the code from the admin and a new password. Signs the person out
/// everywhere and ends their API tokens (whoever knew the old password keeps nothing).
pub async fn reset(axum::extract::State(st): S, Peer(ip): Peer, Json(b): Json<Reset>) -> ApiResult<Value> {
    let email = b.email.trim().to_lowercase();
    let code = normalize(&b.code);
    let wrong = || ApiError::bad("That code is not right, or it has expired. Ask your admin for a new one.");
    let Some((user, _)) = db::user_by_email(&st.conn(), &email)? else {
        return Err(wrong());
    };
    // the newest approved code of this person
    let row: Option<(String, String, i64, i64)> = st
        .conn()
        .query_row(
            "SELECT id, code_hash, expires_at, tries FROM reset_requests
             WHERE user_id=? AND status='approved' ORDER BY expires_at DESC LIMIT 1",
            [&user.id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let Some((id, hash, expires, tries)) = row else {
        return Err(wrong());
    };
    if expires < now() || tries >= MAX_TRIES {
        return Err(wrong());
    }
    if hash_token(&code) != hash {
        st.conn().execute("UPDATE reset_requests SET tries=tries+1 WHERE id=?", [&id])?;
        st.audit_as(crate::audit::label(&user), &ip, "password.reset_failed", "wrong code");
        return Err(wrong());
    }
    let name = user.name.clone();
    api::validate_account(&name, &email, &b.password)?;
    let h = api::hash_password_async(b.password.clone()).await?;
    {
        let c = st.conn();
        let tx = c.unchecked_transaction()?;
        // the code is spent even if someone raced us here with the same one
        let n = tx.execute("UPDATE reset_requests SET status='used' WHERE id=? AND status='approved'", [&id])?;
        if n == 0 {
            return Err(wrong());
        }
        tx.execute("UPDATE users SET pw_hash=?, must_change=0 WHERE id=?", [&h, &user.id])?;
        tx.execute("DELETE FROM sessions WHERE user_id=?", [&user.id])?;
        tx.execute("DELETE FROM api_tokens WHERE user_id=?", [&user.id])?;
        // any other open request of theirs is answered now
        tx.execute(
            "UPDATE reset_requests SET status='used' WHERE user_id=? AND status IN ('pending','approved')",
            [&user.id],
        )?;
        tx.commit()?;
    }
    st.audit_as(crate::audit::label(&user), &ip, "password.reset", "with a code from an admin");
    announce(&st);
    Ok(Json(json!({ "ok": true })))
}

/// `GET /admin/reset-requests`: open requests, newest first.
pub async fn list(axum::extract::State(st): S, AuthUser(u): AuthUser) -> ApiResult<Value> {
    api::need_admin(&u)?;
    let c = st.conn();
    let mut q = c.prepare(
        "SELECT r.id, r.ip, r.created_at, u.id, u.name, u.email FROM reset_requests r JOIN users u ON u.id=r.user_id
         WHERE r.status='pending' AND r.created_at>? ORDER BY r.created_at DESC LIMIT 100",
    )?;
    let rows = q
        .query_map([now() - REQUEST_TTL], |r| {
            Ok(json!({
                "id": r.get::<_, String>(0)?, "ip": r.get::<_, String>(1)?, "created_at": r.get::<_, i64>(2)?,
                "user": { "id": r.get::<_, String>(3)?, "name": r.get::<_, String>(4)?, "email": r.get::<_, String>(5)? },
            }))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut q = c.prepare(
        "SELECT a.created_at, u.id, u.name, u.email FROM access_requests a JOIN users u ON u.id=a.user_id
         WHERE a.status='pending' ORDER BY a.created_at DESC LIMIT 100",
    )?;
    let access = q
        .query_map([], |r| {
            Ok(json!({ "created_at": r.get::<_, i64>(0)?,
                "user": { "id": r.get::<_, String>(1)?, "name": r.get::<_, String>(2)?, "email": r.get::<_, String>(3)? } }))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Json(json!({ "requests": rows, "access": access })))
}

/// Make an approved code for a person (every older code of theirs stops working).
fn issue(st: &crate::AppState, admin: &apiferry_core::User, user_id: &str, request: Option<&str>) -> Result<Value, ApiError> {
    let code = new_code()?;
    let expires = now() + CODE_TTL;
    let (name, email) = {
        let c = st.conn();
        let who: Option<(String, String)> = c
            .query_row("SELECT name, email FROM users WHERE id=?", [user_id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()?;
        let Some(who) = who else {
            return Err(ApiError::not_found());
        };
        let tx = c.unchecked_transaction()?;
        tx.execute(
            "UPDATE reset_requests SET status='used' WHERE user_id=? AND status='approved'",
            [user_id],
        )?;
        match request {
            Some(id) => {
                let n = tx.execute(
                    "UPDATE reset_requests SET status='approved', code_hash=?, approved_by=?, expires_at=?, tries=0
                     WHERE id=? AND user_id=? AND status='pending'",
                    rusqlite::params![hash_token(&code), admin.name, expires, id, user_id],
                )?;
                if n == 0 {
                    return Err(ApiError::new(StatusCode::CONFLICT, "Another admin already answered this request."));
                }
                tx.execute(
                    "UPDATE reset_requests SET status='used' WHERE user_id=? AND status='pending'",
                    [user_id],
                )?;
            }
            None => {
                tx.execute(
                    "INSERT INTO reset_requests(id,user_id,ip,created_at,status,code_hash,approved_by,expires_at)
                     VALUES(?,?,'',?,'approved',?,?,?)",
                    rusqlite::params![new_id(), user_id, now(), hash_token(&code), admin.name, expires],
                )?;
            }
        }
        tx.commit()?;
        who
    };
    st.audit(admin, "password.code", format!("{name} <{email}>"));
    announce(st);
    Ok(json!({ "code": code, "email": email, "name": name, "expires_at": expires, "minutes": CODE_TTL / 60 }))
}

/// `POST /admin/reset-requests/{id}/approve` → `{ code, email, name, expires_at }`.
pub async fn approve(axum::extract::State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>) -> ApiResult<Value> {
    api::need_admin(&u)?;
    let user_id: Option<String> = st
        .conn()
        .query_row("SELECT user_id FROM reset_requests WHERE id=?", [&id], |r| r.get(0))
        .optional()?;
    let Some(user_id) = user_id else {
        return Err(ApiError::not_found());
    };
    Ok(Json(issue(&st, &u, &user_id, Some(&id))?))
}

/// `DELETE /admin/reset-requests/{id}`: turn a request down (someone asked in another's name).
pub async fn deny(axum::extract::State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>) -> ApiResult<Value> {
    api::need_admin(&u)?;
    let n = st
        .conn()
        .execute("UPDATE reset_requests SET status='denied' WHERE id=? AND status='pending'", [&id])?;
    if n == 0 {
        return Err(ApiError::not_found());
    }
    st.audit(&u, "password.denied", id);
    announce(&st);
    Ok(Json(json!({ "ok": true })))
}

/// `POST /admin/users/{id}/reset-code`: a code for someone, with no request first.
pub async fn code_for(axum::extract::State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>) -> ApiResult<Value> {
    api::need_admin(&u)?;
    Ok(Json(issue(&st, &u, &id, None)?))
}

/// `GET /admin/reset-requests/count`: for the badge when the app starts.
pub async fn count(axum::extract::State(st): S, AuthUser(u): AuthUser) -> ApiResult<Value> {
    api::need_admin(&u)?;
    Ok(Json(json!({ "pending": pending_count(&st.conn()) })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_readable_and_normalized() {
        for _ in 0..200 {
            let c = new_code().ok().unwrap();
            assert_eq!(c.len(), 7, "{c}");
            assert_eq!(&c[3..4], "-");
            assert!(c.chars().filter(|ch| *ch != '-').all(|ch| ALPHABET.contains(&(ch as u8))), "{c}");
            assert_eq!(normalize(&c.to_lowercase().replace('-', " ")), c);
        }
        assert_eq!(normalize(" k7m p2x "), "K7M-P2X");
    }
}
