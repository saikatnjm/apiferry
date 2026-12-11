//! Published API documentation: anyone with the link sees a collection's documentation (no
//! sign-in): Markdown descriptions, code samples, example responses, search, and a download in
//! Postman format. An environment can fill in web-address variables such as {{baseUrl}}. Auth values, secret-looking headers and variable values
//! are hidden; the page is plain HTML made here, so the web app is not involved.
use crate::api::{need_edit_col, random_hex, role, ApiError, ApiResult, AuthUser, S};
use crate::db::{self, now};
use apiferry_core::resolve::{auth_chain, build_request, effective_auth, Vars};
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
                // an API key's name (the header or parameter) is not the secret; its value is
                let m_is_apikey = m.get("type").and_then(Value::as_str) == Some("apikey");
                for (k, x) in m.iter_mut() {
                    if k == "type" || k == "kind" || k == "grant" || k == "client_auth" || k == "token_url" || k == "add_to" || k == "location" || k == "in" || (k == "key" && m_is_apikey) {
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
    let t: Option<(String, String, i64, Option<String>)> = st
        .conn()
        .query_row("SELECT token, created_by, created_at, environment_id FROM share_links WHERE collection_id=?1", [&id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .optional()?;
    Ok(Json(json!({ "token": t.as_ref().map(|t| t.0.clone()), "by": t.as_ref().map(|t| t.1.clone()), "at": t.as_ref().map(|t| t.2), "environment_id": t.and_then(|t| t.3) })))
}

#[derive(serde::Deserialize, Default)]
pub struct Publish {
    #[serde(default)]
    environment_id: Option<String>,
}

/// Make the link, or (when there is one) change its environment and keep the link.
pub async fn create(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>, body: Option<Json<Publish>>) -> ApiResult<Value> {
    let col = db::get_collection(&st.conn(), &id)?.ok_or_else(ApiError::not_found)?;
    need_edit_col(&st, &col.workspace_id, &id, &u)?;
    let env = body.and_then(|b| b.0.environment_id).filter(|e| !e.is_empty());
    if let Some(e) = &env {
        // only an environment of the same workspace
        let ok = db::get_env(&st.conn(), e)?.is_some_and(|e| e.workspace_id == col.workspace_id);
        if !ok {
            return Err(ApiError::bad("That environment is not in this workspace"));
        }
    }
    let old: Option<String> = st.conn().query_row("SELECT token FROM share_links WHERE collection_id=?1", [&id], |r| r.get(0)).optional()?;
    let token = match old {
        Some(t) => {
            st.conn().execute("UPDATE share_links SET environment_id=?2 WHERE collection_id=?1", params![id, env])?;
            t
        }
        None => {
            let t = random_hex(16)?;
            st.conn().execute(
                "INSERT INTO share_links(collection_id,token,created_by,created_at,environment_id) VALUES(?1,?2,?3,?4,?5)",
                params![id, t, u.name, now(), env],
            )?;
            st.audit(&u, "share.create", format!("published documentation for \"{}\" in ws:{}", col.name, col.workspace_id));
            t
        }
    };
    Ok(Json(json!({ "token": token, "environment_id": env })))
}

pub async fn revoke(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>) -> ApiResult<Value> {
    let col = db::get_collection(&st.conn(), &id)?.ok_or_else(ApiError::not_found)?;
    need_edit_col(&st, &col.workspace_id, &id, &u)?;
    st.conn().execute("DELETE FROM share_links WHERE collection_id=?1", [&id])?;
    st.audit(&u, "share.revoke", format!("documentation link for \"{}\" in ws:{}", col.name, col.workspace_id));
    Ok(Json(json!({ "ok": true })))
}

/// The collection as published, and the variable values a reader may see: web addresses only
/// (`{{baseUrl}}`), from the collection and the chosen environment; secrets never.
struct Published {
    col: Collection,
    items: Vec<Item>,
    vars: Vec<KV>,
}

fn public_url(kv: &KV) -> bool {
    let v = kv.value.trim();
    kv.enabled && !kv.secret && !secret_name(&kv.key) && (v.starts_with("http://") || v.starts_with("https://") || v.starts_with("ws://") || v.starts_with("wss://"))
}

fn load(st: &crate::AppState, token: &str) -> Option<Published> {
    if token.len() != 32 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let c = st.conn();
    let (id, env): (String, Option<String>) = c.query_row("SELECT collection_id, environment_id FROM share_links WHERE token=?1", [token], |r| Ok((r.get(0)?, r.get(1)?))).optional().ok()??;
    let col = db::get_collection(&c, &id).ok()??;
    let items = db::collection_items(&c, &id).ok()?;
    let env = env.and_then(|e| db::get_env(&c, &e).ok().flatten()).filter(|e| e.workspace_id == col.workspace_id);
    let mut vars: Vec<KV> = col.variables.iter().filter(|v| public_url(v)).cloned().collect();
    for v in env.iter().flat_map(|e| e.variables.iter()).filter(|v| public_url(v)) {
        vars.retain(|x| x.key != v.key);
        vars.push(v.clone());
    }
    let (col, items) = public_copy(&col, &items);
    Some(Published { col, items, vars })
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

/// Request kinds that are not plain HTTP: shown, but without code samples.
fn kind_label(method: &str) -> Option<&'static str> {
    match method {
        "WS" => Some("WebSocket"),
        "SIO" => Some("Socket.IO"),
        "MQTT" => Some("MQTT"),
        "GRPC" => Some("gRPC"),
        _ => None,
    }
}

const SAMPLES: [(&str, &str); 3] = [("curl", "cURL"), ("fetch", "JavaScript"), ("python", "Python")];

/// Code samples for a request as sent, with a placeholder where the auth value goes.
fn samples(r: &RequestData, auth: &Auth, vars: &Vars) -> String {
    let mut req = build_request(r, &Auth::None, vars);
    let mut add = |k: &str, v: &str| req.headers.push((k.to_string(), v.to_string()));
    match auth {
        Auth::Bearer { .. } | Auth::OAuth2 { .. } => add("Authorization", "Bearer <token>"),
        Auth::Basic { .. } => add("Authorization", "Basic <base64 of username:password>"),
        Auth::ApiKey { key, location: ApiKeyIn::Header, .. } => add(key, "<api key>"),
        Auth::ApiKey { key, location: ApiKeyIn::Query, .. } => {
            req.url.push(if req.url.contains('?') { '&' } else { '?' });
            req.url.push_str(&format!("{key}=<api key>"));
        }
        Auth::Digest { .. } | Auth::AwsV4 { .. } | Auth::Other { .. } => add("Authorization", &format!("<{}>", auth.label())),
        Auth::None | Auth::Inherit => {}
    }
    SAMPLES
        .iter()
        .map(|(id, _)| format!("<div class=\"code\" data-lang=\"{id}\"><button class=\"copy\" type=\"button\">Copy</button><pre>{}</pre></div>", esc(&unset_vars(&apiferry_core::snippet::generate(id, &req)))))
        .collect()
}

/// A variable with no published value stays `{{name}}` in a sample (not URL-encoded), so
/// readers see what to fill in.
fn unset_vars(code: &str) -> String {
    code.replace("%7B%7B", "{{").replace("%7D%7D", "}}").replace("%7b%7b", "{{").replace("%7d%7d", "}}")
}

fn pretty(body: &str) -> String {
    serde_json::from_str::<Value>(body).ok().and_then(|v| serde_json::to_string_pretty(&v).ok()).unwrap_or_else(|| body.to_string())
}

fn page(p: &Published, token: &str) -> String {
    struct Ctx<'a> {
        p: &'a Published,
        vars: Vars,
    }
    fn walk(cx: &Ctx, parent: Option<&str>, depth: usize, out: &mut String, toc: &mut String) {
        let items = &cx.p.items;
        let mut kids: Vec<&Item> = items.iter().filter(|i| i.parent_id.as_deref() == parent).collect();
        kids.sort_by(|a, b| a.sort.total_cmp(&b.sort));
        for it in kids {
            match &it.data {
                ItemData::Folder(f) => {
                    let h = (depth + 2).min(6);
                    out.push_str(&format!("<section class=\"folder\" id=\"f-{}\"><h{h}>{}</h{h}>", it.id, esc(&it.name)));
                    if !f.description.trim().is_empty() {
                        out.push_str(&format!("<div class=\"desc\">{}</div>", crate::md::render(&f.description)));
                    }
                    toc.push_str(&format!("<li class=\"tf\"><a href=\"#f-{}\">{}</a><ul>", it.id, esc(&it.name)));
                    walk(cx, Some(&it.id), depth + 1, out, toc);
                    toc.push_str("</ul></li>");
                    out.push_str("</section>");
                }
                ItemData::Request(r) => {
                    let m = esc(&r.method.to_uppercase());
                    let url = cx.vars.apply(r.url.trim());
                    toc.push_str(&format!("<li><a href=\"#r-{}\"><span class=\"m m-{m}\">{m}</span> {}</a></li>", it.id, esc(&it.name)));
                    out.push_str(&format!(
                        "<article id=\"r-{id}\"><h3><a class=\"anchor\" href=\"#r-{id}\"><span class=\"m m-{m}\">{m}</span> {name}</a></h3><div class=\"code\"><button class=\"copy\" type=\"button\">Copy</button><pre class=\"url\">{url}</pre></div>",
                        id = it.id,
                        name = esc(&it.name),
                        url = esc(&url)
                    ));
                    if let Some(kind) = kind_label(&r.method) {
                        out.push_str(&format!("<p class=\"muted\">A {kind} request: open it in Apiferry to connect.</p>"));
                    }
                    if !r.description.trim().is_empty() {
                        out.push_str(&format!("<div class=\"desc\">{}</div>", crate::md::render(&r.description)));
                    }
                    let auth = effective_auth(auth_chain(&r.auth, it.parent_id.as_deref(), items, &cx.p.col));
                    if !matches!(auth, Auth::None) {
                        let from = if matches!(r.auth, Auth::Inherit) { " (inherited)" } else { "" };
                        out.push_str(&format!("<p class=\"muted\">Authorization: {}{from}</p>", esc(auth.label())));
                    }
                    out.push_str(&kv_table("Query parameters", &r.params));
                    out.push_str(&kv_table("Headers", &r.headers));
                    out.push_str(&body_html(&r.body));
                    if kind_label(&r.method).is_none() {
                        out.push_str(&format!("<h4>Example request</h4>{}", samples(r, &auth, &cx.vars)));
                    }
                    for ex in &r.examples {
                        let headers: String = ex.headers.iter().map(|(k, v)| format!("{k}: {v}\n")).collect();
                        out.push_str(&format!(
                            "<details><summary>Example response: {} <span class=\"st st-{}\">{} {}</span></summary>{}<pre>{}</pre></details>",
                            esc(&ex.name),
                            ex.status / 100,
                            ex.status,
                            esc(&ex.status_text),
                            if headers.is_empty() { String::new() } else { format!("<pre class=\"muted\">{}</pre>", esc(&headers)) },
                            esc(&pretty(&ex.body))
                        ));
                    }
                    out.push_str("</article>");
                }
            }
        }
    }
    let col = &p.col;
    let cx = Ctx { p, vars: Vars::new(Some(&p.vars), &[]) };
    let (mut body, mut toc) = (String::new(), String::new());
    walk(&cx, None, 0, &mut body, &mut toc);
    // every variable the requests use: its web address when published, otherwise for the reader to set
    let mut vars: Vec<KV> = p.vars.clone();
    for v in &col.variables {
        if v.enabled && !v.key.is_empty() && !vars.iter().any(|x| x.key == v.key) {
            vars.push(KV { value: String::new(), description: if v.description.is_empty() { "Set your own value".into() } else { v.description.clone() }, ..v.clone() });
        }
    }
    let vars = kv_table("Variables", &vars);
    let auth = if matches!(col.auth, Auth::None | Auth::Inherit) { String::new() } else { format!("<p class=\"muted\">Authorization for every request: {}</p>", esc(col.auth.label())) };
    let langs: String = SAMPLES.iter().map(|(id, label)| format!("<option value=\"{id}\">{label}</option>")).collect();
    format!(
        r#"<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<meta name="robots" content="noindex"><title>{name} · API documentation</title><style>
:root{{color-scheme:light dark;--b:#d0d4da;--m:#6b7280;--a:#2563eb}}*{{box-sizing:border-box}}body{{margin:0;font:15px/1.55 system-ui,-apple-system,Segoe UI,Ubuntu,sans-serif}}
.wrap{{display:flex;max-width:1240px;margin:0 auto}}nav{{width:290px;flex:none;position:sticky;top:0;height:100vh;overflow:auto;padding:18px 12px;border-right:1px solid var(--b);font-size:13.5px}}
nav input{{width:100%;padding:6px 8px;margin:10px 0;border:1px solid var(--b);border-radius:6px;background:transparent;color:inherit;font:inherit}}
nav ul{{list-style:none;margin:0;padding-left:12px}}nav>ul{{padding:0}}nav a{{color:inherit;text-decoration:none;display:block;padding:3px 0}}nav a:hover{{color:var(--a)}}.tf>a{{font-weight:600;margin-top:6px}}
main{{flex:1;min-width:0;padding:24px 32px}}h1{{margin:0 0 6px}}article{{border-top:1px solid var(--b);padding:16px 0}}h3 a{{color:inherit;text-decoration:none}}
pre{{background:rgba(127,127,127,.1);padding:10px;border-radius:6px;overflow:auto;white-space:pre-wrap;word-break:break-all;margin:6px 0;font-size:13px}}
.code{{position:relative}}.copy{{position:absolute;right:6px;top:6px;font-size:12px;border:1px solid var(--b);border-radius:5px;background:Canvas;color:inherit;padding:2px 8px;cursor:pointer;opacity:.75}}.copy:hover{{opacity:1}}
body[data-lang] .code[data-lang]{{display:none}}body[data-lang=curl] .code[data-lang=curl],body[data-lang=fetch] .code[data-lang=fetch],body[data-lang=python] .code[data-lang=python]{{display:block}}
table{{border-collapse:collapse;width:100%;font-size:13.5px}}td{{border-bottom:1px solid var(--b);padding:5px 8px;vertical-align:top}}.desc p{{margin:6px 0}}.muted,footer{{color:var(--m)}}a{{color:var(--a)}}
.desc blockquote{{margin:6px 0;padding-left:10px;border-left:3px solid var(--b);color:var(--m)}}code{{font-size:.92em}}
.m{{font:700 11px monospace;padding:1px 5px;border-radius:3px;background:rgba(127,127,127,.15)}}.m-GET{{color:#30a46c}}.m-POST{{color:#d97706}}.m-PUT{{color:#2563eb}}.m-PATCH{{color:#7c3aed}}.m-DELETE{{color:#e5484d}}
.st{{font:600 12px monospace}}.st-2{{color:#30a46c}}.st-3{{color:#2563eb}}.st-4{{color:#d97706}}.st-5{{color:#e5484d}}details{{margin:6px 0}}summary{{cursor:pointer}}
.bar{{display:flex;gap:12px;align-items:center;flex-wrap:wrap;margin-bottom:12px}}.btn,select{{border:1px solid var(--b);border-radius:6px;padding:5px 10px;color:inherit;text-decoration:none;font-size:13px;background:transparent}}
footer{{font-size:12px;padding:24px 0}}footer a{{color:inherit}}.hide{{display:none}}@media(max-width:800px){{nav{{display:none}}main{{padding:16px}}}}
</style></head><body data-lang="curl"><div class="wrap"><nav><b>{name}</b><input id="q" type="search" placeholder="Search requests" autocomplete="off"><ul>{toc}</ul></nav><main>
<h1>{name}</h1><div class="bar"><span class="muted">API documentation</span><label class="muted">Code samples <select id="lang">{langs}</select></label><a class="btn" href="/share/{token}/postman.json" download="{file}.postman_collection.json">Download (Postman format)</a></div>
{desc}{auth}{vars}{body}
<footer>Published from Apiferry · secret values are hidden · <a href="https://buymeacoffee.com/njmsaikat">Buy me a coffee</a></footer></main></div>
<script>
(function(){{var b=document.body,s=document.getElementById('lang'),l=localStorage.getItem('af.doclang');if(l){{b.dataset.lang=l;s.value=l}}
s.onchange=function(){{b.dataset.lang=s.value;localStorage.setItem('af.doclang',s.value)}};
function done(c){{c.textContent='Copied';setTimeout(function(){{c.textContent='Copy'}},1200)}}
function fallback(t,c){{var a=document.createElement('textarea');a.value=t;a.style.position='fixed';a.style.opacity='0';document.body.appendChild(a);a.select();try{{if(document.execCommand('copy'))done(c)}}catch(x){{}}a.remove()}}
document.addEventListener('click',function(e){{var c=e.target.closest('.copy');if(!c)return;var t=c.parentNode.querySelector('pre').textContent;
if(navigator.clipboard)navigator.clipboard.writeText(t).then(function(){{done(c)}},function(){{fallback(t,c)}});else fallback(t,c)}});
var q=document.getElementById('q');q.oninput=function(){{var t=q.value.toLowerCase();document.querySelectorAll('nav li').forEach(function(li){{li.classList.toggle('hide',!!t&&li.textContent.toLowerCase().indexOf(t)<0)}});
document.querySelectorAll('main article').forEach(function(a){{a.classList.toggle('hide',!!t&&a.querySelector('h3').textContent.toLowerCase().indexOf(t)<0&&a.querySelector('.url').textContent.toLowerCase().indexOf(t)<0)}})}}}})();
</script></body></html>"#,
        name = esc(&col.name),
        file = esc(&col.name.replace(['/', '\\', '"'], "_")),
        desc = if col.description.trim().is_empty() { String::new() } else { format!("<div class=\"desc\">{}</div>", crate::md::render(&col.description)) },
    )
}

fn not_found() -> Response {
    (StatusCode::NOT_FOUND, [(header::CONTENT_TYPE, "text/html; charset=utf-8")], "<!DOCTYPE html><title>Not found</title><p style=\"font-family:sans-serif\">This link doesn't work any more. Ask whoever shared it for a new one.</p>").into_response()
}

/// The public page (no sign-in).
pub async fn public_page(State(st): S, Path(token): Path<String>) -> Response {
    match load(&st, &token) {
        Some(p) => (
            [(header::CONTENT_TYPE, "text/html; charset=utf-8"), (header::CACHE_CONTROL, "no-store"), (header::HeaderName::from_static("x-robots-tag"), "noindex")],
            page(&p, &token),
        )
            .into_response(),
        None => not_found(),
    }
}

pub async fn public_postman(State(st): S, Path(token): Path<String>) -> Response {
    match load(&st, &token) {
        Some(p) => ([(header::CACHE_CONTROL, "no-store")], Json(import::postman::export_collection(&p.col, &p.items))).into_response(),
        None => not_found(),
    }
}
