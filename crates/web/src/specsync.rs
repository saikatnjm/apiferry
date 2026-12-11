//! Re-sync a collection from its OpenAPI / Swagger link: a summary first, then the write.
use crate::util::{ev_fn, rx, When};
use crate::api;
use crate::store::*;
use crate::util::ago;
use apiferry_core::{ItemData, KV};
use leptos::prelude::*;
use leptos::task::spawn_local;

#[component]
pub fn ResyncDialog(id: String) -> impl IntoView {
    let s = store();
    let cid = StoredValue::new(id);
    let url = RwSignal::new(String::new());
    let synced = RwSignal::new(0i64);
    let plan = RwSignal::new(None::<Result<serde_json::Value, String>>);
    let update = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let name = s.collection(&cid.get_value()).map(|c| c.name).unwrap_or_default();
    let check = move || {
        busy.set(true);
        plan.set(None);
        let (id, u) = (cid.get_value(), url.get_untracked());
        spawn_local(async move {
            let r = api::post::<serde_json::Value>(&format!("/collections/{id}/resync/preview"), &serde_json::json!({ "url": u })).await;
            plan.set(Some(r.map_err(|e| e.msg)));
            busy.set(false);
        });
    };
    {
        let id = cid.get_value();
        spawn_local(async move {
            if let Ok(v) = api::get::<serde_json::Value>(&format!("/collections/{id}/spec")).await {
                if let Some(u) = v["url"].as_str() {
                    url.set(u.to_string());
                    synced.set(v["synced_at"].as_i64().unwrap_or(0));
                    check();
                }
            }
        });
    }
    let apply = move |_| {
        busy.set(true);
        let (id, u, up) = (cid.get_value(), url.get_untracked(), update.get_untracked());
        spawn_local(async move {
            match api::post::<serde_json::Value>(&format!("/collections/{id}/resync"), &serde_json::json!({ "url": u, "update_changed": up })).await {
                Ok(v) => {
                    let n = |k: &str| v[k].as_array().map(|a| a.len()).unwrap_or(0);
                    s.modal.set(None);
                    s.toast(format!("Re-synced: {} added, {} updated", n("added"), n("changed")));
                }
                Err(e) => s.error(e.msg),
            }
            busy.set(false);
        });
    };
    let names = |v: &serde_json::Value| -> Vec<String> { v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default() };
    let group = move |title: &'static str, list: Vec<String>, cls: &'static str| {
        (!list.is_empty()).then(|| view! {
            <div class="merge-group"><b>{format!("{title} ({})", list.len())}</b>
                <ul class=cls>{list.into_iter().map(|n| view! { <li>{n}</li> }).collect_view()}</ul></div>
        })
    };
    view! {
        <div class="modal-head"><h3>{format!("Re-sync \"{name}\" from its API spec")}</h3><button class="icon-btn" on:click=ev_fn(leptos::ev::click, move |_| s.modal.set(None))>"×"</button></div>
        <div class="modal-body">
            <form class="field" on:submit=ev_fn(leptos::ev::submit, move |ev| { ev.prevent_default(); check() })>
                <span>"OpenAPI / Swagger link"</span>
                <div class="inline">
                    <input placeholder="https://api.example.com/openapi.json, or its Swagger UI page" prop:value=rx(move || url.get()) on:input=ev_fn(leptos::ev::input, move |ev| url.set(event_target_value(&ev))) />
                    <button class="btn" type="submit" disabled=rx(move || busy.get() || url.with(|u| u.trim().is_empty()))>"Check"</button>
                </div>
            </form>
            {move || (synced.get() > 0).then(|| view! { <p class="muted small">{format!("Last synced {}", ago(synced.get()))}</p> })}
            {move || match plan.get() {
                None => view! { <p class="muted small">{move || if busy.get() { "Reading the spec…" } else { "New endpoints are added; your requests, examples and scripts stay. Requests the spec no longer has are kept." }}</p> }.into_any(),
                Some(Err(e)) => view! { <p class="error">{e}</p> }.into_any(),
                Some(Ok(v)) => {
                    let (added, changed, missing, vars) = (names(&v["added"]), names(&v["changed"]), names(&v["missing"]), names(&v["new_variables"]));
                    let nothing = added.is_empty() && changed.is_empty() && vars.is_empty();
                    let has_changed = !changed.is_empty();
                    view! {
                        {nothing.then(|| view! { <p>"Already in step with the spec."</p> })}
                        {group("New endpoints", added, "merge-added")}
                        {group("Changed in the spec", changed, "")}
                        {has_changed.then(|| view! {
                            <label class="check"><input type="checkbox" prop:checked=rx(move || update.get()) on:change=ev_fn(leptos::ev::change, move |ev| update.set(event_target_checked(&ev))) />
                                " Update the changed requests too (method, URL, params, headers and body; their examples, scripts and docs stay)"</label>
                        })}
                        {group("No longer in the spec (kept)", missing, "muted")}
                        {(!vars.is_empty()).then(|| view! { <p class="small">{format!("New collection variables: {}", vars.join(", "))}</p> })}
                    }.into_any()
                }
            }}
        </div>
        <div class="modal-foot">
            <button class="btn" on:click=ev_fn(leptos::ev::click, move |_| s.modal.set(None))>"Cancel"</button>
            <button class="btn primary" on:click=ev_fn(leptos::ev::click, apply)
                disabled=rx(move || busy.get() || !plan.with(|p| matches!(p, Some(Ok(v)) if ["added", "new_variables"].iter().any(|k| v[*k].as_array().is_some_and(|a| !a.is_empty())) || (update.get() && v["changed"].as_array().is_some_and(|a| !a.is_empty())))))>"Re-sync"</button>
        </div>
    }
}

/// Published API documentation: a link to a collection's documentation page, for anyone (no
/// sign-in). The server makes the page; an environment can fill in {{baseUrl}} and the like.
#[component]
pub fn ShareDialog(id: String) -> impl IntoView {
    let s = store();
    let cid = StoredValue::new(id);
    let token = RwSignal::new(None::<String>);
    let env = RwSignal::new(String::new());
    let loaded = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let origin = api::share_origin();
    let link = move || token.get().map(|t| format!("{}/share/{t}", origin.get()));
    let can = s.can_edit_col(&cid.get_value());
    let name = s.collection(&cid.get_value()).map(|c| c.name).unwrap_or_default();
    {
        let id = cid.get_value();
        spawn_local(async move {
            if let Ok(v) = api::get::<serde_json::Value>(&format!("/collections/{id}/share")).await {
                token.set(v["token"].as_str().map(String::from));
                env.set(v["environment_id"].as_str().unwrap_or("").to_string());
            }
            loaded.set(true);
        });
    }
    // makes the link, or changes the environment of the one there is
    let publish = move |copy: bool| {
        busy.set(true);
        let id = cid.get_value();
        spawn_local(async move {
            match api::post::<serde_json::Value>(&format!("/collections/{id}/share"), &serde_json::json!({ "environment_id": env.get_untracked() })).await {
                Ok(v) => {
                    token.set(v["token"].as_str().map(String::from));
                    if !copy {
                        s.toast("Published with this environment");
                    } else if let Some(l) = link() {
                        if api::copy_text(l).await {
                            s.toast("Link copied");
                        }
                    }
                }
                Err(e) => s.error(e.msg),
            }
            busy.set(false);
        });
    };
    let revoke = move |_| {
        busy.set(true);
        let id = cid.get_value();
        spawn_local(async move {
            match api::del(&format!("/collections/{id}/share")).await {
                Ok(_) => {
                    token.set(None);
                    s.toast("Unpublished: the link no longer works");
                }
                Err(e) => s.error(e.msg),
            }
            busy.set(false);
        });
    };
    view! {
        <div class="modal-head"><h3>{format!("Publish \"{name}\" documentation")}</h3><button class="icon-btn" on:click=ev_fn(leptos::ev::click, move |_| s.modal.set(None))>"×"</button></div>
        <div class="modal-body">
            <p class="muted small">"Anyone with the link sees this collection's API documentation, without signing in: descriptions (Markdown), code samples, example responses, and a download in Postman format. Auth values, secret-looking headers and variable values are hidden. Everything else in the requests (URLs, bodies, examples) is visible. It stays up to date as the collection changes."</p>
            <label class="setting"><span><b>"Environment"</b><br/><span class="muted small">"Its web addresses fill in {{baseUrl}} and the like. Other values are never shown."</span></span>
                <select disabled=!can prop:value=rx(move || env.get()) on:change=ev_fn(leptos::ev::change, move |ev| { env.set(event_target_value(&ev)); if token.with_untracked(|t| t.is_some()) { publish(false) } })>
                    <option value="">"No environment"</option>
                    {move || s.envs.get().into_iter().map(|e| view! { <option value=e.id.clone()>{e.name.clone()}</option> }).collect_view()}
                </select></label>
            {move || match (loaded.get(), link()) {
                (false, _) => view! { <p class="muted">"Loading…"</p> }.into_any(),
                (true, Some(l)) => {
                    let l2 = l.clone();
                    view! {
                        <div class="inline">
                            <input readonly prop:value=l.clone() on:focus=ev_fn(leptos::ev::focus, move |ev| { let _ = event_target::<web_sys::HtmlInputElement>(&ev).select(); }) />
                            <button class="btn" on:click=ev_fn(leptos::ev::click, move |_| { let l = l2.clone(); spawn_local(async move { if api::copy_text(l).await { s.toast("Link copied") } }) })>"Copy"</button>
                            <a class="btn" href=l target="_blank" rel="noopener">"Open"</a>
                        </div>
                    }.into_any()
                }
                (true, None) => view! { <p>"Not published."</p> }.into_any(),
            }}
            {(!can).then(|| view! { <p class="muted small">"Editors of this collection can publish or unpublish it."</p> })}
        </div>
        <div class="modal-foot">
            <When when=rx(move || can && token.with(|t| t.is_some()))>
                <button class="btn danger" disabled=rx(move || busy.get()) on:click=ev_fn(leptos::ev::click, revoke)>"Unpublish"</button>
            </When>
            <span class="spacer"></span>
            <button class="btn" on:click=ev_fn(leptos::ev::click, move |_| s.modal.set(None))>"Close"</button>
            <When when=rx(move || can && token.with(|t| t.is_none()))>
                <button class="btn primary" disabled=rx(move || busy.get()) on:click=ev_fn(leptos::ev::click, move |_| publish(true))>"Publish"</button>
            </When>
        </div>
    }
}

/// A mock server: answers the collection's requests with their saved examples.
#[component]
pub fn MockDialog(id: String) -> impl IntoView {
    let s = store();
    let cid = StoredValue::new(id);
    let token = RwSignal::new(None::<String>);
    let loaded = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let origin = api::share_origin();
    let url = move || token.get().map(|t| format!("{}/mock/{t}", origin.get()));
    let can = s.can_edit_col(&cid.get_value());
    let col = s.collection(&cid.get_value());
    let name = col.as_ref().map(|c| c.name.clone()).unwrap_or_default();
    let env_name = StoredValue::new(name.clone());
    let has_base = col.as_ref().is_some_and(|c| c.variables.iter().any(|v| v.key == "baseUrl"));
    let examples: usize = s.items.with_untracked(|items| {
        items.iter().filter(|i| i.collection_id == cid.get_value()).map(|i| match &i.data { ItemData::Request(r) => r.examples.len(), _ => 0 }).sum()
    });
    {
        let id = cid.get_value();
        spawn_local(async move {
            if let Ok(v) = api::get::<serde_json::Value>(&format!("/collections/{id}/mock")).await {
                token.set(v["token"].as_str().map(String::from));
            }
            loaded.set(true);
        });
    }
    let make = move |_| {
        busy.set(true);
        let id = cid.get_value();
        spawn_local(async move {
            match api::post::<serde_json::Value>(&format!("/collections/{id}/mock"), &serde_json::json!({})).await {
                Ok(v) => token.set(v["token"].as_str().map(String::from)),
                Err(e) => s.error(e.msg),
            }
            busy.set(false);
        });
    };
    let remove = move |_| {
        busy.set(true);
        let id = cid.get_value();
        spawn_local(async move {
            match api::del(&format!("/collections/{id}/mock")).await {
                Ok(_) => {
                    token.set(None);
                    s.toast("Mock server deleted");
                }
                Err(e) => s.error(e.msg),
            }
            busy.set(false);
        });
    };
    view! {
        <div class="modal-head"><h3>{format!("Mock \"{name}\"")}</h3><button class="icon-btn" on:click=ev_fn(leptos::ev::click, move |_| s.modal.set(None))>"×"</button></div>
        <div class="modal-body">
            <p class="muted small">"A mock server answers each request of this collection with its saved example (method and path must match; :id and {{variables}} in the path match anything). Send the x-mock-response-name or x-mock-response-code header to pick an example. Anyone who can reach this server can call the mock, without signing in."</p>
            {(examples == 0).then(|| view! { <p class="warn-text small">"This collection has no saved examples yet. Send a request and click Save as example."</p> })}
            {move || match (loaded.get(), url()) {
                (false, _) => view! { <p class="muted">"Loading…"</p> }.into_any(),
                (true, Some(u)) => {
                    let (u2, u3) = (u.clone(), u.clone());
                    view! {
                        <div class="inline">
                            <input readonly prop:value=u.clone() on:focus=ev_fn(leptos::ev::focus, move |ev| { let _ = event_target::<web_sys::HtmlInputElement>(&ev).select(); }) />
                            <button class="btn" on:click=ev_fn(leptos::ev::click, move |_| { let l = u2.clone(); spawn_local(async move { if api::copy_text(l).await { s.toast("Mock URL copied") } }) })>"Copy"</button>
                        </div>
                        <p class="small">"To call it from your requests, set " <code>"baseUrl"</code> " to the mock URL in an environment"
                            {if has_base { "." } else { " and use {{baseUrl}} at the start of the request URLs." }}</p>
                        <When when=rx(move || can)>
                            {
                                let u = u3.clone();
                                view! { <button class="btn small" on:click=ev_fn(leptos::ev::click, move |_| {
                                    s.create_env_with(format!("{} (mock)", env_name.get_value()), vec![KV { key: "baseUrl".into(), value: u.clone(), enabled: true, ..Default::default() }]);
                                })>"Create an environment with baseUrl = mock URL"</button> }
                            }
                        </When>
                    }.into_any()
                }
                (true, None) => view! { <p>"No mock server yet."</p> }.into_any(),
            }}
        </div>
        <div class="modal-foot">
            <When when=rx(move || can && token.with(|t| t.is_some()))>
                <button class="btn danger" disabled=rx(move || busy.get()) on:click=ev_fn(leptos::ev::click, remove)>"Delete mock server"</button>
            </When>
            <span class="spacer"></span>
            <button class="btn" on:click=ev_fn(leptos::ev::click, move |_| s.modal.set(None))>"Close"</button>
            <When when=rx(move || can && token.with(|t| t.is_none()))>
                <button class="btn primary" disabled=rx(move || busy.get()) on:click=ev_fn(leptos::ev::click, make)>"Create mock server"</button>
            </When>
        </div>
    }
}
