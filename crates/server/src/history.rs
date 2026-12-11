//! Version history, the workspace activity feed, and restore.
use crate::api::{need_edit, role, ApiError, ApiResult, AuthUser, S};
use crate::db::{self, now};
use apiferry_core::*;
use axum::extract::{Path, Query, State};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
pub struct Page {
    before: Option<i64>,
}

pub async fn activity(State(st): S, AuthUser(u): AuthUser, Path(wid): Path<String>, Query(p): Query<Page>) -> ApiResult<Vec<Version>> {
    role(&st, &wid, &u)?;
    Ok(Json(db::activity(&st.conn(), &wid, p.before, 50)?))
}

pub async fn doc_history(State(st): S, AuthUser(u): AuthUser, Path(doc): Path<String>) -> ApiResult<Vec<Version>> {
    let list = db::doc_history(&st.conn(), &doc)?;
    if let Some(v) = list.first() {
        role(&st, &v.workspace_id, &u)?;
    }
    Ok(Json(list))
}

pub async fn get_version(State(st): S, AuthUser(u): AuthUser, Path(id): Path<i64>) -> ApiResult<Version> {
    let v = db::get_version(&st.conn(), id)?.ok_or_else(ApiError::not_found)?;
    role(&st, &v.workspace_id, &u)?;
    Ok(Json(v))
}

fn parse<T: serde::de::DeserializeOwned>(v: &Value) -> Result<T, ApiError> {
    serde_json::from_value(v.clone()).map_err(|_| ApiError::bad("This version can't be read by this server version."))
}

/// Puts a version back: an earlier state of a document that still exists, or a deleted one.
pub async fn restore(State(st): S, AuthUser(u): AuthUser, Path(id): Path<i64>) -> ApiResult<Value> {
    let v = db::get_version(&st.conn(), id)?.ok_or_else(ApiError::not_found)?;
    need_edit(&st, &v.workspace_id, &u)?;
    // and, for what lives in a collection, the person's own role on it
    let col = match v.kind.as_str() {
        "collection" => Some(v.doc_id.clone()),
        "environment" => None,
        _ => v.data.get("collection_id").or_else(|| v.data.pointer("/items/0/collection_id")).and_then(|x| x.as_str()).map(String::from),
    };
    if let Some(cid) = col.filter(|c| db::get_collection(&st.conn(), c).ok().flatten().is_some()) {
        crate::api::need_edit_col(&st, &v.workspace_id, &cid, &u)?;
    }
    let wid = v.workspace_id.clone();
    let t = now();
    let mut events = vec![];
    {
        let c = st.conn();
        let tx = c.unchecked_transaction()?;
        match (v.action.as_str(), v.kind.as_str()) {
            ("delete", "collection") => {
                if db::get_collection(&tx, &v.doc_id)?.is_some() {
                    return Err(ApiError::bad("This collection has been restored already."));
                }
                let mut col: Collection = parse(&v.data["collection"])?;
                col.workspace_id = wid.clone();
                col.rev += 1;
                col.updated_by = u.name.clone();
                col.updated_at = t;
                db::save_collection_as(&tx, &col, Some("restore"))?;
                let mut items: Vec<Item> = parse(&v.data["items"])?;
                for it in items.iter_mut() {
                    it.rev += 1;
                    it.updated_at = t;
                    db::save_item_as(&tx, it, Some("quiet"))?;
                }
                let mut ids: Vec<String> = items.iter().map(|i| i.id.clone()).collect();
                ids.push(col.id.clone());
                events.push(Event::Restored { workspace_id: wid.clone(), ids });
                events.push(Event::CollectionImported { workspace_id: wid.clone(), collection: col, items });
            }
            ("delete", "request" | "folder") => {
                let mut items: Vec<Item> = parse(&v.data["items"])?;
                let Some(root) = items.first() else { return Err(ApiError::bad("Nothing to restore.")) };
                if db::get_collection(&tx, &root.collection_id)?.is_none() {
                    return Err(ApiError::bad("Its collection was deleted: restore the collection first."));
                }
                if db::get_item(&tx, &root.id)?.is_some() {
                    return Err(ApiError::bad("This has been restored already."));
                }
                // the folder it was in may be gone: then it goes to the collection's top level
                let parent_ok = match &root.parent_id {
                    Some(p) => db::get_item(&tx, p)?.is_some_and(|x| x.data.is_folder()),
                    None => true,
                };
                for (i, it) in items.iter_mut().enumerate() {
                    if i == 0 && !parent_ok {
                        it.parent_id = None;
                    }
                    it.rev += 1;
                    it.updated_by = u.name.clone();
                    it.updated_at = t;
                    db::save_item_as(&tx, it, Some(if i == 0 { "restore" } else { "quiet" }))?;
                }
                events.push(Event::Restored { workspace_id: wid.clone(), ids: items.iter().map(|i| i.id.clone()).collect() });
                events.push(Event::ItemsUpserted { workspace_id: wid.clone(), items });
            }
            ("delete", "environment") => {
                if db::get_env(&tx, &v.doc_id)?.is_some() {
                    return Err(ApiError::bad("This environment has been restored already."));
                }
                let mut e: Environment = parse(&v.data)?;
                e.workspace_id = wid.clone();
                e.rev += 1;
                e.updated_by = u.name.clone();
                e.updated_at = t;
                db::save_env_as(&tx, &e, Some("restore"))?;
                events.push(Event::Restored { workspace_id: wid.clone(), ids: vec![e.id.clone()] });
                events.push(Event::EnvironmentUpserted { workspace_id: wid.clone(), environment: e });
            }
            (_, "collection") => {
                let cur = db::get_collection(&tx, &v.doc_id)?.ok_or_else(|| ApiError::bad("This collection was deleted: restore it from Activity."))?;
                let old: Collection = parse(&v.data)?;
                let col = Collection {
                    name: old.name,
                    description: old.description,
                    auth: old.auth,
                    variables: old.variables,
                    pre_request_script: old.pre_request_script,
                    test_script: old.test_script,
                    rev: cur.rev + 1,
                    updated_by: u.name.clone(),
                    updated_at: t,
                    ..cur
                };
                db::save_collection_as(&tx, &col, Some("restore"))?;
                events.push(Event::CollectionUpserted { workspace_id: wid.clone(), collection: col });
            }
            (_, "request" | "folder") => {
                let cur = db::get_item(&tx, &v.doc_id)?.ok_or_else(|| ApiError::bad("This was deleted: restore it from Activity."))?;
                let old: Item = parse(&v.data)?;
                let mut next = cur.clone();
                next.name = old.name;
                next.data = old.data;
                next.rev = cur.rev + 1;
                next.updated_by = u.name.clone();
                next.updated_at = t;
                db::save_item_as(&tx, &next, Some("restore"))?;
                events.push(Event::ItemUpserted { workspace_id: wid.clone(), item: next });
            }
            (_, "environment") => {
                let cur = db::get_env(&tx, &v.doc_id)?.ok_or_else(|| ApiError::bad("This environment was deleted: restore it from Activity."))?;
                let old: Environment = parse(&v.data)?;
                let e = Environment { name: old.name, variables: old.variables, rev: cur.rev + 1, updated_by: u.name.clone(), updated_at: t, ..cur };
                db::save_env_as(&tx, &e, Some("restore"))?;
                events.push(Event::EnvironmentUpserted { workspace_id: wid.clone(), environment: e });
            }
            _ => return Err(ApiError::bad("This version can't be restored.")),
        }
        tx.commit()?;
    }
    for e in events {
        st.emit(e);
    }
    Ok(Json(json!({ "ok": true })))
}
