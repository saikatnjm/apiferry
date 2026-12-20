//! Model Context Protocol server (streamable HTTP, JSON responses) at `/mcp`.
//!
//! Lets Claude and other LLM clients read and build collections, import specs, manage
//! environments and send requests, with the same permissions as the user whose token they
//! use (`Authorization: Bearer <personal API token>`). Every tool goes through the same
//! handlers as the web app, so role checks, revisions and live sync to teammates apply.
use crate::api::{self, ApiError, AuthUser};
use crate::AppState;
use apiferry_core::resolve::{auth_chain, build_request, effective_auth, Vars};
use apiferry_core::*;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::Arc;

const PROTOCOL_VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];
/// Bodies returned to the model are cut here so one huge response can't flood its context.
const MAX_BODY_CHARS: usize = 20_000;

pub async fn get_not_allowed() -> Response {
    (StatusCode::METHOD_NOT_ALLOWED, "This MCP endpoint answers POST requests (streamable HTTP, JSON responses).").into_response()
}

pub async fn handle(State(st): State<Arc<AppState>>, headers: HeaderMap, body: String) -> Response {
    let token = headers.get("authorization").and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer "));
    let Some(user) = token.and_then(|t| api::user_for_token(&st, t)) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32001, "message": "Missing or invalid token. Create a personal API token in Apiferry (Settings → API tokens) and send it as 'Authorization: Bearer <token>'." } })),
        )
            .into_response();
    };
    let msg: Value = match serde_json::from_str(&body) {
        Ok(v) => v,
        Err(e) => return Json(rpc_error(Value::Null, -32700, &format!("Parse error: {e}"))).into_response(),
    };
    // Which AI tool is calling, for the "AI tools" lists (personal API tokens only).
    let session = headers.get("mcp-session-id").and_then(|v| v.to_str().ok());
    let new_session = token.and_then(|t| seen(&st, t, &msg, session));
    // Older clients may batch; answer each request, skip notifications.
    if let Value::Array(batch) = msg {
        let mut out = vec![];
        for m in batch {
            if let Some(r) = one(&st, &user, m).await {
                out.push(r);
            }
        }
        return if out.is_empty() { StatusCode::ACCEPTED.into_response() } else { Json(Value::Array(out)).into_response() };
    }
    let mut res = match one(&st, &user, msg).await {
        Some(r) => Json(r).into_response(),
        None => StatusCode::ACCEPTED.into_response(),
    };
    if let Some(id) = new_session.and_then(|s| s.parse().ok()) {
        res.headers_mut().insert("mcp-session-id", id);
    }
    res
}

/// Notes that an AI tool used this token. On `initialize` the tool names itself
/// (`clientInfo`); it gets a session id back and sends it with every later call, so those
/// calls count for it. Without one (older clients, or after a restart) they count for the
/// tool that used the token last. Writes at most every 30 s per tool. Returns the new
/// session id on `initialize`.
fn seen(st: &AppState, token: &str, msg: &Value, session: Option<&str>) -> Option<String> {
    let now = crate::db::now();
    let c = st.conn();
    let token_id: String = c.query_row("SELECT id FROM api_tokens WHERE token_hash=?", [api::hash_token(token)], |r| r.get(0)).ok()?;
    if msg.get("method").and_then(|m| m.as_str()) == Some("initialize") {
        let info = msg.pointer("/params/clientInfo");
        let field = |k: &str, max: usize| {
            let v = info.and_then(|i| i.get(k)).and_then(|v| v.as_str()).unwrap_or("");
            v.chars().filter(|ch| !ch.is_control()).take(max).collect::<String>().trim().to_string()
        };
        let title = field("title", 40);
        let name = if title.is_empty() { tool_name(&field("name", 40)) } else { title };
        let version = field("version", 20);
        let _ = c.execute(
            "INSERT INTO ai_clients(token_id,client,version,last_seen) VALUES(?1,?2,?3,?4)
             ON CONFLICT(token_id,client) DO UPDATE SET version=?3, last_seen=?4",
            rusqlite::params![token_id, name, version, now],
        );
        let id = api::random_hex(16).ok()?;
        let mut s = st.mcp_sessions.lock().unwrap();
        if s.len() > 2000 {
            s.retain(|_, v| v.2 > now - 86_400);
        }
        s.insert(id.clone(), (token_id, name, now));
        return Some(id);
    }
    let known = session.and_then(|id| {
        let mut s = st.mcp_sessions.lock().unwrap();
        let v = s.get_mut(id).filter(|v| v.0 == token_id)?;
        let due = v.2 < now - 30;
        if due {
            v.2 = now;
        }
        Some((v.1.clone(), due))
    });
    let _ = match known {
        Some((_, false)) => Ok(0),
        Some((name, true)) => c.execute("UPDATE ai_clients SET last_seen=?1 WHERE token_id=?2 AND client=?3", rusqlite::params![now, token_id, name]),
        None => c.execute(
            "UPDATE ai_clients SET last_seen=?1 WHERE rowid=(SELECT rowid FROM ai_clients WHERE token_id=?2 ORDER BY last_seen DESC LIMIT 1) AND last_seen < ?1 - 30",
            rusqlite::params![now, token_id],
        ),
    };
    None
}

/// Display names for tools that send only an id.
fn tool_name(id: &str) -> String {
    let known = [("claude-code", "Claude Code"), ("claude-ai", "Claude"), ("gemini-cli", "Gemini CLI"), ("codex", "Codex"), ("cursor", "Cursor"), ("cline", "Cline"), ("windsurf", "Windsurf"), ("zed", "Zed"), ("visual studio code", "VS Code"), ("mcp-remote", "mcp-remote")];
    let l = id.to_lowercase();
    match known.iter().find(|(k, _)| l.starts_with(k)) {
        Some((_, n)) => n.to_string(),
        None if id.is_empty() => "AI tool".into(),
        None => id.to_string(),
    }
}

fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

async fn one(st: &Arc<AppState>, user: &User, msg: Value) -> Option<Value> {
    let id = msg.get("id").cloned();
    let method = msg.get("method").and_then(|m| m.as_str()).unwrap_or("");
    let Some(id) = id else { return None }; // notification (e.g. notifications/initialized)
    let params = msg.get("params").cloned().unwrap_or(json!({}));
    let result = match method {
        "initialize" => {
            let asked = params.get("protocolVersion").and_then(|v| v.as_str()).unwrap_or("");
            let version = PROTOCOL_VERSIONS.iter().find(|v| **v == asked).copied().unwrap_or(PROTOCOL_VERSIONS[0]);
            json!({
                "protocolVersion": version,
                "capabilities": { "tools": { "listChanged": false } },
                "serverInfo": { "name": "apiferry", "title": "Apiferry", "version": env!("CARGO_PKG_VERSION") },
                "instructions": INSTRUCTIONS,
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tools() }),
        "tools/call" => {
            let name = params.get("name").and_then(|n| n.as_str()).unwrap_or("").to_string();
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            match call(st, user, &name, args).await {
                Ok(v) => {
                    let text = if let Value::String(s) = &v { s.clone() } else { serde_json::to_string_pretty(&v).unwrap_or_default() };
                    json!({ "content": [{ "type": "text", "text": text }], "isError": false })
                }
                Err(e) => json!({ "content": [{ "type": "text", "text": e }], "isError": true }),
            }
        }
        "resources/list" => json!({ "resources": [] }),
        "prompts/list" => json!({ "prompts": [] }),
        _ => return Some(rpc_error(id, -32601, &format!("Method not found: {method}"))),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

const INSTRUCTIONS: &str = "Apiferry is a team API client (like Postman): workspaces contain collections; collections contain folders and requests, nested like Postman. \
Start with list_workspaces, then list_collections / get_collection. Use {{variable}} syntax for values that differ per environment (base URLs, tokens) and keep secrets in environments, not in requests. \
Requests inherit auth from their folder / collection when auth is {\"type\":\"inherit\"}. Changes you make are saved and appear live for the whole team. After changing an API that teammates use, tell them with notify_team (if the admin has switched Team updates on). \
To build a collection from an API's docs, prefer import (a spec link, a Swagger UI / ReDoc page link, or pasted OpenAPI / Postman / Insomnia / HAR text), then refine names, descriptions and examples.";

fn tools() -> Value {
    let kv = json!({ "description": "Either an object {\"Name\": \"value\"} or an array of {key, value, enabled?, description?}" });
    let auth = json!({ "type": "object", "description": "Auth, e.g. {\"type\":\"inherit\"} (default), {\"type\":\"none\"}, {\"type\":\"bearer\",\"token\":\"{{token}}\"}, {\"type\":\"basic\",\"username\":\"u\",\"password\":\"p\"}, {\"type\":\"apikey\",\"key\":\"X-API-Key\",\"value\":\"{{key}}\",\"in\":\"header\"|\"query\"}" });
    let body = json!({ "type": "object", "description": "Body: {\"mode\":\"raw\",\"lang\":\"json\"|\"text\"|\"xml\",\"text\":\"...\"}, {\"mode\":\"urlencoded\",\"fields\":[{key,value}]}, {\"mode\":\"formdata\",\"fields\":[{key,value}]}, {\"mode\":\"graphql\",\"query\":\"...\",\"variables\":\"{}\"} or {\"mode\":\"none\"}" });
    let scripts = json!({
        "pre_request_script": { "type": "string", "description": "JavaScript run before sending (pm.* API, like Postman's Pre-request Script)" },
        "test_script": { "type": "string", "description": "JavaScript run after the response (pm.* API, like Postman's Tests), e.g. pm.environment.set(\"TOKEN\", pm.response.json().access);" },
    });
    let with_scripts = |mut v: Value| {
        for (k, x) in scripts.as_object().into_iter().flatten() {
            v[k] = x.clone();
        }
        v
    };
    let request_props = json!({
        "name": { "type": "string" },
        "method": { "type": "string", "description": "GET, POST, PUT, PATCH, DELETE, HEAD, OPTIONS" },
        "url": { "type": "string", "description": "Full URL; use {{baseUrl}}/path with variables. Query params may be included." },
        "headers": kv, "params": kv, "auth": auth, "body": body,
        "body_json": { "description": "Shortcut: any JSON value, sent as a raw JSON body (sets Content-Type)" },
        "description": { "type": "string", "description": "Markdown documentation for this request" },
        "captures": { "type": "array", "description": "Save values from the response into the selected environment after each send, without a script: [{\"var\":\"TOKEN\",\"from\":\"body.access\"}]. from: body.path.to[0].value, header.X-Name, status or body" },
    });
    let request_props = with_scripts(request_props);
    let mut create_req = request_props.clone();
    create_req["collection_id"] = json!({ "type": "string" });
    create_req["parent_id"] = json!({ "type": "string", "description": "Folder id; omit for the collection root" });
    let mut update_req = request_props;
    update_req["id"] = json!({ "type": "string", "description": "Request id" });
    json!([
        { "name": "list_workspaces", "description": "List the workspaces you can open, with your role in each. team_id is set for a team's workspace and missing for a personal one.", "inputSchema": { "type": "object", "properties": {} } },
        { "name": "list_collections", "description": "List collections and environments in a workspace.", "inputSchema": { "type": "object", "properties": { "workspace_id": { "type": "string" } }, "required": ["workspace_id"] } },
        { "name": "get_collection", "description": "A collection as a tree of folders and requests (ids, methods, URLs), plus its variables and auth.", "inputSchema": { "type": "object", "properties": { "collection_id": { "type": "string" } }, "required": ["collection_id"] } },
        { "name": "get_item", "description": "Full details of one request or folder: method, URL, params, headers, auth, body, description.", "inputSchema": { "type": "object", "properties": { "id": { "type": "string" } }, "required": ["id"] } },
        { "name": "create_collection", "description": "Create a collection. Scripts set here run for every request in it.", "inputSchema": { "type": "object", "properties": with_scripts(json!({ "workspace_id": { "type": "string" }, "name": { "type": "string" }, "description": { "type": "string" }, "variables": kv, "auth": auth })), "required": ["workspace_id", "name"] } },
        { "name": "update_collection", "description": "Change a collection's name, description (Markdown docs), variables, auth or scripts (they run for every request in it).", "inputSchema": { "type": "object", "properties": with_scripts(json!({ "collection_id": { "type": "string" }, "name": { "type": "string" }, "description": { "type": "string" }, "variables": kv, "auth": auth })), "required": ["collection_id"] } },
        { "name": "delete_collection", "description": "Delete a collection with all its folders and requests. Teammates see it go at once; it can be restored from Trash in the app.", "inputSchema": { "type": "object", "properties": { "collection_id": { "type": "string" } }, "required": ["collection_id"] } },
        { "name": "create_folder", "description": "Create a folder in a collection (optionally inside another folder). Scripts set here run for every request in it.", "inputSchema": { "type": "object", "properties": with_scripts(json!({ "collection_id": { "type": "string" }, "parent_id": { "type": "string" }, "name": { "type": "string" }, "description": { "type": "string" }, "auth": auth })), "required": ["collection_id", "name"] } },
        { "name": "create_request", "description": "Create a request in a collection or folder.", "inputSchema": { "type": "object", "properties": create_req, "required": ["collection_id", "name", "url"] } },
        { "name": "update_request", "description": "Change fields of a request (only the fields you pass), or a folder's name, description, auth or scripts.", "inputSchema": { "type": "object", "properties": update_req, "required": ["id"] } },
        { "name": "move_item", "description": "Move a request or folder into another folder of the same collection, or to the collection root (parent_id null).", "inputSchema": { "type": "object", "properties": { "id": { "type": "string" }, "parent_id": { "type": ["string", "null"] } }, "required": ["id"] } },
        { "name": "delete_item", "description": "Delete a request, or a folder with everything in it (for a whole collection use delete_collection).", "inputSchema": { "type": "object", "properties": { "id": { "type": "string" } }, "required": ["id"] } },
        { "name": "import", "description": "Import into a workspace from a link (OpenAPI / Swagger spec URL, Swagger UI or ReDoc docs page, Postman collection link) or from pasted text (OpenAPI 3 / Swagger 2 JSON or YAML, Postman v2.x, Insomnia, Hoppscotch, HAR, cURL). Creates collections with folders.", "inputSchema": { "type": "object", "properties": { "workspace_id": { "type": "string" }, "url": { "type": "string" }, "text": { "type": "string" } }, "required": ["workspace_id"] } },
        { "name": "export_collection", "description": "Export a collection as Postman Collection v2.1 JSON.", "inputSchema": { "type": "object", "properties": { "collection_id": { "type": "string" } }, "required": ["collection_id"] } },
        { "name": "list_environments", "description": "List environments of a workspace with their variables.", "inputSchema": { "type": "object", "properties": { "workspace_id": { "type": "string" } }, "required": ["workspace_id"] } },
        { "name": "create_environment", "description": "Create an environment, e.g. {\"baseUrl\": \"https://staging.example.com\"}.", "inputSchema": { "type": "object", "properties": { "workspace_id": { "type": "string" }, "name": { "type": "string" }, "variables": kv }, "required": ["workspace_id", "name"] } },
        { "name": "set_environment_variables", "description": "Add or change variables in an environment (others are kept).", "inputSchema": { "type": "object", "properties": { "environment_id": { "type": "string" }, "variables": kv }, "required": ["environment_id", "variables"] } },
        { "name": "send_request", "description": "Send a saved request (by id) or an ad-hoc one, resolving {{variables}} from the chosen environment and the collection, with inherited auth. Returns status, time, headers and body.", "inputSchema": { "type": "object", "properties": { "id": { "type": "string", "description": "Saved request id" }, "environment_id": { "type": "string" }, "method": { "type": "string" }, "url": { "type": "string" }, "headers": kv, "body": body, "body_json": {}, "timeout_ms": { "type": "integer" } } } },
        { "name": "notify_team", "description": "Post a short note to a workspace's Team updates, so teammates are told (for example after you changed an API). Pass request_id to link the request it is about. Fails with a clear message if the server's admin has not switched Team updates on.", "inputSchema": { "type": "object", "properties": { "workspace_id": { "type": "string" }, "message": { "type": "string" }, "request_id": { "type": "string" } }, "required": ["workspace_id", "message"] } },
    ])
}

fn err(e: ApiError) -> String {
    e.1.get("error").and_then(|m| m.as_str()).map(|s| s.to_string()).unwrap_or_else(|| format!("Error {}", e.0))
}

fn val<T: Serialize>(r: Result<Json<T>, ApiError>) -> Result<Value, String> {
    r.map(|Json(v)| serde_json::to_value(v).unwrap_or(Value::Null)).map_err(err)
}

fn s<'a>(a: &'a Value, k: &str) -> Result<&'a str, String> {
    a.get(k).and_then(|v| v.as_str()).filter(|v| !v.is_empty()).ok_or_else(|| format!("Missing argument: {k}"))
}

fn body<T: serde::de::DeserializeOwned>(v: Value) -> Result<Json<T>, String> {
    serde_json::from_value(v).map(Json).map_err(|e| format!("Invalid arguments: {e}"))
}

/// `{"A":"1"}` or `[{key,value,...}]` → Vec<KV>.
fn kvs(v: &Value) -> Result<Vec<KV>, String> {
    match v {
        Value::Object(m) => Ok(m
            .iter()
            .map(|(k, v)| KV { key: k.clone(), value: if let Value::String(s) = v { s.clone() } else { v.to_string() }, enabled: true, description: String::new(), secret: false })
            .collect()),
        Value::Array(_) => serde_json::from_value(v.clone()).map_err(|e| format!("Invalid key/value list: {e}")),
        Value::Null => Ok(vec![]),
        _ => Err("Expected an object or an array of {key, value}".into()),
    }
}

/// Apply request fields from tool arguments onto `r`.
fn apply_request(r: &mut RequestData, a: &Value) -> Result<(), String> {
    if let Some(m) = a.get("method").and_then(|v| v.as_str()) {
        r.method = m.trim().to_uppercase();
    }
    if let Some(u) = a.get("url").and_then(|v| v.as_str()) {
        r.url = u.trim().to_string();
        if a.get("params").is_none() {
            r.params = resolve::params_from_url(&r.url, &r.params);
        }
    }
    if let Some(p) = a.get("params") {
        r.params = kvs(p)?;
        r.url = resolve::url_with_params(&r.url, &r.params);
    }
    if let Some(h) = a.get("headers") {
        r.headers = kvs(h)?;
    }
    if let Some(au) = a.get("auth") {
        r.auth = serde_json::from_value(au.clone()).map_err(|e| format!("Invalid auth: {e}"))?;
    }
    if let Some(b) = a.get("body") {
        r.body = serde_json::from_value(b.clone()).map_err(|e| format!("Invalid body: {e}"))?;
    }
    if let Some(j) = a.get("body_json") {
        r.body = Body::Raw { text: serde_json::to_string_pretty(j).unwrap_or_default(), lang: "json".into() };
        if !r.headers.iter().any(|h| h.key.eq_ignore_ascii_case("content-type")) {
            r.headers.push(KV::new("Content-Type", "application/json"));
        }
    }
    if let Some(d) = a.get("description").and_then(|v| v.as_str()) {
        r.description = d.to_string();
    }
    if let Some(x) = a.get("pre_request_script").and_then(|v| v.as_str()) {
        r.pre_request_script = x.to_string();
    }
    if let Some(x) = a.get("test_script").and_then(|v| v.as_str()) {
        r.test_script = x.to_string();
    }
    if let Some(c) = a.get("captures") {
        r.captures = serde_json::from_value(c.clone()).map_err(|e| format!("Invalid captures (expected [{{var, from}}]): {e}"))?;
    }
    Ok(())
}

/// Folder fields from tool arguments: description, auth and scripts.
fn apply_folder(f: &mut FolderData, a: &Value) -> Result<(), String> {
    if let Some(d) = a.get("description").and_then(|v| v.as_str()) {
        f.description = d.into();
    }
    if let Some(au) = a.get("auth") {
        f.auth = serde_json::from_value(au.clone()).map_err(|e| format!("Invalid auth: {e}"))?;
    }
    if let Some(x) = a.get("pre_request_script").and_then(|v| v.as_str()) {
        f.pre_request_script = x.into();
    }
    if let Some(x) = a.get("test_script").and_then(|v| v.as_str()) {
        f.test_script = x.into();
    }
    Ok(())
}

/// The collection of an item / collection id, after checking the user can open its workspace.
async fn read_collection(st: &Arc<AppState>, user: &User, cid: &str) -> Result<(Collection, Vec<Item>), String> {
    let (col, items) = {
        let c = st.conn();
        let col = crate::db::get_collection(&c, cid).map_err(|e| e.to_string())?.ok_or("Collection not found")?;
        let items = crate::db::collection_items(&c, cid).map_err(|e| e.to_string())?;
        (col, items)
    };
    api::role(st, &col.workspace_id, user).map_err(err)?; // must be able to open its workspace
    Ok((col, items))
}

async fn read_item(st: &Arc<AppState>, user: &User, id: &str) -> Result<(Item, Collection, Vec<Item>), String> {
    let it = crate::db::get_item(&st.conn(), id).map_err(|e| e.to_string())?.ok_or("Item not found")?;
    let (col, items) = read_collection(st, user, &it.collection_id).await?;
    Ok((it, col, items))
}

fn tree(items: &[Item], parent: Option<&str>) -> Vec<Value> {
    let mut kids: Vec<&Item> = items.iter().filter(|i| i.parent_id.as_deref() == parent).collect();
    kids.sort_by(|a, b| a.sort.total_cmp(&b.sort));
    kids.into_iter()
        .map(|i| match &i.data {
            ItemData::Folder(_) => json!({ "id": i.id, "type": "folder", "name": i.name, "items": tree(items, Some(&i.id)) }),
            ItemData::Request(r) => json!({ "id": i.id, "type": "request", "name": i.name, "method": r.method, "url": r.url }),
        })
        .collect()
}

async fn call(st: &Arc<AppState>, user: &User, name: &str, a: Value) -> Result<Value, String> {
    let sx = || State(st.clone());
    let ux = || AuthUser(user.clone());
    match name {
        "list_workspaces" => {
            let me = val(api::me(sx(), ux()).await)?;
            Ok(me.get("workspaces").cloned().unwrap_or(json!([])))
        }
        "list_collections" => {
            let snap = val(api::snapshot(sx(), ux(), Path(s(&a, "workspace_id")?.into())).await)?;
            let items = snap.get("items").and_then(|i| i.as_array()).cloned().unwrap_or_default();
            let cols: Vec<Value> = snap
                .get("collections")
                .and_then(|c| c.as_array())
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .map(|c| {
                    let id = c.get("id").cloned().unwrap_or(Value::Null);
                    let n = items.iter().filter(|i| i.get("collection_id") == Some(&id) && i.pointer("/data/kind") == Some(&json!("request"))).count();
                    json!({ "id": id, "name": c.get("name"), "description": c.get("description"), "requests": n })
                })
                .collect();
            let envs: Vec<Value> = snap.get("environments").and_then(|e| e.as_array()).cloned().unwrap_or_default().iter().map(|e| json!({ "id": e.get("id"), "name": e.get("name") })).collect();
            Ok(json!({ "collections": cols, "environments": envs }))
        }
        "get_collection" => {
            let (col, items) = read_collection(st, user, s(&a, "collection_id")?).await?;
            Ok(json!({ "id": col.id, "name": col.name, "description": col.description, "auth": col.auth, "variables": col.variables, "items": tree(&items, None) }))
        }
        "get_item" => {
            let (it, col, _) = read_item(st, user, s(&a, "id")?).await?;
            Ok(json!({ "id": it.id, "collection_id": col.id, "collection": col.name, "parent_id": it.parent_id, "name": it.name, "rev": it.rev, "data": it.data }))
        }
        "create_collection" => {
            let col = val(api::create_collection(sx(), ux(), Path(s(&a, "workspace_id")?.into()), body(json!({ "name": s(&a, "name")? }))?).await)?;
            if ["description", "variables", "auth", "pre_request_script", "test_script"].iter().any(|k| a.get(k).is_some()) {
                let mut upd = json!({ "base_rev": col.get("rev") });
                for k in ["description", "pre_request_script", "test_script"] {
                    if let Some(v) = a.get(k) {
                        upd[k] = v.clone();
                    }
                }
                if let Some(v) = a.get("variables") {
                    upd["variables"] = serde_json::to_value(kvs(v)?).unwrap_or_default();
                }
                if let Some(au) = a.get("auth") {
                    upd["auth"] = au.clone();
                }
                let id = col.get("id").and_then(|i| i.as_str()).unwrap_or("").to_string();
                return val(api::update_collection(sx(), ux(), Path(id), body(upd)?).await);
            }
            Ok(col)
        }
        "update_collection" => {
            let mut upd = json!({ "force": true });
            for k in ["name", "description", "auth", "pre_request_script", "test_script"] {
                if let Some(v) = a.get(k) {
                    upd[k] = v.clone();
                }
            }
            if let Some(v) = a.get("variables") {
                upd["variables"] = serde_json::to_value(kvs(v)?).unwrap_or_default();
            }
            val(api::update_collection(sx(), ux(), Path(s(&a, "collection_id")?.into()), body(upd)?).await)
        }
        "create_folder" => {
            let mut f = FolderData::default();
            apply_folder(&mut f, &a)?;
            let b = json!({ "parent_id": a.get("parent_id"), "name": s(&a, "name")?, "data": ItemData::Folder(f) });
            val(api::create_item(sx(), ux(), Path(s(&a, "collection_id")?.into()), body(b)?).await)
        }
        "create_request" => {
            let mut r = RequestData::default();
            apply_request(&mut r, &a)?;
            let b = json!({ "parent_id": a.get("parent_id"), "name": s(&a, "name")?, "data": ItemData::Request(r) });
            val(api::create_item(sx(), ux(), Path(s(&a, "collection_id")?.into()), body(b)?).await)
        }
        "update_request" => {
            let (it, _, _) = read_item(st, user, s(&a, "id")?).await?;
            let data = match it.data.clone() {
                ItemData::Request(mut r) => {
                    apply_request(&mut r, &a)?;
                    ItemData::Request(r)
                }
                ItemData::Folder(mut f) => {
                    apply_folder(&mut f, &a)?;
                    ItemData::Folder(f)
                }
            };
            let mut b = json!({ "data": data, "base_rev": it.rev });
            if let Some(n) = a.get("name") {
                b["name"] = n.clone();
            }
            val(api::update_item(sx(), ux(), Path(it.id), body(b)?).await)
        }
        "move_item" => {
            let (it, _, _) = read_item(st, user, s(&a, "id")?).await?;
            let b = json!({ "parent_id": a.get("parent_id").cloned().unwrap_or(Value::Null), "base_rev": it.rev });
            val(api::update_item(sx(), ux(), Path(it.id), body(b)?).await)
        }
        "delete_item" => {
            let id = s(&a, "id")?;
            if crate::db::get_item(&st.conn(), id).ok().flatten().is_none() && crate::db::get_collection(&st.conn(), id).ok().flatten().is_some() {
                return Err("That id is a collection: use delete_collection.".into());
            }
            val(api::delete_item(sx(), ux(), Path(id.into())).await)
        }
        "delete_collection" => val(api::delete_collection(sx(), ux(), Path(s(&a, "collection_id")?.into())).await),
        "import" => {
            let tid = s(&a, "workspace_id")?.to_string();
            if let Some(u) = a.get("url").and_then(|v| v.as_str()).filter(|v| !v.is_empty()) {
                val(api::import_url(sx(), ux(), Path(tid), body(json!({ "url": u }))?).await)
            } else {
                val(api::import(sx(), ux(), Path(tid), body(json!({ "text": s(&a, "text")? }))?).await)
            }
        }
        "export_collection" => val(api::export_collection(sx(), ux(), Path(s(&a, "collection_id")?.into())).await),
        "list_environments" => {
            let snap = val(api::snapshot(sx(), ux(), Path(s(&a, "workspace_id")?.into())).await)?;
            Ok(snap.get("environments").cloned().unwrap_or(json!([])))
        }
        "create_environment" => {
            let vars = kvs(a.get("variables").unwrap_or(&Value::Null))?;
            val(api::create_env(sx(), ux(), Path(s(&a, "workspace_id")?.into()), body(json!({ "name": s(&a, "name")?, "variables": vars }))?).await)
        }
        "set_environment_variables" => {
            let id = s(&a, "environment_id")?.to_string();
            let env = crate::db::get_env(&st.conn(), &id).map_err(|e| e.to_string())?.ok_or("Environment not found")?;
            let mut vars = env.variables.clone();
            for kv in kvs(a.get("variables").unwrap_or(&Value::Null))? {
                match vars.iter_mut().find(|v| v.key == kv.key) {
                    Some(v) => v.value = kv.value,
                    None => vars.push(kv),
                }
            }
            val(api::update_env(sx(), ux(), Path(id), body(json!({ "variables": vars, "base_rev": env.rev }))?).await)
        }
        "send_request" => send(st, user, &a).await,
        "notify_team" => {
            let b = json!({ "body": s(&a, "message")?, "item_id": a.get("request_id").cloned().unwrap_or(Value::Null) });
            val(api::post_notice(sx(), ux(), Path(s(&a, "workspace_id")?.into()), body(b)?).await)
        }
        _ => Err(format!("Unknown tool: {name}")),
    }
}

async fn send(st: &Arc<AppState>, user: &User, a: &Value) -> Result<Value, String> {
    let env_vars: Option<Vec<KV>> = match a.get("environment_id").and_then(|v| v.as_str()).filter(|v| !v.is_empty()) {
        Some(eid) => {
            let env = crate::db::get_env(&st.conn(), eid).map_err(|e| e.to_string())?.ok_or("Environment not found")?;
            api::role(st, &env.workspace_id, user).map_err(err)?;
            Some(env.variables)
        }
        None => None,
    };
    let (req, auth, col_vars) = match a.get("id").and_then(|v| v.as_str()).filter(|v| !v.is_empty()) {
        Some(id) => {
            let (it, col, items) = read_item(st, user, id).await?;
            let ItemData::Request(mut r) = it.data else { return Err("That id is a folder, not a request.".into()) };
            apply_request(&mut r, a)?; // optional per-call overrides
            let auth = effective_auth(auth_chain(&r.auth, it.parent_id.as_deref(), &items, &col));
            (r, auth, col.variables)
        }
        None => {
            let mut r = RequestData::default();
            apply_request(&mut r, a)?;
            if r.url.is_empty() {
                return Err("Pass a saved request id, or method + url.".into());
            }
            let auth = effective_auth([&r.auth]);
            (r, auth, vec![])
        }
    };
    let vars = Vars::new(env_vars.as_deref(), &col_vars);
    let mut sreq = build_request(&req, &auth, &vars);
    if let Some(t) = a.get("timeout_ms").and_then(|v| v.as_u64()) {
        sreq.timeout_ms = t.clamp(1000, 300_000);
    }
    let url = sreq.url.clone();
    let method = sreq.method.clone();
    let r = apiferry_core::engine::send(sreq).await?;
    let mut text = if r.body_is_base64 { format!("[binary body, {} bytes]", r.size) } else { r.body };
    if text.chars().count() > MAX_BODY_CHARS {
        text = text.chars().take(MAX_BODY_CHARS).collect::<String>() + "\n… [truncated]";
    }
    Ok(json!({ "request": format!("{method} {url}"), "status": r.status, "status_text": r.status_text, "time_ms": r.time_ms, "size": r.size, "headers": r.headers, "body": text }))
}
