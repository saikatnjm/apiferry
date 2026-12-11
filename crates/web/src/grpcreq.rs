//! gRPC requests, as in Postman: a server URL, a method picker, Invoke, a JSON message, metadata
//! and the service definition (.proto text, or the server's reflection). The server makes the
//! call (/api/grpc/call), so no protobuf code is added to this bundle.
use crate::editors::*;
use crate::store::*;
use crate::util::*;
use apiferry_core::*;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::HashMap;

pub const METHOD: &str = "GRPC";

thread_local! {
    /// The last answer of each tab, kept while the tab is open.
    static ANSWERS: RefCell<HashMap<u64, Value>> = RefCell::new(HashMap::new());
    /// Methods of a service definition (by URL and .proto text).
    static METHODS: RefCell<HashMap<String, Vec<Value>>> = RefCell::new(HashMap::new());
}

fn message_text(d: &RequestData) -> String {
    match &d.body {
        Body::Raw { text, .. } => text.clone(),
        _ => String::new(),
    }
}

/// What the server needs for a call, {{variables}} filled in.
fn call_body(tab: &Tab) -> Result<Value, String> {
    let s = store();
    let vars = s.vars_for(tab);
    let d = tab.draft.get_untracked();
    let text = vars.apply(&message_text(&d));
    let message: Value = if text.trim().is_empty() { json!({}) } else { serde_json::from_str(&text).map_err(|e| format!("The message is not valid JSON: {e}"))? };
    let metadata: Vec<(String, String)> = d.headers.iter().filter(|h| h.enabled && !h.key.trim().is_empty()).map(|h| (vars.apply(&h.key), vars.apply(&h.value))).collect();
    let insecure = d.settings.ssl_verify.map(|v| !v).unwrap_or(s.settings.with_untracked(|x| x.insecure));
    Ok(json!({
        "url": vars.apply(d.url.trim()), "method": d.settings.grpc_method, "protos": [d.settings.grpc_proto],
        "metadata": metadata, "message": message, "insecure": insecure, "timeout_ms": d.settings.timeout_ms.unwrap_or(0),
    }))
}

pub fn invoke(tab: Tab, shown: RwSignal<Option<Value>>) {
    let s = store();
    if tab.sending.get_untracked() {
        return;
    }
    let body = match call_body(&tab) {
        Ok(b) => b,
        Err(e) => return s.error(&e),
    };
    if body["method"].as_str().unwrap_or("").is_empty() {
        return s.error("Choose a method first");
    }
    tab.sending.set(true);
    spawn_local(async move {
        let v = match crate::api::post::<Value>("/grpc/call", &body).await {
            Ok(v) => v,
            Err(e) => json!({ "error": e.msg }),
        };
        ANSWERS.with(|a| a.borrow_mut().insert(tab.key, v.clone()));
        shown.set(Some(v));
        tab.sending.set(false);
    });
}

/// Ctrl+Enter: invoke (the shortcut finds the tab's answer slot itself).
pub fn primary(tab: Tab) {
    SLOTS.with(|m| {
        if let Some(sig) = m.borrow().get(&tab.key) {
            invoke(tab, *sig)
        }
    });
}

thread_local! {
    static SLOTS: RefCell<HashMap<u64, RwSignal<Option<Value>>>> = RefCell::new(HashMap::new());
}

fn load_methods(tab: Tab, methods: RwSignal<Vec<Value>>, busy: RwSignal<bool>, quiet: bool) {
    let s = store();
    let Ok(body) = call_body(&tab).or_else(|_| {
        // a half-typed message shouldn't stop loading the methods
        let d = tab.draft.get_untracked();
        Ok::<_, String>(json!({ "url": s.vars_for(&tab).apply(d.url.trim()), "protos": [d.settings.grpc_proto], "metadata": [] }))
    }) else { return };
    if body["url"].as_str().unwrap_or("").is_empty() && tab.draft.with_untracked(|d| d.settings.grpc_proto.trim().is_empty()) {
        if !quiet {
            s.error("Enter the server URL (for reflection) or add a .proto file under Service definition");
        }
        return;
    }
    let key = format!("{}\n{}", body["url"], body["protos"]);
    if let Some(m) = METHODS.with(|c| c.borrow().get(&key).cloned()) {
        return methods.set(m);
    }
    busy.set(true);
    spawn_local(async move {
        match crate::api::post::<Value>("/grpc/methods", &body).await {
            Ok(v) if v.get("error").is_some() => {
                if !quiet {
                    s.error(v["error"].as_str().unwrap_or("Could not read the service"))
                }
            }
            Ok(v) => {
                let list = v["methods"].as_array().cloned().unwrap_or_default();
                METHODS.with(|c| c.borrow_mut().insert(key, list.clone()));
                methods.set(list);
            }
            Err(e) => s.error(e.msg),
        }
        busy.set(false);
    });
}

#[component]
pub fn GrpcView(tab: Tab) -> impl IntoView {
    let s = store();
    let draft = tab.draft;
    let editable = Memo::new(move |_| s.can_edit_item(tab.item_id.get().as_deref()));
    let readonly = move || !editable.get();
    let section = RwSignal::new("message");
    let answer = RwSignal::new(ANSWERS.with(|a| a.borrow().get(&tab.key).cloned()));
    SLOTS.with(|m| m.borrow_mut().insert(tab.key, answer));
    let methods = RwSignal::new(Vec::<Value>::new());
    let busy = RwSignal::new(false);
    let set_msg = Callback::new(move |t: String| draft.update(|d| d.body = Body::Raw { text: t, lang: "json".into() }));
    let pick = move |name: String| {
        let example = methods.with_untracked(|m| m.iter().find(|x| x["name"] == name.as_str()).map(|x| x["example"].clone()));
        draft.update(|d| {
            d.settings.grpc_method = name;
            // a fresh message from the method's example, unless one was written
            if let Some(ex) = example {
                if matches!(message_text(d).trim(), "" | "{}") {
                    d.body = Body::Raw { text: serde_json::to_string_pretty(&ex).unwrap_or_default(), lang: "json".into() };
                }
            }
        });
    };
    let use_example = move |_| {
        let name = draft.with_untracked(|d| d.settings.grpc_method.clone());
        if let Some(ex) = methods.with_untracked(|m| m.iter().find(|x| x["name"] == name.as_str()).map(|x| x["example"].clone())) {
            draft.update(|d| d.body = Body::Raw { text: serde_json::to_string_pretty(&ex).unwrap_or_default(), lang: "json".into() });
        }
    };
    let kind_of = move || {
        let name = draft.with(|d| d.settings.grpc_method.clone());
        methods.with(|m| m.iter().find(|x| x["name"] == name.as_str()).map(|x| match (x["client_streaming"].as_bool() == Some(true), x["server_streaming"].as_bool() == Some(true)) {
            (false, false) => "Unary",
            (false, true) => "Server streaming",
            (true, false) => "Client streaming: the message is a JSON array of messages",
            (true, true) => "Bidirectional streaming: the message is a JSON array of messages",
        }))
    };
    let kv = |rows: &Value| -> Vec<(String, String)> { rows.as_array().into_iter().flatten().filter_map(|r| Some((r[0].as_str()?.to_string(), r[1].as_str()?.to_string()))).collect() };
    view! {
        <div class="request grpc-request">
            <crate::wsreq::ReqHead tab=tab />
            <div class="url-bar">
                <span class="method m-other ws-badge" title="gRPC request">"gRPC"</span>
                <input class="url ws-url" spellcheck="false" placeholder="Enter server URL (localhost:50051, or grpcs://host for TLS)"
                    prop:value=rx(move || draft.with(|d| d.url.clone())) on:input=ev_fn(leptos::ev::input, move |ev| { let v = event_target_value(&ev); draft.update(|d| d.url = v) }) />
                <select class="grpc-method" title="Method"
                    on:focus=ev_fn(leptos::ev::focus, move |_| if methods.with_untracked(|m| m.is_empty()) { load_methods(tab, methods, busy, true) })
                    on:change=ev_fn(leptos::ev::change, move |ev| pick(event_target_value(&ev)))
                    prop:value=rx(move || draft.with(|d| d.settings.grpc_method.clone()))>
                    <option value="">{move || if busy.get() { "Loading methods…" } else { "Select a method" }}</option>
                    {move || {
                        let cur = draft.with(|d| d.settings.grpc_method.clone());
                        let mut names: Vec<String> = methods.with(|m| m.iter().filter_map(|x| x["name"].as_str().map(str::to_string)).collect());
                        if !cur.is_empty() && !names.contains(&cur) { names.insert(0, cur) }
                        names.into_iter().map(|n| view! { <option value=n.clone()>{n.clone()}</option> }).collect_view()
                    }}
                </select>
                <button class="btn icon-btn" title="Load the methods again" on:click=ev_fn(leptos::ev::click, move |_| {
                    let d = tab.draft.get_untracked();
                    let key = format!("{}\n{}", json!(s.vars_for(&tab).apply(d.url.trim())), json!([d.settings.grpc_proto]));
                    METHODS.with(|c| c.borrow_mut().remove(&key));
                    load_methods(tab, methods, busy, false)
                })>"↻"</button>
                <button class="btn send" disabled=rx(move || tab.sending.get()) on:click=ev_fn(leptos::ev::click, move |_| invoke(tab, answer))>
                    {move || if tab.sending.get() { "Invoking…" } else { "Invoke" }}
                </button>
            </div>
            <div class="subtabs">
                {[("message", "Message"), ("metadata", "Metadata"), ("definition", "Service definition"), ("settings", "Settings")].into_iter().map(|(id, label)| view! {
                    <button class="subtab" class:active=rx(move || section.get() == id) on:click=ev_fn(leptos::ev::click, move |_| section.set(id))>{label}
                        {move || { let n = if id == "metadata" { draft.with(|d| d.headers.iter().filter(|p| p.enabled && !p.key.is_empty()).count()) } else { 0 }; (n > 0).then(|| view! { <sup class="count">{n}</sup> }) }}
                    </button>
                }).collect_view()}
            </div>
            <div class="section ws-section">
                {move || match section.get() {
                    "metadata" => view! {
                        <KvTable rows=Signal::derive(move || draft.with(|d| d.headers.clone())) on_change=Callback::new(move |h| draft.update(|d| d.headers = h)) readonly=readonly() />
                        <p class="muted small">"Sent with the call, like headers (authorization, x-api-key...)."</p>
                    }.into_any(),
                    "definition" => view! {
                        <div class="ws-settings">
                            <CodeArea value=Signal::derive(move || draft.with(|d| d.settings.grpc_proto.clone()))
                                on_change=Callback::new(move |t: String| { draft.update(|d| d.settings.grpc_proto = t); methods.set(vec![]) })
                                placeholder="Paste the service's .proto file(s) here. Leave empty to ask the server (server reflection)." readonly=readonly() />
                            <p class="muted small">"Imports of google/protobuf types work without pasting them; for your own imports, paste those files below this one."</p>
                        </div>
                    }.into_any(),
                    "settings" => view! {
                        <div class="ws-settings">
                            <label class="setting"><span><b>"Check TLS certificates"</b><br /><span class="muted small">"For grpcs:// servers. Off for self-signed certificates."</span></span>
                                <input type="checkbox" disabled=readonly() prop:checked=rx(move || draft.with(|d| d.settings.ssl_verify.unwrap_or(!s.settings.with(|x| x.insecure))))
                                    on:change=ev_fn(leptos::ev::change, move |ev| { let v = event_target_checked(&ev); draft.update(|d| d.settings.ssl_verify = Some(v)) }) /></label>
                            <label class="setting"><span><b>"Deadline (ms)"</b><br /><span class="muted small">"How long to wait. 0: 30 seconds."</span></span>
                                <input class="num" type="number" min="0" disabled=readonly() prop:value=rx(move || draft.with(|d| d.settings.timeout_ms.unwrap_or(0).to_string()))
                                    on:input=ev_fn(leptos::ev::input, move |ev| { let v = event_target_value(&ev).parse().unwrap_or(0); draft.update(|d| d.settings.timeout_ms = (v > 0).then_some(v)) }) /></label>
                        </div>
                    }.into_any(),
                    _ => view! {
                        <div class="ws-compose">
                            <CodeArea value=Signal::derive(move || draft.with(message_text)) on_change=set_msg placeholder="{ } Message as JSON" readonly=readonly() />
                            <div class="ws-compose-bar">
                                <span class="muted small">{move || kind_of().unwrap_or("")}</span>
                                <span class="spacer"></span>
                                <button class="btn small" disabled=rx(move || kind_of().is_none()) on:click=ev_fn(leptos::ev::click, use_example)>"Use example message"</button>
                            </div>
                        </div>
                    }.into_any(),
                }}
            </div>
            <div class="ws-log grpc-answer">
                <div class="ws-log-head">
                    <b>"Response"</b>
                    {move || answer.with(|a| a.as_ref().map(|a| {
                        if let Some(e) = a.get("error") {
                            view! { <span class="status bad">{e.as_str().unwrap_or("").to_string()}</span> }.into_any()
                        } else {
                            let ok = a["status"].as_i64() == Some(0);
                            view! {
                                <span class=if ok { "status ok" } else { "status bad" }>{format!("{} {}", a["status"], a["status_name"].as_str().unwrap_or(""))}</span>
                                <span class="muted small">{format!("{} ms", a["time"])}</span>
                                {(!a["message"].as_str().unwrap_or("").is_empty()).then(|| view! { <span class="small">{a["message"].as_str().unwrap_or("").to_string()}</span> })}
                            }.into_any()
                        }
                    }))}
                </div>
                {move || match answer.get() {
                    None => view! { <p class="muted center">"Choose a method and Invoke. The answer appears here."</p> }.into_any(),
                    Some(a) if a.get("error").is_some() => view! { <p class="muted center">"No answer."</p> }.into_any(),
                    Some(a) => {
                        let msgs = a["messages"].as_array().cloned().unwrap_or_default();
                        let many = msgs.len() > 1 || a["streaming"].as_bool() == Some(true);
                        let text = msgs.iter().enumerate().map(|(i, m)| format!("{}{}", if many { format!("// message {}\n", i + 1) } else { String::new() }, serde_json::to_string_pretty(m).unwrap_or_default())).collect::<Vec<_>>().join("\n\n");
                        let meta = [("Metadata", "headers"), ("Trailers", "trailers")].iter().map(|(t, k)| format!("{t}\n{}", kv(&a[*k]).iter().map(|(k, v)| format!("  {k}: {v}")).collect::<Vec<_>>().join("\n"))).collect::<Vec<_>>().join("\n\n");
                        view! {
                            <div class="grpc-msgs">
                                <pre class="ws-full">{if msgs.is_empty() { "No messages.".to_string() } else { text }}</pre>
                                <details><summary class="small">"Metadata and trailers"</summary><pre class="ws-full">{meta}</pre></details>
                            </div>
                        }.into_any()
                    }
                }}
            </div>
        </div>
    }
}
