//! Fork and merge: a copy of a collection, in any workspace you can edit, that remembers which
//! request is which. Merge sends the fork's changes to the source; Pull brings the source's
//! into the fork. A summary comes first; every write records a version, so it can be undone.
use crate::api::{need_edit, need_edit_col, role, ApiError, ApiResult, AuthUser, S};
use crate::db::{self, new_id, now};
use apiferry_core::*;
use axum::extract::{Path, Query, State};
use axum::Json;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

/// (source collection, fork item id → source item id)
fn link(c: &Connection, fork_id: &str) -> rusqlite::Result<Option<(String, HashMap<String, String>)>> {
    c.query_row("SELECT source_id, map FROM forks WHERE collection_id=?1", [fork_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .optional()
        .map(|o| o.map(|(s, m)| (s, serde_json::from_str(&m).unwrap_or_default())))
}

fn save_link(c: &Connection, fork_id: &str, source: &str, map: &HashMap<String, String>) -> rusqlite::Result<()> {
    c.execute(
        "INSERT INTO forks(collection_id,source_id,map,at) VALUES(?1,?2,?3,?4) ON CONFLICT(collection_id) DO UPDATE SET map=?3",
        params![fork_id, source, serde_json::to_string(map).unwrap_or_default(), now()],
    )?;
    Ok(())
}

#[derive(Deserialize)]
pub struct NewFork {
    workspace_id: String,
    #[serde(default)]
    name: String,
}

pub async fn fork(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>, Json(b): Json<NewFork>) -> ApiResult<Collection> {
    let (src, items) = {
        let c = st.conn();
        let src = db::get_collection(&c, &id)?.ok_or_else(ApiError::not_found)?;
        (src, db::collection_items(&c, &id)?)
    };
    role(&st, &src.workspace_id, &u)?;
    need_edit(&st, &b.workspace_id, &u)?;
    let ids: HashMap<String, String> = items.iter().map(|it| (it.id.clone(), new_id())).collect();
    let name = b.name.trim();
    let col = Collection {
        id: new_id(),
        workspace_id: b.workspace_id.clone(),
        name: if name.is_empty() { format!("{} (fork)", src.name) } else { name.chars().take(200).collect() },
        rev: 1,
        updated_by: u.name.clone(),
        updated_at: now(),
        ..src.clone()
    };
    let new_items: Vec<Item> = items
        .into_iter()
        .map(|it| Item {
            id: ids[&it.id].clone(),
            collection_id: col.id.clone(),
            parent_id: it.parent_id.as_ref().and_then(|p| ids.get(p).cloned()),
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
        let map: HashMap<String, String> = ids.into_iter().map(|(old, new)| (new, old)).collect();
        save_link(&tx, &col.id, &src.id, &map)?;
        tx.commit()?;
    }
    st.emit(Event::CollectionImported { workspace_id: col.workspace_id.clone(), collection: col.clone(), items: new_items });
    Ok(Json(col))
}

/// Whether a collection is a fork, and of what.
pub async fn info(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>) -> ApiResult<Value> {
    let col = db::get_collection(&st.conn(), &id)?.ok_or_else(ApiError::not_found)?;
    role(&st, &col.workspace_id, &u)?;
    let c = st.conn();
    let forks: i64 = c.query_row("SELECT COUNT(*) FROM forks WHERE source_id=?1", [&id], |r| r.get(0))?;
    let Some((src, _)) = link(&c, &id)? else { return Ok(Json(json!({ "fork": false, "forks": forks }))) };
    let s = db::get_collection(&c, &src)?;
    // only say where it is to people who can open it
    let can_open = s.as_ref().is_some_and(|s| db::role_in(&c, &s.workspace_id, &u.id).ok().flatten().is_some());
    Ok(Json(json!({
        "fork": true, "forks": forks, "source_id": src,
        "source_gone": s.is_none(),
        "source_name": s.as_ref().filter(|_| can_open).map(|s| s.name.clone()),
        "source_workspace": s.as_ref().filter(|_| can_open).map(|s| s.workspace_id.clone()),
    })))
}

#[derive(Deserialize)]
pub struct Dir {
    /// "merge": fork → source; "pull": source → fork.
    dir: String,
}

#[derive(Default, serde::Serialize)]
pub struct Plan {
    changed: Vec<String>,
    added: Vec<String>,
    removed: Vec<String>,
    /// Description, auth, variables or scripts differ.
    settings: bool,
    #[serde(skip)]
    upserts: Vec<Item>,
    #[serde(skip)]
    deletes: Vec<Item>,
    #[serde(skip)]
    new_pairs: Vec<(String, String)>,
    #[serde(skip)]
    target: Option<Collection>,
}

fn same_settings(a: &Collection, b: &Collection) -> bool {
    a.description == b.description && a.auth == b.auth && a.variables == b.variables && a.pre_request_script == b.pre_request_script && a.test_script == b.test_script
}

fn depth(all: &[Item], it: &Item) -> usize {
    let mut d = 0;
    let mut p = it.parent_id.clone();
    while let Some(id) = p {
        d += 1;
        p = all.iter().find(|x| x.id == id).and_then(|x| x.parent_id.clone());
        if d > 64 {
            break;
        }
    }
    d
}

/// What `dir` would change in the target, computed from the pairs `from id → to id`.
fn plan(c: &Connection, fork_id: &str, dir: &str, by: &str) -> Result<(Plan, String, String, HashMap<String, String>), ApiError> {
    let (src_id, map) = link(c, fork_id)?.ok_or_else(|| ApiError::bad("This collection isn't a fork."))?;
    db::get_collection(c, &src_id)?.ok_or_else(|| ApiError::bad("The collection this was forked from has been deleted."))?;
    let (from_id, to_id) = if dir == "pull" { (src_id.clone(), fork_id.to_string()) } else { (fork_id.to_string(), src_id.clone()) };
    let pairs: HashMap<String, String> = if dir == "pull" { map.iter().map(|(f, s)| (s.clone(), f.clone())).collect() } else { map.clone() };
    let from_col = db::get_collection(c, &from_id)?.ok_or_else(ApiError::not_found)?;
    let to_col = db::get_collection(c, &to_id)?.ok_or_else(ApiError::not_found)?;
    let from = db::collection_items(c, &from_id)?;
    let to = db::collection_items(c, &to_id)?;
    let to_by_id: HashMap<&str, &Item> = to.iter().map(|i| (i.id.as_str(), i)).collect();
    let mut p = Plan::default();
    let t = now();
    // ids for items new in the target, so children can point at their new parents
    let mut pair: HashMap<String, String> = pairs.iter().filter(|(_, v)| to_by_id.contains_key(v.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();
    let mut order: Vec<&Item> = from.iter().collect();
    order.sort_by_key(|i| depth(&from, i));
    for f in order {
        let parent = f.parent_id.as_ref().and_then(|x| pair.get(x).cloned());
        match pair.get(&f.id).and_then(|tid| to_by_id.get(tid.as_str())) {
            Some(cur) => {
                if cur.name != f.name || cur.data != f.data || cur.parent_id != parent || cur.sort != f.sort {
                    p.changed.push(f.name.clone());
                    p.upserts.push(Item { name: f.name.clone(), data: f.data.clone(), parent_id: parent, sort: f.sort, rev: cur.rev + 1, updated_by: by.into(), updated_at: t, ..(*cur).clone() });
                }
            }
            None => {
                let nid = new_id();
                pair.insert(f.id.clone(), nid.clone());
                p.new_pairs.push((f.id.clone(), nid.clone()));
                p.added.push(f.name.clone());
                p.upserts.push(Item { id: nid, collection_id: to_id.clone(), parent_id: parent, rev: 1, updated_by: by.into(), updated_at: t, ..f.clone() });
            }
        }
    }
    // paired before, gone from the side being sent now: remove (items only the target has stay)
    let from_ids: HashSet<&str> = from.iter().map(|i| i.id.as_str()).collect();
    for (fid, tid) in &pairs {
        if !from_ids.contains(fid.as_str()) {
            if let Some(cur) = to_by_id.get(tid.as_str()) {
                p.removed.push(cur.name.clone());
                p.deletes.push((*cur).clone());
            }
        }
    }
    if !same_settings(&from_col, &to_col) {
        p.settings = true;
        p.target = Some(Collection {
            description: from_col.description.clone(),
            auth: from_col.auth.clone(),
            variables: from_col.variables.clone(),
            pre_request_script: from_col.pre_request_script.clone(),
            test_script: from_col.test_script.clone(),
            rev: to_col.rev + 1,
            updated_by: by.into(),
            updated_at: t,
            ..to_col
        });
    }
    Ok((p, src_id, to_id, map))
}

fn check(st: &crate::AppState, u: &User, fork_id: &str, dir: &str) -> Result<(), ApiError> {
    if dir != "merge" && dir != "pull" {
        return Err(ApiError::bad("dir is merge or pull."));
    }
    let (fork, src) = {
        let c = st.conn();
        let fork = db::get_collection(&c, fork_id)?.ok_or_else(ApiError::not_found)?;
        let src = link(&c, fork_id)?.and_then(|(s, _)| db::get_collection(&c, &s).ok().flatten());
        (fork, src)
    };
    role(st, &fork.workspace_id, u)?;
    let Some(src) = src else { return Ok(()) }; // plan() says what's wrong
    if dir == "merge" {
        role(st, &src.workspace_id, u)?;
        need_edit_col(st, &src.workspace_id, &src.id, u)
    } else {
        role(st, &src.workspace_id, u)?;
        need_edit_col(st, &fork.workspace_id, &fork.id, u)
    }
}

/// What Merge or Pull would change (nothing is written).
pub async fn preview(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>, Query(d): Query<Dir>) -> ApiResult<Plan> {
    check(&st, &u, &id, &d.dir)?;
    let (p, ..) = plan(&st.conn(), &id, &d.dir, &u.name)?;
    Ok(Json(p))
}

pub async fn apply(State(st): S, AuthUser(u): AuthUser, Path(id): Path<String>, Json(d): Json<Dir>) -> ApiResult<Plan> {
    check(&st, &u, &id, &d.dir)?;
    let (p, wid) = {
        let c = st.conn();
        let (p, src_id, to_id, mut map) = plan(&c, &id, &d.dir, &u.name)?;
        let wid = db::get_collection(&c, &to_id)?.ok_or_else(ApiError::not_found)?.workspace_id;
        let tx = c.unchecked_transaction()?;
        for it in &p.upserts {
            db::save_item(&tx, it)?;
        }
        for it in &p.deletes {
            let kind = if it.data.is_folder() { "folder" } else { "request" };
            db::record_version(&tx, &wid, kind, &it.id, &it.name, &json!({ "items": [it] }).to_string(), it.rev, "delete", &u.name)?;
            tx.execute("DELETE FROM items WHERE id=?", [&it.id])?;
        }
        if let Some(col) = &p.target {
            db::save_collection(&tx, col)?;
        }
        // remember the new pairs, and forget the removed ones
        for (from, to) in &p.new_pairs {
            if d.dir == "pull" { map.insert(to.clone(), from.clone()) } else { map.insert(from.clone(), to.clone()) };
        }
        let gone: HashSet<&str> = p.deletes.iter().map(|i| i.id.as_str()).collect();
        map.retain(|f, s| !gone.contains(if d.dir == "pull" { f.as_str() } else { s.as_str() }));
        let from_ids: HashSet<String> = db::collection_items(&tx, if d.dir == "pull" { &src_id } else { &id })?.into_iter().map(|i| i.id).collect();
        map.retain(|f, s| from_ids.contains(if d.dir == "pull" { s } else { f }));
        save_link(&tx, &id, &src_id, &map)?;
        tx.commit()?;
        (p, wid)
    };
    if !p.upserts.is_empty() {
        st.emit(Event::ItemsUpserted { workspace_id: wid.clone(), items: p.upserts.clone() });
    }
    if !p.deletes.is_empty() {
        st.emit(Event::ItemsDeleted { workspace_id: wid.clone(), ids: p.deletes.iter().map(|i| i.id.clone()).collect() });
    }
    if let Some(col) = &p.target {
        st.emit(Event::CollectionUpserted { workspace_id: wid, collection: col.clone() });
    }
    Ok(Json(p))
}
