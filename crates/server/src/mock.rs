//! Mock servers, as in Postman: /mock/{token}/<path> answers with a saved example of the
//! collection's request that matches the method and path. `x-mock-response-name` or
//! `x-mock-response-code` pick a particular example; otherwise the first 2xx one.
use crate::api::{need_edit_col, random_hex, role, ApiError, ApiResult, AuthUser, S};
use crate::db::{self, now};
use apiferry_core::*;
use axum::body::Body as AxBody;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};

pub async fn info(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>) -> ApiResult<Value> {
    let col = db::get_collection(&st.conn(), &id)?.ok_or_else(ApiError::not_found)?;
    role(&st, &col.workspace_id, &u)?;
    let t: Option<String> = st.conn().query_row("SELECT token FROM mocks WHERE collection_id=?1", [&id], |r| r.get(0)).optional()?;
    Ok(Json(json!({ "token": t })))
}

pub async fn create(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>) -> ApiResult<Value> {
    let col = db::get_collection(&st.conn(), &id)?.ok_or_else(ApiError::not_found)?;
    need_edit_col(&st, &col.workspace_id, &id, &u)?;
    let token = random_hex(12)?;
    st.conn().execute(
        "INSERT INTO mocks(collection_id,token,created_by,created_at) VALUES(?1,?2,?3,?4)
         ON CONFLICT(collection_id) DO UPDATE SET token=?2, created_by=?3, created_at=?4",
        params![id, token, u.name, now()],
    )?;
    st.audit(&u, "mock.create", format!("mock server for \"{}\" in ws:{}", col.name, col.workspace_id));
    Ok(Json(json!({ "token": token })))
}

pub async fn remove(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>) -> ApiResult<Value> {
    let col = db::get_collection(&st.conn(), &id)?.ok_or_else(ApiError::not_found)?;
    need_edit_col(&st, &col.workspace_id, &id, &u)?;
    st.conn().execute("DELETE FROM mocks WHERE collection_id=?1", [&id])?;
    st.audit(&u, "mock.delete", format!("mock server for \"{}\" in ws:{}", col.name, col.workspace_id));
    Ok(Json(json!({ "ok": true })))
}

/// The path part of a saved request's URL, as segments; None = matches any one segment.
fn pattern(url: &str) -> Vec<Option<String>> {
    let mut u = url.trim();
    u = u.split(['?', '#']).next().unwrap_or("");
    // {{baseUrl}}/pets → /pets; https://host/v1/pets → /v1/pets
    if u.starts_with("{{") {
        if let Some(end) = u.find("}}") {
            u = &u[end + 2..];
        }
    } else if let Some(i) = u.find("://") {
        let rest = &u[i + 3..];
        u = rest.find('/').map(|j| &rest[j..]).unwrap_or("");
    } else if !u.starts_with('/') {
        u = u.find('/').map(|j| &u[j..]).unwrap_or("");
    }
    u.split('/')
        .filter(|s| !s.is_empty())
        .map(|s| if s.starts_with(':') || s.contains("{{") || (s.starts_with('{') && s.ends_with('}')) { None } else { Some(s.to_string()) })
        .collect()
}

/// Higher is better; None = no match. Fixed segments beat variables.
fn score(pat: &[Option<String>], path: &[&str]) -> Option<usize> {
    if pat.len() != path.len() {
        return None;
    }
    let mut n = 1;
    for (p, s) in pat.iter().zip(path) {
        match p {
            Some(p) if p == s || p.eq_ignore_ascii_case(s) => n += 2,
            Some(_) => return None,
            None => n += 1,
        }
    }
    Some(n)
}

fn pick<'a>(items: &'a [Item], method: &str, path: &str, headers: &HeaderMap) -> Option<(&'a Item, &'a Example)> {
    let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let want_name = headers.get("x-mock-response-name").and_then(|v| v.to_str().ok());
    let want_code = headers.get("x-mock-response-code").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<u16>().ok());
    let mut best: Option<(usize, &Item, &Example)> = None;
    for it in items {
        let ItemData::Request(r) = &it.data else { continue };
        if !r.method.eq_ignore_ascii_case(method) || r.examples.is_empty() {
            continue;
        }
        let Some(sc) = score(&pattern(&r.url), &segs) else { continue };
        let ex = if let Some(n) = want_name {
            r.examples.iter().find(|e| e.name == n)
        } else if let Some(c) = want_code {
            r.examples.iter().find(|e| e.status == c)
        } else {
            r.examples.iter().find(|e| (200..300).contains(&e.status)).or(r.examples.first())
        };
        let Some(ex) = ex else { continue };
        if best.as_ref().is_none_or(|b| sc > b.0) {
            best = Some((sc, it, ex));
        }
    }
    best.map(|(_, i, e)| (i, e))
}

async fn answer(st: &crate::AppState, token: &str, method: Method, path: &str, headers: HeaderMap) -> Response {
    let not_found = |name: &str, msg: String| (StatusCode::NOT_FOUND, Json(json!({ "error": { "name": name, "message": msg } }))).into_response();
    if token.len() != 24 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return not_found("mockNotFound", "No mock server here".into());
    }
    let found = {
        let c = st.conn();
        let id: Option<String> = c.query_row("SELECT collection_id FROM mocks WHERE token=?1", [token], |r| r.get(0)).optional().ok().flatten();
        id.and_then(|id| db::collection_items(&c, &id).ok())
    };
    let Some(items) = found else {
        return not_found("mockNotFound", "No mock server here (it may have been deleted)".into());
    };
    // a preflight gets the CORS layer's answer; anything else needs an example
    let Some((_, ex)) = pick(&items, method.as_str(), path, &headers) else {
        return not_found("mockRequestNotFoundError", format!("No saved example matches {} /{}. Save a response as an example of the request, then call it again.", method, path.trim_start_matches('/')));
    };
    let mut resp = Response::new(AxBody::from(ex.body.clone()));
    *resp.status_mut() = StatusCode::from_u16(ex.status).unwrap_or(StatusCode::OK);
    let h = resp.headers_mut();
    for (k, v) in &ex.headers {
        let lk = k.to_ascii_lowercase();
        if ["content-length", "transfer-encoding", "connection", "content-encoding"].contains(&lk.as_str()) || lk.starts_with("access-control-") {
            continue;
        }
        if let (Ok(k), Ok(v)) = (HeaderName::from_bytes(k.as_bytes()), HeaderValue::from_str(v)) {
            h.append(k, v);
        }
    }
    if !h.contains_key("content-type") {
        let t = ex.body.trim_start();
        let ct = if t.starts_with('{') || t.starts_with('[') { "application/json" } else { "text/plain; charset=utf-8" };
        h.insert("content-type", HeaderValue::from_static(ct));
    }
    h.insert("x-apiferry-mock-example", HeaderValue::from_str(&ex.name).unwrap_or(HeaderValue::from_static("example")));
    resp
}

pub async fn serve(State(st): S, method: Method, headers: HeaderMap, Path((token, path)): Path<(String, String)>) -> Response {
    answer(&st, &token, method, &path, headers).await
}

pub async fn serve_root(State(st): S, method: Method, headers: HeaderMap, Path(token): Path<String>) -> Response {
    answer(&st, &token, method, "", headers).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn patterns() {
        assert_eq!(pattern("{{baseUrl}}/pets/:id?x=1"), vec![Some("pets".into()), None]);
        assert_eq!(pattern("https://api.x.com/v1/pets/{{id}}"), vec![Some("v1".into()), Some("pets".into()), None]);
        assert_eq!(score(&pattern("{{u}}/pets/:id"), &["pets", "7"]), Some(4));
        assert!(score(&pattern("{{u}}/pets/mine"), &["pets", "mine"]) > score(&pattern("{{u}}/pets/:id"), &["pets", "mine"]));
        assert_eq!(score(&pattern("{{u}}/pets"), &["owners"]), None);
    }
}
