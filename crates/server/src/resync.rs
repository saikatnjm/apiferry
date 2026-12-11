//! Re-sync a collection from the OpenAPI / Swagger link it was imported from: new endpoints
//! are added (into folders named like the spec's tags), and, if asked, requests whose
//! definition changed are updated, keeping their examples, scripts, captures and settings.
//! Requests the spec no longer has are listed, never deleted.
use crate::api::{need_edit_col, role, ApiError, ApiResult, AuthUser, S};
use crate::db::{self, new_id, now};
use apiferry_core::import::ImportedItem;
use apiferry_core::*;
use axum::extract::{Path, State};
use axum::Json;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;

pub fn save_link(c: &Connection, collection_id: &str, url: &str, insecure: bool) -> rusqlite::Result<()> {
    c.execute(
        "INSERT INTO spec_links(collection_id,url,insecure,synced_at) VALUES(?1,?2,?3,?4)
         ON CONFLICT(collection_id) DO UPDATE SET url=?2, insecure=?3, synced_at=?4",
        params![collection_id, url, insecure as i64, now()],
    )?;
    Ok(())
}

fn get_link(c: &Connection, collection_id: &str) -> rusqlite::Result<Option<(String, bool, i64)>> {
    c.query_row("SELECT url, insecure, synced_at FROM spec_links WHERE collection_id=?1", [collection_id], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? != 0, r.get(2)?)))
        .optional()
}

/// "GET /pets/:id" from any form of the URL ({{baseUrl}}/pets/:id, https://host/v1/pets/{id}?x=1).
fn key(r: &RequestData) -> String {
    let mut u = r.url.trim();
    if let Some(i) = u.find("://") {
        u = &u[i + 3..];
        u = u.find('/').map(|j| &u[j..]).unwrap_or("/");
    } else if u.starts_with("{{") {
        u = u.find("}}").map(|j| &u[j + 2..]).unwrap_or(u);
    }
    let u = u.split(['?', '#']).next().unwrap_or("");
    let path: Vec<String> = u
        .split('/')
        .filter(|s| !s.is_empty())
        .map(|s| if s.starts_with(':') || (s.starts_with('{') && s.ends_with('}')) { "*".to_string() } else { s.to_lowercase() })
        .collect();
    format!("{} /{}", r.method.to_uppercase(), path.join("/"))
}

/// The parts of a request a spec describes.
fn spec_part(r: &RequestData) -> (String, String, Vec<KV>, Vec<KV>, Body) {
    (r.method.to_uppercase(), r.url.clone(), r.params.clone(), r.headers.clone(), r.body.clone())
}

struct SpecReq {
    folders: Vec<String>,
    name: String,
    data: RequestData,
}

fn flatten(list: &[ImportedItem], path: &mut Vec<String>, out: &mut Vec<SpecReq>) {
    for it in list {
        match &it.data {
            ItemData::Folder(_) => {
                path.push(it.name.clone());
                flatten(&it.children, path, out);
                path.pop();
            }
            ItemData::Request(r) => out.push(SpecReq { folders: path.clone(), name: it.name.clone(), data: r.clone() }),
        }
    }
}

#[derive(Default, serde::Serialize)]
pub struct Plan {
    url: String,
    added: Vec<String>,
    changed: Vec<String>,
    /// In the collection but no longer in the spec (kept).
    missing: Vec<String>,
    /// Collection variables the spec has and the collection doesn't (e.g. baseUrl).
    new_variables: Vec<String>,
}

async fn fetch(st: &crate::AppState, id: &str, url_override: Option<String>) -> Result<(Collection, String, bool, Vec<SpecReq>, Vec<KV>), ApiError> {
    let (col, link) = {
        let c = st.conn();
        (db::get_collection(&c, id)?.ok_or_else(ApiError::not_found)?, get_link(&c, id)?)
    };
    let (url, insecure) = match (url_override.filter(|u| !u.trim().is_empty()), link) {
        (Some(u), l) => (u.trim().to_string(), l.is_some_and(|l| l.1)),
        (None, Some((u, ins, _))) => (u, ins),
        (None, None) => return Err(ApiError::bad("This collection has no spec link yet. Enter the link of its OpenAPI or Swagger spec.")),
    };
    let r = import::remote::import_url(&url, insecure).await.map_err(ApiError::bad)?;
    let Some(spec) = r.result.collections.first() else { return Err(ApiError::bad("No API definition was found at that link.")) };
    let mut reqs = vec![];
    flatten(&spec.items, &mut vec![], &mut reqs);
    Ok((col, url, insecure, reqs, spec.variables.clone()))
}

fn plan(c: &Connection, col: &Collection, url: &str, spec: &[SpecReq], vars: &[KV]) -> Result<(Plan, Vec<Item>), ApiError> {
    let items = db::collection_items(c, &col.id)?;
    let mut have: HashMap<String, &Item> = HashMap::new();
    for it in &items {
        if let ItemData::Request(r) = &it.data {
            have.entry(key(r)).or_insert(it);
        }
    }
    let mut p = Plan { url: url.to_string(), ..Default::default() };
    let mut seen = std::collections::HashSet::new();
    for s in spec {
        let k = key(&s.data);
        seen.insert(k.clone());
        match have.get(&k) {
            None => p.added.push(format!("{} {}", s.data.method.to_uppercase(), s.name)),
            Some(it) => {
                if let ItemData::Request(r) = &it.data {
                    if spec_part(r) != spec_part(&s.data) {
                        p.changed.push(it.name.clone());
                    }
                }
            }
        }
    }
    for (k, it) in &have {
        if !seen.contains(k) {
            p.missing.push(it.name.clone());
        }
    }
    p.missing.sort();
    p.new_variables = vars.iter().filter(|v| !col.variables.iter().any(|x| x.key == v.key)).map(|v| v.key.clone()).collect();
    Ok((p, items))
}

#[derive(Deserialize, Default)]
pub struct Opts {
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    update_changed: bool,
}

pub async fn info(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>) -> ApiResult<Value> {
    let col = db::get_collection(&st.conn(), &id)?.ok_or_else(ApiError::not_found)?;
    role(&st, &col.workspace_id, &u)?;
    let l = get_link(&st.conn(), &id)?;
    Ok(Json(json!({ "url": l.as_ref().map(|l| l.0.clone()), "synced_at": l.map(|l| l.2) })))
}

/// What a re-sync would do (nothing is written). POST, because it fetches the spec.
pub async fn preview(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>, Json(o): Json<Opts>) -> ApiResult<Plan> {
    let col = db::get_collection(&st.conn(), &id)?.ok_or_else(ApiError::not_found)?;
    need_edit_col(&st, &col.workspace_id, &id, &u)?;
    let (col, url, _, spec, vars) = fetch(&st, &id, o.url).await?;
    let (p, _) = plan(&st.conn(), &col, &url, &spec, &vars)?;
    Ok(Json(p))
}

pub async fn apply(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>, Json(o): Json<Opts>) -> ApiResult<Plan> {
    let col = db::get_collection(&st.conn(), &id)?.ok_or_else(ApiError::not_found)?;
    need_edit_col(&st, &col.workspace_id, &id, &u)?;
    let (_, url, insecure, spec, vars) = fetch(&st, &id, o.url).await?;
    // the fetch can take a while: check again
    need_edit_col(&st, &col.workspace_id, &id, &u)?;
    let t = now();
    let (p, upserts, col_after) = {
        let c = st.conn();
        let col = db::get_collection(&c, &id)?.ok_or_else(ApiError::not_found)?;
        let (p, items) = plan(&c, &col, &url, &spec, &vars)?;
        let mut have: HashMap<String, Item> = HashMap::new();
        for it in &items {
            if let ItemData::Request(r) = &it.data {
                have.entry(key(r)).or_insert_with(|| it.clone());
            }
        }
        // folders by (parent, name), created on demand for new endpoints
        let mut folders: HashMap<(Option<String>, String), String> =
            items.iter().filter(|i| i.data.is_folder()).map(|i| ((i.parent_id.clone(), i.name.clone()), i.id.clone())).collect();
        let mut next_sort = items.iter().map(|i| i.sort).fold(0.0, f64::max) + 1024.0;
        let mut upserts: Vec<Item> = vec![];
        let tx = c.unchecked_transaction()?;
        for s in &spec {
            let k = key(&s.data);
            match have.get(&k) {
                Some(cur) => {
                    let ItemData::Request(r) = &cur.data else { continue };
                    if o.update_changed && spec_part(r) != spec_part(&s.data) {
                        let data = RequestData {
                            method: s.data.method.clone(),
                            url: s.data.url.clone(),
                            params: s.data.params.clone(),
                            headers: s.data.headers.clone(),
                            body: s.data.body.clone(),
                            description: if r.description.trim().is_empty() { s.data.description.clone() } else { r.description.clone() },
                            ..r.clone()
                        };
                        let next = Item { data: ItemData::Request(data), rev: cur.rev + 1, updated_by: u.name.clone(), updated_at: t, ..cur.clone() };
                        db::save_item(&tx, &next)?;
                        upserts.push(next);
                    }
                }
                None => {
                    let mut parent: Option<String> = None;
                    for f in &s.folders {
                        let fk = (parent.clone(), f.clone());
                        let fid = match folders.get(&fk) {
                            Some(id) => id.clone(),
                            None => {
                                let folder = Item {
                                    id: new_id(),
                                    collection_id: id.clone(),
                                    parent_id: parent.clone(),
                                    name: f.clone(),
                                    sort: next_sort,
                                    data: ItemData::Folder(Default::default()),
                                    rev: 1,
                                    updated_by: u.name.clone(),
                                    updated_at: t,
                                };
                                next_sort += 1024.0;
                                db::save_item(&tx, &folder)?;
                                folders.insert(fk, folder.id.clone());
                                let fid = folder.id.clone();
                                upserts.push(folder);
                                fid
                            }
                        };
                        parent = Some(fid);
                    }
                    let it = Item {
                        id: new_id(),
                        collection_id: id.clone(),
                        parent_id: parent,
                        name: s.name.clone(),
                        sort: next_sort,
                        data: ItemData::Request(s.data.clone()),
                        rev: 1,
                        updated_by: u.name.clone(),
                        updated_at: t,
                    };
                    next_sort += 1024.0;
                    db::save_item(&tx, &it)?;
                    have.insert(k, it.clone());
                    upserts.push(it);
                }
            }
        }
        let mut col_after = None;
        if !p.new_variables.is_empty() {
            let mut vs = col.variables.clone();
            vs.extend(vars.iter().filter(|v| p.new_variables.contains(&v.key)).cloned());
            let next = Collection { variables: vs, rev: col.rev + 1, updated_by: u.name.clone(), updated_at: t, ..col.clone() };
            db::save_collection(&tx, &next)?;
            col_after = Some(next);
        }
        save_link(&tx, &id, &url, insecure)?;
        tx.commit()?;
        (p, upserts, col_after)
    };
    if !upserts.is_empty() {
        st.emit(Event::ItemsUpserted { workspace_id: col.workspace_id.clone(), items: upserts });
    }
    if let Some(c) = col_after {
        st.emit(Event::CollectionUpserted { workspace_id: col.workspace_id.clone(), collection: c });
    }
    let mut p = p;
    if !o.update_changed {
        p.changed.clear(); // reported in the preview; left as they were
    }
    Ok(Json(p))
}
