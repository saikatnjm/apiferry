//! Read-only links: anyone with the link sees a collection's documentation (no sign-in), and
//! can download it in Postman format. Auth values, secret-looking headers and variable values
//! are hidden; the page is plain HTML made here, so the web app is not involved.
use crate::api::{need_edit_col, random_hex, role, ApiError, ApiResult, AuthUser, S};
use crate::db::{self, now};
use apiferry_core::*;
use axum::extract::{Path, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};

const HIDDEN: &str = "(hidden)";

fn hidden(v: &str) -> String {
    // {{variables}} say nothing secret, and show which variable to set
    if v.trim().is_empty() || (v.trim_start().starts_with("{{") && v.trim_end().ends_with("}}")) { v.to_string() } else { HIDDEN.into() }
}

fn secret_name(k: &str) -> bool {
    let k = k.to_ascii_lowercase();
    ["auth", "token", "key", "secret", "password", "cookie", "session", "signature", "credential"].iter().any(|w| k.contains(w))
}

/// Every string inside an auth, except its kind.
fn redact_auth(a: &Auth) -> Auth {
    fn walk(v: &mut Value) {
        match v {
            Value::Object(m) => {
                for (k, x) in m.iter_mut() {
                    if k == "type" || k == "kind" || k == "grant" || k == "client_auth" || k == "token_url" || k == "add_to" || k == "location" {
                        continue;
                    }
                    walk(x);
                }
            }
            Value::String(s) => *s = hidden(s),
            Value::Array(a) => a.iter_mut().for_each(walk),
            _ => {}
        }
    }
    let mut v = serde_json::to_value(a).unwrap_or(Value::Null);
    walk(&mut v);
    serde_json::from_value(v).unwrap_or(Auth::None)
}

fn redact_kv(list: &[KV]) -> Vec<KV> {
    list.iter().map(|kv| KV { value: if kv.secret || secret_name(&kv.key) { hidden(&kv.value) } else { kv.value.clone() }, ..kv.clone() }).collect()
}

/// What anyone with the link may see.
fn public_copy(col: &Collection, items: &[Item]) -> (Collection, Vec<Item>) {
    let col = Collection {
        auth: redact_auth(&col.auth),
        // URLs are what readers need (baseUrl); anything else could be a key
        variables: col.variables.iter().map(|v| KV { value: if v.value.starts_with("http://") || v.value.starts_with("https://") { v.value.clone() } else { hidden(&v.value) }, ..v.clone() }).collect(),
        ..col.clone()
    };
    let items = items
        .iter()
        .map(|it| {
            let data = match &it.data {
                ItemData::Request(r) => ItemData::Request(RequestData {
                    auth: redact_auth(&r.auth),
                    headers: redact_kv(&r.headers),
                    params: redact_kv(&r.params),
                    body: match &r.body {
                        Body::Binary { file_name, .. } => Body::Binary { file_name: file_name.clone(), data: String::new() },
                        Body::FormData { fields } => Body::FormData { fields: fields.iter().map(|f| FormField { data: String::new(), value: if secret_name(&f.key) { hidden(&f.value) } else { f.value.clone() }, ..f.clone() }).collect() },
                        b => b.clone(),
                    },
                    ..r.clone()
                }),
                ItemData::Folder(f) => ItemData::Folder(FolderData { auth: redact_auth(&f.auth), ..f.clone() }),
            };
            Item { data, ..it.clone() }
        })
        .collect();
    (col, items)
}

pub async fn info(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>) -> ApiResult<Value> {
    let col = db::get_collection(&st.conn(), &id)?.ok_or_else(ApiError::not_found)?;
    role(&st, &col.workspace_id, &u)?;
    let t: Option<(String, String, i64)> =
        st.conn().query_row("SELECT token, created_by, created_at FROM share_links WHERE collection_id=?1", [&id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?;
    Ok(Json(json!({ "token": t.as_ref().map(|t| t.0.clone()), "by": t.as_ref().map(|t| t.1.clone()), "at": t.map(|t| t.2) })))
}

pub async fn create(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>) -> ApiResult<Value> {
    let col = db::get_collection(&st.conn(), &id)?.ok_or_else(ApiError::not_found)?;
    need_edit_col(&st, &col.workspace_id, &id, &u)?;
    let token = random_hex(16)?;
    st.conn().execute(
        "INSERT INTO share_links(collection_id,token,created_by,created_at) VALUES(?1,?2,?3,?4)
         ON CONFLICT(collection_id) DO UPDATE SET token=?2, created_by=?3, created_at=?4",
        params![id, token, u.name, now()],
    )?;
    st.audit(&u, "share.create", format!("read-only link for \"{}\" in ws:{}", col.name, col.workspace_id));
    Ok(Json(json!({ "token": token })))
}

pub async fn revoke(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>) -> ApiResult<Value> {
    let col = db::get_collection(&st.conn(), &id)?.ok_or_else(ApiError::not_found)?;
    need_edit_col(&st, &col.workspace_id, &id, &u)?;
    st.conn().execute("DELETE FROM share_links WHERE collection_id=?1", [&id])?;
    st.audit(&u, "share.revoke", format!("read-only link for \"{}\" in ws:{}", col.name, col.workspace_id));
    Ok(Json(json!({ "ok": true })))
}

fn load(st: &crate::AppState, token: &str) -> Option<(Collection, Vec<Item>)> {
    if token.len() != 32 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let c = st.conn();
    let id: String = c.query_row("SELECT collection_id FROM share_links WHERE token=?1", [token], |r| r.get(0)).optional().ok()??;
    let col = db::get_collection(&c, &id).ok()??;
    let items = db::collection_items(&c, &id).ok()?;
    Some(public_copy(&col, &items))
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn kv_table(title: &str, list: &[KV]) -> String {
    let rows: String = list.iter().filter(|k| k.enabled && !k.key.is_empty()).map(|k| format!("<tr><td><code>{}</code></td><td><code>{}</code></td><td>{}</td></tr>", esc(&k.key), esc(&k.value), esc(&k.description))).collect();
    if rows.is_empty() { String::new() } else { format!("<h4>{title}</h4><table>{rows}</table>") }
}

fn body_html(b: &Body) -> String {
    match b {
        Body::None => String::new(),
        Body::Raw { text, .. } if !text.trim().is_empty() => format!("<h4>Body</h4><pre>{}</pre>", esc(text)),
        Body::GraphQl { query, variables } => format!("<h4>GraphQL</h4><pre>{}</pre>{}", esc(query), if variables.trim().is_empty() { String::new() } else { format!("<pre>{}</pre>", esc(variables)) }),
        Body::UrlEncoded { fields } => kv_table("Body (form, URL-encoded)", fields),
        Body::FormData { fields } => {
            let rows: String = fields.iter().filter(|f| f.enabled).map(|f| format!("<tr><td><code>{}</code></td><td><code>{}</code></td></tr>", esc(&f.key), esc(if f.kind == "file" { "(file)" } else { &f.value }))).collect();
            format!("<h4>Body (form-data)</h4><table>{rows}</table>")
        }
        Body::Binary { file_name, .. } => format!("<h4>Body</h4><p>A file: {}</p>", esc(file_name)),
        _ => String::new(),
    }
}

fn page(col: &Collection, items: &[Item], token: &str) -> String {
    fn walk(items: &[Item], parent: Option<&str>, depth: usize, out: &mut String, toc: &mut String) {
        let mut kids: Vec<&Item> = items.iter().filter(|i| i.parent_id.as_deref() == parent).collect();
        kids.sort_by(|a, b| a.sort.total_cmp(&b.sort));
        for it in kids {
            match &it.data {
                ItemData::Folder(f) => {
                    let h = (depth + 2).min(6);
                    out.push_str(&format!("<section class=\"folder\"><h{h}>{}</h{h}>", esc(&it.name)));
                    if !f.description.trim().is_empty() {
                        out.push_str(&format!("<p class=\"desc\">{}</p>", esc(&f.description)));
                    }
                    toc.push_str(&format!("<li class=\"tf\">{}</li><ul>", esc(&it.name)));
                    walk(items, Some(&it.id), depth + 1, out, toc);
                    toc.push_str("</ul>");
                    out.push_str("</section>");
                }
                ItemData::Request(r) => {
                    let m = esc(&r.method.to_uppercase());
                    toc.push_str(&format!("<li><a href=\"#r-{}\"><span class=\"m m-{m}\">{m}</span> {}</a></li>", it.id, esc(&it.name)));
                    out.push_str(&format!("<article id=\"r-{}\"><h3><span class=\"m m-{m}\">{m}</span> {}</h3><pre class=\"url\">{}</pre>", it.id, esc(&it.name), esc(&r.url)));
                    if !r.description.trim().is_empty() {
                        out.push_str(&format!("<p class=\"desc\">{}</p>", esc(&r.description)));
                    }
                    if !matches!(r.auth, Auth::Inherit | Auth::None) {
                        out.push_str(&format!("<p class=\"muted\">Authorization: {}</p>", esc(r.auth.label())));
                    }
                    out.push_str(&kv_table("Query parameters", &r.params));
                    out.push_str(&kv_table("Headers", &r.headers));
                    out.push_str(&body_html(&r.body));
                    for ex in &r.examples {
                        out.push_str(&format!("<details><summary>Example: {} ({})</summary><pre>{}</pre></details>", esc(&ex.name), ex.status, esc(&ex.body)));
                    }
                    out.push_str("</article>");
                }
            }
        }
    }
    let (mut body, mut toc) = (String::new(), String::new());
    walk(items, None, 0, &mut body, &mut toc);
    let vars = kv_table("Variables", &col.variables);
    format!(
        r#"<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<meta name="robots" content="noindex"><title>{name} · API documentation</title><style>
:root{{color-scheme:light dark;--b:#d0d4da;--m:#6b7280}}*{{box-sizing:border-box}}body{{margin:0;font:15px/1.55 system-ui,-apple-system,Segoe UI,Ubuntu,sans-serif}}
.wrap{{display:flex;max-width:1200px;margin:0 auto}}nav{{width:280px;flex:none;position:sticky;top:0;height:100vh;overflow:auto;padding:20px 12px;border-right:1px solid var(--b);font-size:13.5px}}
nav ul{{list-style:none;margin:0;padding-left:12px}}nav>ul{{padding:0}}nav a{{color:inherit;text-decoration:none;display:block;padding:3px 0}}.tf{{font-weight:600;margin-top:8px}}
main{{flex:1;min-width:0;padding:24px 32px}}h1{{margin:0 0 6px}}article{{border-top:1px solid var(--b);padding:14px 0}}pre{{background:rgba(127,127,127,.1);padding:10px;border-radius:6px;overflow:auto;white-space:pre-wrap;word-break:break-all}}
table{{border-collapse:collapse;width:100%;font-size:13.5px}}td{{border-bottom:1px solid var(--b);padding:5px 8px;vertical-align:top}}.desc{{white-space:pre-wrap}}.muted,footer{{color:var(--m)}}
.m{{font:700 11px monospace;padding:1px 5px;border-radius:3px;background:rgba(127,127,127,.15)}}.m-GET{{color:#30a46c}}.m-POST{{color:#d97706}}.m-PUT{{color:#2563eb}}.m-PATCH{{color:#7c3aed}}.m-DELETE{{color:#e5484d}}
.bar{{display:flex;gap:12px;align-items:center;flex-wrap:wrap;margin-bottom:12px}}.btn{{border:1px solid var(--b);border-radius:6px;padding:5px 10px;color:inherit;text-decoration:none;font-size:13px}}
footer{{font-size:12px;padding:24px 0}}footer a{{color:inherit}}@media(max-width:800px){{nav{{display:none}}main{{padding:16px}}}}
</style></head><body><div class="wrap"><nav><b>{name}</b><ul>{toc}</ul></nav><main>
<h1>{name}</h1><div class="bar"><span class="muted">Read-only API documentation</span><a class="btn" href="/share/{token}/postman.json" download="{file}.postman_collection.json">Download (Postman format)</a></div>
{desc}{vars}{body}
<footer>Shared from Apiferry · secret values are hidden · <a href="https://buymeacoffee.com/njmsaikat">Buy me a coffee</a></footer></main></div></body></html>"#,
        name = esc(&col.name),
        file = esc(&col.name.replace(['/', '\\', '"'], "_")),
        desc = if col.description.trim().is_empty() { String::new() } else { format!("<p class=\"desc\">{}</p>", esc(&col.description)) },
    )
}

fn not_found() -> Response {
    (StatusCode::NOT_FOUND, [(header::CONTENT_TYPE, "text/html; charset=utf-8")], "<!DOCTYPE html><title>Not found</title><p style=\"font-family:sans-serif\">This link doesn't work any more. Ask whoever shared it for a new one.</p>").into_response()
}

/// The public page (no sign-in).
pub async fn public_page(State(st): S, Path(token): Path<String>) -> Response {
    match load(&st, &token) {
        Some((col, items)) => (
            [(header::CONTENT_TYPE, "text/html; charset=utf-8"), (header::CACHE_CONTROL, "no-store"), (header::HeaderName::from_static("x-robots-tag"), "noindex")],
            page(&col, &items, &token),
        )
            .into_response(),
        None => not_found(),
    }
}

pub async fn public_postman(State(st): S, Path(token): Path<String>) -> Response {
    match load(&st, &token) {
        Some((col, items)) => ([(header::CACHE_CONTROL, "no-store")], Json(import::postman::export_collection(&col, &items))).into_response(),
        None => not_found(),
    }
}
