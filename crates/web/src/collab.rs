//! Team collaboration: a document's Changelog (version history, restore) and the workspace
//! Activity feed. Nothing here loads until a panel is opened.
use crate::api;
use crate::icons::icon;
use crate::store::*;
use crate::util::ago;
use apiferry_core::*;
use leptos::prelude::*;
use leptos::task::spawn_local;
use std::time::Duration;

fn verb(action: &str) -> &'static str {
    match action {
        "create" => "created",
        "delete" => "deleted",
        "restore" => "restored",
        _ => "edited",
    }
}

/// The current revision of a document in the open workspace (None: deleted or unknown).
fn doc_rev(s: Store, id: &str) -> Option<i64> {
    s.item(id)
        .map(|i| i.rev)
        .or_else(|| s.collection(id).map(|c| c.rev))
        .or_else(|| s.envs.with(|es| es.iter().find(|e| e.id == id).map(|e| e.rev)))
}

/// Opens (or closes) the right-side panel for a document.
pub fn toggle_side(s: Store, kind: &'static str, doc_id: Option<String>) {
    let Some(doc_id) = doc_id else { return };
    let next = SidePane { kind, doc_id };
    s.side.update(|p| *p = if p.as_ref() == Some(&next) { None } else { Some(next) });
}

/// The header button that opens a document's Changelog.
pub fn changelog_button(s: Store, doc: impl Fn() -> Option<String> + Copy + Send + Sync + 'static) -> impl IntoView {
    view! {
        <button class="btn" class:on=move || s.side.with(|p| p.as_ref().is_some_and(|p| p.kind == "changelog" && Some(&p.doc_id) == doc().as_ref()))
            title="Changelog: who changed this and when; view or restore an earlier version"
            disabled=move || doc().is_none()
            on:click=move |_| toggle_side(s, "changelog", doc())>{icon("history")}</button>
    }
}

/// The header button that opens a document's Comments, with how many there are.
pub fn comments_button(s: Store, doc: impl Fn() -> Option<String> + Copy + Send + Sync + 'static) -> impl IntoView {
    let n = move || doc().and_then(|d| s.comment_counts.with(|m| m.get(&d).copied())).unwrap_or(0);
    view! {
        <button class="btn" class:on=move || s.side.with(|p| p.as_ref().is_some_and(|p| p.kind == "comments" && Some(&p.doc_id) == doc().as_ref()))
            title="Comments" disabled=move || doc().is_none()
            on:click=move |_| toggle_side(s, "comments", doc())>
            {icon("comment")}{move || (n() > 0).then(|| view! { <span class="count">{n()}</span> })}
        </button>
    }
}

#[component]
pub fn SidePanel() -> impl IntoView {
    let s = store();
    move || {
        s.side.get().map(|p| {
            let title = if p.kind == "changelog" { "Changelog" } else { "Comments" };
            view! {
                <aside class="side-panel">
                    <div class="side-head">
                        <b>{title}</b>
                        <span class="spacer"></span>
                        <button class="icon-btn" title="Close" on:click=move |_| s.side.set(None)>"×"</button>
                    </div>
                    {if p.kind == "changelog" { view! { <Changelog doc_id=p.doc_id.clone() /> }.into_any() } else { view! { <Comments doc_id=p.doc_id.clone() /> }.into_any() }}
                </aside>
            }
        })
    }
}

#[component]
fn Changelog(doc_id: String) -> impl IntoView {
    let s = store();
    let id = StoredValue::new(doc_id);
    let list = RwSignal::new(None::<Result<Vec<Version>, String>>);
    // reload when this document changes (anyone's save arrives as a new revision)
    Effect::new(move |_| {
        let _ = doc_rev(s, &id.get_value());
        let id = id.get_value();
        spawn_local(async move {
            list.set(Some(api::get::<Vec<Version>>(&format!("/history/{id}")).await.map_err(|e| e.msg)));
        });
    });
    view! {
        <div class="side-body">
            {move || match list.get() {
                None => view! { <p class="muted small">"Loading…"</p> }.into_any(),
                Some(Err(e)) => view! { <p class="muted small">{e}</p> }.into_any(),
                Some(Ok(v)) if v.is_empty() => view! { <p class="muted small">"No changes recorded yet. Changes made from now on show here."</p> }.into_any(),
                Some(Ok(v)) => v.into_iter().enumerate().map(|(i, x)| {
                    let vid = x.id;
                    let current = i == 0 && x.action != "delete";
                    view! {
                        <div class="ver-row" on:click=move |_| s.modal.set(Some(Modal::Version { id: vid }))>
                            <div><b>{x.by.clone()}</b>" "{verb(&x.action)}{current.then(|| view! { <span class="ver-tag">"Current"</span> })}</div>
                            <div class="muted small">{ago(x.at)}</div>
                        </div>
                    }
                }).collect_view().into_any(),
            }}
            <p class="muted small side-note">"Edits by one person within 10 minutes count as one change. The last 50 changes are kept."</p>
        </div>
    }
}

/// Sidebar: the workspace's Activity feed.
#[component]
pub fn ActivityPanel() -> impl IntoView {
    let s = store();
    let list = RwSignal::new(Vec::<Version>::new());
    let more = RwSignal::new(false);
    let loaded = RwSignal::new(false);
    let load = move |before: Option<i64>| {
        let Some(wid) = s.workspace_id.get_untracked() else { return };
        spawn_local(async move {
            let q = before.map(|b| format!("?before={b}")).unwrap_or_default();
            if let Ok(v) = api::get::<Vec<Version>>(&format!("/workspaces/{wid}/activity{q}")).await {
                more.set(v.len() == 50);
                if before.is_some() {
                    list.update(|l| l.extend(v));
                } else {
                    list.set(v);
                }
                loaded.set(true);
            }
        });
    };
    // changes arrive in bursts (autosave): refresh once they settle
    let timer = StoredValue::new(None::<TimeoutHandle>);
    Effect::new(move |first: Option<()>| {
        s.workspace_id.track();
        s.activity_rev.track();
        if let Some(h) = timer.get_value() {
            h.clear();
        }
        if first.is_none() {
            load(None);
        } else {
            timer.set_value(set_timeout_with_handle(move || load(None), Duration::from_millis(1500)).ok());
        }
    });
    on_cleanup(move || {
        if let Some(h) = timer.get_value() {
            h.clear();
        }
    });
    let open = move |v: &Version| {
        if v.action == "delete" || doc_rev(s, &v.doc_id).is_none() {
            s.modal.set(Some(Modal::Version { id: v.id }));
            return;
        }
        match v.kind.as_str() {
            "collection" => s.open_collection_tab(&v.doc_id),
            "environment" => s.open_env_tab(&v.doc_id),
            _ => s.open_item(&v.doc_id, false),
        }
    };
    view! {
        <div class="panel-list activity">
            {move || (loaded.get() && list.with(|l| l.is_empty())).then(|| view! { <p class="muted small pad">"Nothing has changed in this workspace yet."</p> })}
            {move || list.get().into_iter().map(|v| {
                let v2 = v.clone();
                let kind_ico = match v.kind.as_str() { "collection" => "collection", "folder" => "folder", "environment" => "env", _ => "http" };
                view! {
                    <div class="act-row" class:deleted=v.action == "delete" on:click=move |_| open(&v2)
                        title=if v.action == "delete" { "Deleted: click to see it and restore it" } else { "Open" }>
                        <span class="act-ico">{icon(kind_ico)}</span>
                        <span class="act-text">
                            <b>{v.by.clone()}</b>" "{verb(&v.action)}" "<span class="act-name">{v.name.clone()}</span>
                            <span class="muted small act-when">{ago(v.at)}</span>
                        </span>
                    </div>
                }
            }).collect_view()}
            <Show when=move || more.get()>
                <button class="btn small load-more" on:click=move |_| load(list.with_untracked(|l| l.last().map(|v| v.id)))>"Load more"</button>
            </Show>
        </div>
    }
}

/// What the version holds, as comparable text.
fn version_text(kind: &str, data: &serde_json::Value) -> String {
    let pick = match kind {
        "request" | "folder" => data.get("data").cloned().unwrap_or_default(),
        "collection" => serde_json::json!({
            "name": data["name"], "description": data["description"], "auth": data["auth"],
            "variables": data["variables"], "pre_request_script": data["pre_request_script"], "test_script": data["test_script"]
        }),
        _ => serde_json::json!({ "name": data["name"], "variables": data["variables"] }),
    };
    serde_json::to_string_pretty(&sorted(pick)).unwrap_or_default()
}

/// Keys in one order on both sides, so only real changes show; empty values are left out
/// (an older copy may simply not have a field that is empty now).
fn sorted(v: serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
    match v {
        Value::Object(m) => {
            let mut kv: Vec<(String, Value)> = m
                .into_iter()
                .filter(|(_, v)| !(v.is_null() || v.as_str() == Some("") || v.as_array().is_some_and(|a| a.is_empty()) || v.as_object().is_some_and(|o| o.is_empty())))
                .map(|(k, v)| (k, sorted(v)))
                .collect();
            kv.sort_by(|a, b| a.0.cmp(&b.0));
            Value::Object(kv.into_iter().collect())
        }
        Value::Array(a) => Value::Array(a.into_iter().map(sorted).collect()),
        x => x,
    }
}

fn current_text(s: Store, kind: &str, id: &str) -> Option<String> {
    let v = match kind {
        "request" | "folder" => serde_json::to_value(s.item(id)?).ok()?,
        "collection" => serde_json::to_value(s.collection(id)?).ok()?,
        _ => serde_json::to_value(s.envs.with_untracked(|es| es.iter().find(|e| e.id == id).cloned())?).ok()?,
    };
    Some(version_text(kind, &v))
}

/// A line diff (longest common subsequence): (tag, line) with tag ' ', '-' (only in the
/// version) or '+' (only now). Long documents fall back to a plain comparison.
fn diff(old: &str, new: &str) -> Vec<(char, String)> {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    if a.len() * b.len() > 400_000 {
        let mut out: Vec<(char, String)> = a.iter().filter(|l| !b.contains(l)).map(|l| ('-', l.to_string())).collect();
        out.extend(b.iter().filter(|l| !a.contains(l)).map(|l| ('+', l.to_string())));
        return out;
    }
    let (n, m) = (a.len(), b.len());
    let mut t = vec![vec![0u16; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            t[i][j] = if a[i] == b[j] { t[i + 1][j + 1] + 1 } else { t[i + 1][j].max(t[i][j + 1]) };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, vec![]);
    while i < n || j < m {
        if i < n && j < m && a[i] == b[j] {
            out.push((' ', a[i].to_string()));
            i += 1;
            j += 1;
        } else if j < m && (i == n || t[i][j + 1] >= t[i + 1][j]) {
            out.push(('+', b[j].to_string()));
            j += 1;
        } else {
            out.push(('-', a[i].to_string()));
            i += 1;
        }
    }
    out
}

#[component]
pub fn VersionDialog(id: i64) -> impl IntoView {
    let s = store();
    let ver = RwSignal::new(None::<Result<Version, String>>);
    let busy = RwSignal::new(false);
    spawn_local(async move {
        ver.set(Some(api::get::<Version>(&format!("/versions/{id}")).await.map_err(|e| e.msg)));
    });
    let restore = move |_| {
        busy.set(true);
        spawn_local(async move {
            match api::post::<serde_json::Value>(&format!("/versions/{id}/restore"), &serde_json::json!({})).await {
                Ok(_) => {
                    s.toast("Restored");
                    s.modal.set(None);
                }
                Err(e) => s.error(e.msg),
            }
            busy.set(false);
        });
    };
    view! {
        <div class="modal-head">
            <h3>{move || ver.with(|v| match v { Some(Ok(v)) => format!("{} · {} by {}, {}", v.name, verb(&v.action), v.by, ago(v.at)), _ => "Version".into() })}</h3>
            <button class="icon-btn" on:click=move |_| s.modal.set(None)>"×"</button>
        </div>
        <div class="modal-body version-view">
            {move || match ver.get() {
                None => view! { <p class="muted">"Loading…"</p> }.into_any(),
                Some(Err(e)) => view! { <p class="muted">{e}</p> }.into_any(),
                Some(Ok(v)) if v.action == "delete" => {
                    let n = v.data.get("items").and_then(|i| i.as_array()).map(|a| a.len()).unwrap_or(0);
                    let what = match v.kind.as_str() {
                        "collection" => format!("The collection \"{}\" with {n} requests and folders.", v.name),
                        "folder" => format!("The folder \"{}\" with {} requests and folders in it.", v.name, n.saturating_sub(1)),
                        "environment" => format!("The environment \"{}\".", v.name),
                        _ => format!("The request \"{}\".", v.name),
                    };
                    view! { <p>{what}" Restore puts it back where it was."</p> }.into_any()
                }
                Some(Ok(v)) => {
                    let was = version_text(&v.kind, &v.data);
                    match current_text(s, &v.kind, &v.doc_id) {
                        None => view! { <p class="muted">"This document isn't in the open workspace any more."</p> }.into_any(),
                        Some(now) if now == was => view! { <p class="muted">"This version is the same as the current one."</p> }.into_any(),
                        Some(now) => view! {
                            <p class="muted small"><span class="diff-key del">"−"</span>" this version   "<span class="diff-key add">"+"</span>" now. Restore brings back the − lines."</p>
                            <pre class="diff">{diff(&was, &now).into_iter().map(|(t, l)| {
                                let cls = match t { '-' => "del", '+' => "add", _ => "same" };
                                view! { <div class=cls>{format!("{t} {l}")}</div> }
                            }).collect_view()}</pre>
                        }.into_any(),
                    }
                }
            }}
        </div>
        <div class="modal-foot">
            <button class="btn" on:click=move |_| s.modal.set(None)>"Close"</button>
            <button class="btn primary" disabled=move || busy.get() || !s.can_edit() || !ver.with(|v| matches!(v, Some(Ok(_))))
                on:click=restore>{move || if ver.with(|v| matches!(v, Some(Ok(v)) if v.action == "delete")) { "Restore" } else { "Restore this version" }}</button>
        </div>
    }
}

#[component]
fn Comments(doc_id: String) -> impl IntoView {
    let s = store();
    let id = StoredValue::new(doc_id);
    let list = RwSignal::new(None::<Result<Vec<Comment>, String>>);
    let text = RwSignal::new(String::new());
    let editing = RwSignal::new(None::<(i64, String)>);
    let busy = RwSignal::new(false);
    let me = move || s.me.with(|m| m.as_ref().map(|m| m.user.id.clone())).unwrap_or_default();
    let can_manage = move || s.workspace().is_some_and(|w| w.role.can_manage());
    let load = move || {
        let id = id.get_value();
        spawn_local(async move {
            list.set(Some(api::get::<Vec<Comment>>(&format!("/comments/{id}")).await.map_err(|e| e.msg)));
        });
    };
    // reload when someone comments here (the count for this document changes)
    Effect::new(move |_| {
        let d = id.get_value();
        s.comment_counts.with(|m| m.get(&d).copied());
        load();
    });
    let post = move || {
        let body = text.get_untracked();
        if body.trim().is_empty() || busy.get_untracked() {
            return;
        }
        busy.set(true);
        let d = id.get_value();
        spawn_local(async move {
            match api::post::<Comment>(&format!("/comments/{d}"), &serde_json::json!({ "body": body })).await {
                Ok(_) => {
                    text.set(String::new());
                    load();
                }
                Err(e) => s.error(e.msg),
            }
            busy.set(false);
        });
    };
    let save_edit = move || {
        let Some((cid, body)) = editing.get_untracked() else { return };
        spawn_local(async move {
            match api::put::<serde_json::Value>(&format!("/comment/{cid}"), &serde_json::json!({ "body": body })).await {
                Ok(_) => {
                    editing.set(None);
                    load();
                }
                Err(e) => s.error(e.msg),
            }
        });
    };
    let remove = move |cid: i64| {
        spawn_local(async move {
            match api::del(&format!("/comment/{cid}")).await {
                Ok(_) => load(),
                Err(e) => s.error(e.msg),
            }
        });
    };
    view! {
        <div class="side-body comments">
            {move || match list.get() {
                None => view! { <p class="muted small pad">"Loading…"</p> }.into_any(),
                Some(Err(e)) => view! { <p class="muted small pad">{e}</p> }.into_any(),
                Some(Ok(v)) if v.is_empty() => view! { <p class="muted small pad">"No comments yet. Ask a question or leave a note for the team."</p> }.into_any(),
                Some(Ok(v)) => v.into_iter().map(|c| {
                    let mine = c.user_id == me();
                    let cid = c.id;
                    let body = c.body.clone();
                    view! {
                        <div class="comment">
                            <div class="comment-head">
                                <b>{c.user_name.clone()}</b>
                                <span class="muted small">{ago(c.at)}{(c.edited_at > 0).then_some(" · edited")}</span>
                                <span class="spacer"></span>
                                {mine.then(|| view! { <button class="link small" on:click=move |_| editing.set(Some((cid, body.clone())))>"Edit"</button> })}
                                {(mine || can_manage()).then(|| view! { <button class="link small" on:click=move |_| remove(cid)>"Delete"</button> })}
                            </div>
                            {move || match editing.get() {
                                Some((e, t)) if e == cid => view! {
                                    <textarea class="comment-input" prop:value=t on:input=move |ev| { let v = event_target_value(&ev); editing.update(|x| if let Some(x) = x { x.1 = v }) }></textarea>
                                    <div class="inline"><button class="btn small primary" on:click=move |_| save_edit()>"Save"</button><button class="btn small" on:click=move |_| editing.set(None)>"Cancel"</button></div>
                                }.into_any(),
                                _ => view! { <div class="comment-body">{c.body.clone()}</div> }.into_any(),
                            }}
                        </div>
                    }
                }).collect_view().into_any(),
            }}
        </div>
        <div class="comment-new">
            <textarea class="comment-input" placeholder="Add a comment (Ctrl+Enter to post)" prop:value=move || text.get()
                on:input=move |ev| text.set(event_target_value(&ev))
                on:keydown=move |ev: leptos::ev::KeyboardEvent| if ev.key() == "Enter" && (ev.ctrl_key() || ev.meta_key()) { ev.prevent_default(); post() }></textarea>
            <button class="btn primary small" disabled=move || busy.get() || text.with(|t| t.trim().is_empty()) on:click=move |_| post()>"Comment"</button>
        </div>
    }
}
