//! Workspace tools: Packages (shared script code for pm.require) and Monitors (a collection
//! run by the server on a schedule). Each loads its data only when its dialog opens.
use crate::api;
use crate::editors::CodeArea;
use crate::modals::ModalHead;
use crate::store::*;
use crate::util::{ago, ev_fn, rx, When};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};

/// Workspace menu → Packages: name + code; `pm.require("name")` in any script of the workspace.
#[component]
pub fn Packages() -> impl IntoView {
    let s = store();
    let wid = s.workspace_id.get_untracked().unwrap_or_default();
    let can = s.role().can_edit();
    let list = RwSignal::new(Vec::<Value>::new());
    let name = RwSignal::new(String::new());
    let code = RwSignal::new(String::new());
    let w = wid.clone();
    let load = move || {
        let w = w.clone();
        spawn_local(async move {
            match api::get::<Vec<Value>>(&format!("/workspaces/{w}/packages")).await {
                Ok(v) => list.set(v),
                Err(e) => s.error(e.msg),
            }
        })
    };
    load();
    let w2 = wid.clone();
    let save = move |del: bool| {
        let (w, n) = (w2.clone(), name.get_untracked().trim().to_string());
        if n.is_empty() {
            return s.error("Name the package first");
        }
        let body = json!({ "code": code.get_untracked() });
        let load = load.clone();
        spawn_local(async move {
            let path = format!("/workspaces/{w}/packages/{n}");
            let r = if del { api::del(&path).await } else { api::put::<Value>(&path, &body).await };
            match r {
                Ok(_) => {
                    crate::scripts::packages_changed();
                    s.toast(if del { "Package deleted" } else { "Package saved" });
                    if del {
                        name.set(String::new());
                        code.set(String::new());
                    }
                    load();
                }
                Err(e) => s.error(e.msg),
            }
        });
    };
    let save2 = save.clone();
    view! {
        <ModalHead title="Packages".into() />
        <div class="modal-body">
            <p class="muted small">"Script code the whole workspace reuses. A package sets "<code>"module.exports"</code>"; any pre-request or test script loads it with "<code>"pm.require(\"name\")"</code>"."</p>
            <div class="pkg-list">
                {move || list.get().into_iter().map(|p| {
                    let n = p["name"].as_str().unwrap_or("").to_string();
                    let c = p["code"].as_str().unwrap_or("").to_string();
                    let label = n.clone();
                    let by = format!("{}, {}", p["updated_by"].as_str().unwrap_or(""), ago(p["updated_at"].as_i64().unwrap_or(0)));
                    view! {
                        <button class="chip" class:active=rx({ let n = n.clone(); move || name.get() == n }) title=by
                            on:click=ev_fn(leptos::ev::click, move |_| { name.set(n.clone()); code.set(c.clone()) })>{label}</button>
                    }
                }).collect_view()}
                <button class="chip" on:click=ev_fn(leptos::ev::click, move |_| { name.set(String::new()); code.set("module.exports = {\n  \n};\n".into()) })>"+ New"</button>
            </div>
            <label class="field"><span>"Name"</span>
                <input placeholder="utils" spellcheck="false" disabled=!can prop:value=rx(move || name.get()) on:input=ev_fn(leptos::ev::input, move |ev| name.set(event_target_value(&ev))) /></label>
            <div class="pkg-code"><CodeArea value=Signal::derive(move || code.get()) on_change=Callback::new(move |t| code.set(t)) placeholder="module.exports = { ... };" readonly=!can /></div>
            <When when=rx(move || can)>
                <p class="inline">
                    <button class="btn primary" on:click=ev_fn(leptos::ev::click, { let save = save.clone(); move |_| save(false) })>"Save package"</button>
                    <button class="btn danger" disabled=rx(move || !list.with(|l| l.iter().any(|p| p["name"] == name.get().as_str()))) on:click=ev_fn(leptos::ev::click, { let save = save2.clone(); move |_| save(true) })>"Delete"</button>
                </p>
            </When>
        </div>
    }
}

const EVERY: [(i64, &str); 6] = [(5, "Every 5 minutes"), (15, "Every 15 minutes"), (30, "Every 30 minutes"), (60, "Every hour"), (360, "Every 6 hours"), (1440, "Every day")];

/// Collection menu → Monitor: the server runs the collection on a schedule.
#[component]
pub fn Monitor(id: String) -> impl IntoView {
    let s = store();
    let can = s.can_edit_col(&id);
    let m = RwSignal::new(None::<Value>);
    let every = RwSignal::new(60i64);
    let env = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let path = format!("/collections/{id}/monitor");
    let show = move |v: Value| {
        if !v.is_null() {
            every.set(v["every_min"].as_i64().unwrap_or(60));
            env.set(v["environment_id"].as_str().unwrap_or("").to_string());
        }
        m.set(Some(v));
    };
    {
        let p = path.clone();
        spawn_local(async move {
            match api::get::<Value>(&p).await {
                Ok(v) => show(v),
                Err(e) => s.error(e.msg),
            }
        });
    }
    let call = move |p: String, method: &'static str, enabled: bool| {
        busy.set(true);
        let body = json!({ "every_min": every.get_untracked(), "environment_id": env.get_untracked(), "enabled": enabled });
        spawn_local(async move {
            let r = match method {
                "put" => api::put::<Value>(&p, &body).await,
                "delete" => api::del(&p).await.map(|_| Value::Null),
                _ => api::post::<Value>(&p, &json!({})).await,
            };
            match r {
                Ok(v) => show(v),
                Err(e) => s.error(e.msg),
            }
            busy.set(false);
        });
    };
    let (p1, p4) = (StoredValue::new(path.clone()), StoredValue::new(format!("{path}/run")));
    let on = move || m.with(|m| m.as_ref().is_some_and(|m| m["enabled"].as_bool() == Some(true)));
    view! {
        <ModalHead title="Monitor".into() />
        <div class="modal-body">
            <p class="muted small">"The server runs this collection on a schedule with the environment you choose, and keeps the last result: catch a broken API before your users do. Scripts run when the server has Node.js."</p>
            <label class="setting"><span><b>"Run"</b></span>
                <select disabled=!can prop:value=rx(move || every.get().to_string()) on:change=ev_fn(leptos::ev::change, move |ev| every.set(event_target_value(&ev).parse().unwrap_or(60)))>
                    {EVERY.iter().map(|(n, l)| view! { <option value=n.to_string()>{*l}</option> }).collect_view()}
                </select></label>
            <label class="setting"><span><b>"Environment"</b></span>
                <select disabled=!can prop:value=rx(move || env.get()) on:change=ev_fn(leptos::ev::change, move |ev| env.set(event_target_value(&ev)))>
                    <option value="">"No environment"</option>
                    {move || s.envs.get().into_iter().map(|e| view! { <option value=e.id.clone()>{e.name.clone()}</option> }).collect_view()}
                </select></label>
            <When when=rx(move || can)>
                <p class="inline">
                    <button class="btn primary" disabled=rx(move || busy.get()) on:click=ev_fn(leptos::ev::click, move |_| call(p1.get_value(), "put", true))>{move || if on() { "Save" } else { "Start monitoring" }}</button>
                    <When when=rx(move || m.with(|m| m.as_ref().is_some_and(|m| !m.is_null())))>
                        <button class="btn" disabled=rx(move || busy.get()) on:click=ev_fn(leptos::ev::click, move |_| call(p4.get_value(), "post", true))>{move || if busy.get() { "Running…" } else { "Run now" }}</button>
                        <button class="btn" on:click=ev_fn(leptos::ev::click, move |_| call(p1.get_value(), "put", !on()))>{move || if on() { "Pause" } else { "Resume" }}</button>
                        <button class="btn danger" on:click=ev_fn(leptos::ev::click, move |_| call(p1.get_value(), "delete", false))>"Delete"</button>
                    </When>
                </p>
            </When>
            {move || m.get().filter(|m| !m.is_null()).map(|m| {
                let at = m["last_run"].as_i64().unwrap_or(0);
                let label = if at == 0 { "Not run yet".to_string() } else { format!("Last run {}: {}", ago(at), if m["last_ok"].as_bool() == Some(true) { "passed" } else { "failed" }) };
                view! {
                    <div class="sub-label">{label}</div>
                    <pre class="ws-full monitor-log">{m["report"]["text"].as_str().unwrap_or("").to_string()}</pre>
                }
            })}
        </div>
    }
}
