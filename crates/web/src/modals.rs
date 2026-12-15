//! Dialogs: New, Import, Rename, Confirm, Save As, teams and workspaces, Users (admin), Account, Settings.
use crate::util::{each, ev_fn, rx, When};
use crate::icons::icon;
use crate::api;
use crate::editors::KvTable;
use crate::store::*;
use apiferry_core::*;
use leptos::prelude::*;
use leptos::task::spawn_local;
use wasm_bindgen::JsCast;

#[component]
pub fn Modals() -> impl IntoView {
    let s = store();
    view! {
        {move || s.modal.get().map(|m| {
            let wide = matches!(m, Modal::Team { .. } | Modal::Workspace { .. } | Modal::Users | Modal::Audit | Modal::Import | Modal::SaveAs { .. } | Modal::Settings);
            // dialogs that are about typing a name: cursor in the field, text selected (like Postman)
            let focus_first = matches!(m, Modal::NewTeam | Modal::NewWorkspace { .. } | Modal::Rename { .. } | Modal::SaveAs { .. });
            let el = NodeRef::<leptos::html::Div>::new();
            Effect::new(move |_| {
                if let (true, Some(d)) = (focus_first, el.get()) {
                    if let Ok(Some(i)) = d.query_selector("input:not([type]), input[type=text]") {
                        if let Ok(i) = i.dyn_into::<web_sys::HtmlInputElement>() {
                            let _ = i.focus();
                            i.select();
                        }
                    }
                }
            });
            view! {
                <div class="modal-backdrop" on:mousedown=ev_fn(leptos::ev::mousedown, move |ev| {
                    // close when clicking the backdrop itself
                    if ev.target() == ev.current_target() { close() }
                })>
                    <div class="modal" class:wide=wide node_ref=el>
                        {match m {
                            Modal::NewMenu => view! { <NewMenu /> }.into_any(),
                            Modal::Import => view! { <ImportDialog /> }.into_any(),
                            Modal::Rename { kind, id, name } => view! { <RenameDialog kind=kind id=id name=name /> }.into_any(),
                            Modal::Confirm { title, body, action } => view! { <ConfirmDialog title=title body=body action=action /> }.into_any(),
                            Modal::SaveAs { tab } => view! { <SaveAsDialog tab=tab /> }.into_any(),
                            Modal::Team { id } => view! { <TeamDialog id=id /> }.into_any(),
                            Modal::NewTeam => view! { <NewTeamDialog /> }.into_any(),
                            Modal::NewWorkspace { team } => view! { <NewWorkspaceDialog team=team /> }.into_any(),
                            Modal::Workspace { id } => view! { <WorkspaceDialog id=id /> }.into_any(),
                            Modal::Users => view! { <UsersDialog /> }.into_any(),
                            Modal::Audit => view! { <crate::collab::AuditDialog /> }.into_any(),
                            Modal::CollectionRoles { id } => view! { <crate::collab::CollectionRolesDialog id=id /> }.into_any(),
                            Modal::Fork { id } => view! { <crate::collab::ForkDialog id=id /> }.into_any(),
                            Modal::Resync { id } => view! { <crate::specsync::ResyncDialog id=id /> }.into_any(),
                            Modal::Share { id } => view! { <crate::specsync::ShareDialog id=id /> }.into_any(),
                            Modal::Mock { id } => view! { <crate::specsync::MockDialog id=id /> }.into_any(),
                            Modal::Merge { id, pull } => view! { <crate::collab::MergeDialog id=id pull=pull /> }.into_any(),
                            Modal::Settings => view! { <SettingsDialog /> }.into_any(),
                            Modal::Shortcuts => view! { <ShortcutsDialog /> }.into_any(),
                            Modal::Code { tab } => view! { <CodeDialog tab=tab /> }.into_any(),
                            Modal::Cookies => view! { <CookiesDialog /> }.into_any(),
                            Modal::Globals => view! { <GlobalsDialog vault=false /> }.into_any(),
                            Modal::Vault => view! { <GlobalsDialog vault=true /> }.into_any(),
                            Modal::Packages => view! { <crate::tools::Packages /> }.into_any(),
                            Modal::Monitor { id } => view! { <crate::tools::Monitor id=id /> }.into_any(),
                            Modal::Version { id } => view! { <crate::collab::VersionDialog id=id /> }.into_any(),
                            Modal::Account => view! { <AccountDialog /> }.into_any(),
                        }}
                    </div>
                </div>
            }
        })}
    }
}

/// Close the dialog. The one exception: "choose your own password" stays until it is done.
fn close() {
    let s = store();
    if !s.must_change() {
        s.modal.set(None);
    }
}

/// A password the server made for a new account: shown once, for the admin to pass on.
#[component]
fn TempPassword(email: String, password: String, #[prop(optional)] team: Option<String>) -> impl IntoView {
    let pw = password.clone();
    let share = api::share_origin();
    let msg = {
        let (em, p) = (email.clone(), password.clone());
        move || apiferry_core::welcome::message(team.as_deref(), &share.get_untracked(), apiferry_core::welcome::Access::Account { email: &em, password: &p })
    };
    view! {
        <div class="secret-box">
            <p><b>{format!("Account created for {email}.")}</b>" Pass on this temporary password yourself; it is shown only now. They choose their own at first sign-in."</p>
            <div class="inline invite-link">
                <input readonly class="wide code-font" prop:value=password on:focus=ev_fn(leptos::ev::focus, move |ev| { let i: web_sys::HtmlInputElement = event_target(&ev); i.select() }) />
                <button type="button" class="btn" on:click=ev_fn(leptos::ev::click, move |_| { let p = pw.clone(); spawn_local(async move { if api::copy_text(p).await { store().toast("Copied") } }) })>"Copy"</button>
                <button type="button" class="btn" title="Where to download Apiferry, the server address and how to sign in, ready to paste in chat" on:click=ev_fn(leptos::ev::click, move |_| { let m = msg(); spawn_local(async move { if api::copy_text(m).await { store().toast("Message copied") } }) })>"Copy message for them"</button>
            </div>
        </div>
    }
}

/// A reset code for an admin to pass on: (name, email, code, minutes).
#[component]
fn ResetCode(name: String, email: String, code: String, minutes: i64, done: Callback<()>) -> impl IntoView {
    let c = code.clone();
    view! {
        <div class="secret-box">
            <p><b>{format!("Reset code for {name} ({email})")}</b></p>
            <p class="code-font" style="font-size:28px;margin:6px 0 10px">{code}</p>
            <p>{format!("Tell them this code in person or in your team chat. On the sign-in screen they click \"Forgot password?\", then \"I have a code\". It works once, for {minutes} minutes.")}</p>
            <div class="inline">
                <button type="button" class="btn" on:click=ev_fn(leptos::ev::click, move |_| { let c = c.clone(); spawn_local(async move { if api::copy_text(c).await { store().toast("Copied") } }) })>"Copy code"</button>
                <button type="button" class="btn primary" on:click=ev_fn(leptos::ev::click, move |_| done.run(()))>"Done"</button>
            </div>
        </div>
    }
}

#[component]
pub(crate) fn ModalHead(title: String) -> impl IntoView {
    view! {
        <div class="modal-head">
            <h3>{title}</h3>
            <button class="icon-btn" on:click=ev_fn(leptos::ev::click, move |_| close())>"×"</button>
        </div>
    }
}

#[component]
fn NewMenu() -> impl IntoView {
    let s = store();
    let tile = move |ico: &'static str, title: &'static str, desc: &'static str, f: Callback<()>| {
        view! {
            <button class="tile" on:click=ev_fn(leptos::ev::click, move |_| { close(); f.run(()) })>
                <span class="tile-ico">{icon(ico)}</span>
                <span><b>{title}</b><br /><span class="muted small">{desc}</span></span>
            </button>
        }
    };
    view! {
        <ModalHead title="Create New".into() />
        <div class="modal-body new-grid">
            {tile("http", "HTTP Request", "Create a basic HTTP request", Callback::new(move |_| s.new_request_tab(RequestData::default(), "Untitled Request")))}
            {tile("ws", "WebSocket", "Connect, send and receive messages", Callback::new(move |_| s.new_request_tab(RequestData { method: crate::wsreq::METHOD.into(), body: Body::Raw { text: String::new(), lang: "text".into() }, ..RequestData::default() }, "Untitled WebSocket")))}
            {tile("mqtt", "MQTT", "Publish and subscribe to a broker's topics", Callback::new(move |_| s.new_request_tab(RequestData { method: crate::wsreq::MQTT.into(), body: Body::Raw { text: String::new(), lang: "text".into() }, ..RequestData::default() }, "Untitled MQTT")))}
            {tile("grpc", "gRPC", "Call a gRPC service's methods", Callback::new(move |_| s.new_request_tab(RequestData { method: crate::grpcreq::METHOD.into(), body: Body::Raw { text: "{}".into(), lang: "json".into() }, ..RequestData::default() }, "Untitled gRPC")))}
            {tile("ws", "Socket.IO", "Emit and listen to Socket.IO events", Callback::new(move |_| s.new_request_tab(RequestData { method: crate::wsreq::SIO.into(), body: Body::Raw { text: String::new(), lang: "text".into() }, ..RequestData::default() }, "Untitled Socket.IO")))}
            {tile("collection", "Collection", "Save your requests in a collection", Callback::new(move |_| s.create_collection("New Collection")))}
            {tile("env", "Environment", "Save values you use often in variables", Callback::new(move |_| s.create_env()))}
            {tile("import", "Import", "Postman, Insomnia, Hoppscotch, OpenAPI", Callback::new(move |_| s.modal.set(Some(Modal::Import))))}
        </div>
    }
}

#[component]
fn ImportDialog() -> impl IntoView {
    let s = store();
    let text = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let results = RwSignal::new(Vec::<(String, bool)>::new());
    let over = RwSignal::new(false);

    // (label, text, is_link): a link is fetched by the server (spec URL or Swagger UI page).
    let run = move |texts: Vec<(String, String, bool)>| {
        let Some(tid) = s.workspace_id.get_untracked() else { return };
        busy.set(true);
        spawn_local(async move {
            let mut out = vec![];
            for (name, t, link) in texts {
                let res = if link {
                    api::post::<serde_json::Value>(&format!("/workspaces/{tid}/import-url"), &serde_json::json!({ "url": t.trim() })).await
                } else {
                    api::post::<serde_json::Value>(&format!("/workspaces/{tid}/import"), &serde_json::json!({ "text": t })).await
                };
                match res {
                    Ok(v) => {
                        let fmt = v.get("format").and_then(|f| f.as_str()).unwrap_or("").to_string();
                        for src in v.get("sources").and_then(|i| i.as_array()).cloned().unwrap_or_default() {
                            out.push((format!("↳ from {}", src.as_str().unwrap_or("")), true));
                        }
                        for w in v.get("warnings").and_then(|i| i.as_array()).cloned().unwrap_or_default() {
                            out.push((format!("⚠ {}", w.as_str().unwrap_or("")), false));
                        }
                        for i in v.get("imported").and_then(|i| i.as_array()).cloned().unwrap_or_default() {
                            let kind = i.get("kind").and_then(|k| k.as_str()).unwrap_or("");
                            let n = i.get("name").and_then(|k| k.as_str()).unwrap_or("");
                            let extra = i.get("requests").and_then(|r| r.as_u64()).map(|r| format!(", {r} requests")).unwrap_or_default();
                            out.push((format!("✓ {fmt}: {kind} \"{n}\"{extra}"), true));
                        }
                    }
                    Err(e) => out.push((format!("✗ {name}: {}", e.msg), false)),
                }
            }
            if out.iter().any(|o| o.0.starts_with('✓')) && !out.iter().any(|o| o.0.starts_with('✗')) {
                s.toast("Import complete");
                s.panel.set(Panel::Collections);
            }
            results.set(out);
            busy.set(false);
        });
    };

    let read_files = move |files: web_sys::FileList| {
        let mut list = vec![];
        for i in 0..files.length() {
            if let Some(f) = files.get(i) {
                list.push(f);
            }
        }
        spawn_local(async move {
            let mut texts = vec![];
            for f in list {
                if let Ok(v) = wasm_bindgen_futures::JsFuture::from(f.text()).await {
                    texts.push((f.name(), v.as_string().unwrap_or_default(), false));
                }
            }
            run(texts);
        });
    };

    view! {
        <ModalHead title="Import".into() />
        <div class="modal-body"
            on:dragover=ev_fn(leptos::ev::dragover, move |ev| { ev.prevent_default(); over.set(true) })
            on:drop=ev_fn(leptos::ev::drop, move |ev: leptos::ev::DragEvent| {
                ev.prevent_default();
                over.set(false);
                if let Some(files) = ev.data_transfer().and_then(|d| d.files()) { if files.length() > 0 { read_files(files) } }
            })>
            <div class="dropzone" class:over=rx(move || over.get()) on:dragleave=ev_fn(leptos::ev::dragleave, move |_| over.set(false))>
                <p><b>"Drop anywhere to import"</b></p>
                <p class="muted small">"Postman collections & environments (v2.0 / v2.1, data dumps), Insomnia v4 JSON, Hoppscotch, OpenAPI 3 / Swagger 2 (JSON or YAML). From Apidog, export as Postman or OpenAPI."</p>
                <label class="btn">
                    "Choose files"
                    <input type="file" multiple accept=".json,.yaml,.yml,application/json,application/yaml" style="display:none"
                        on:change=ev_fn(leptos::ev::change, move |ev| {
                            let input: web_sys::HtmlInputElement = event_target(&ev);
                            if let Some(files) = input.files() { read_files(files) }
                        }) />
                </label>
            </div>
            <div class="sub-label">"…or paste raw text or a link"</div>
            <textarea class="code short" placeholder="Paste raw text, or a link: an OpenAPI / Swagger spec URL, a Swagger UI or ReDoc docs page, a Postman collection link"
                prop:value=rx(move || text.get()) on:input=ev_fn(leptos::ev::input, move |ev| text.set(event_target_value(&ev)))></textarea>
            <div class="results">
                {move || results.get().into_iter().map(|(r, ok)| view! { <div class:ok=ok class:bad=!ok>{r}</div> }).collect_view()}
            </div>
        </div>
        <div class="modal-foot">
            <span class="muted small">{move || if busy.get() { "Importing…" } else { "" }}</span>
            <span class="spacer"></span>
            <button class="btn" on:click=ev_fn(leptos::ev::click, move |_| close())>"Close"</button>
            <button class="btn primary" disabled=rx(move || busy.get() || text.with(|t| t.trim().is_empty()))
                on:click=ev_fn(leptos::ev::click, move |_| {
                    let t = text.get_untracked();
                    let link = is_link(&t);
                    run(vec![(if link { t.trim().to_string() } else { "Pasted text".into() }, t, link)])
                })>"Import"</button>
        </div>
    }
}

/// A single line that looks like a web address (Postman's import box takes links too).
fn is_link(t: &str) -> bool {
    let t = t.trim();
    !t.is_empty() && !t.contains(char::is_whitespace) && {
        let l = t.to_ascii_lowercase();
        l.starts_with("http://") || l.starts_with("https://") || l.starts_with("www.")
    }
}

#[component]
fn RenameDialog(kind: &'static str, id: String, name: String) -> impl IntoView {
    let s = store();
    let value = RwSignal::new(name);
    let id = StoredValue::new(id);
    let input = NodeRef::<leptos::html::Input>::new();
    Effect::new(move |_| {
        if let Some(i) = input.get() {
            let _ = i.focus();
            i.select();
        }
    });
    let go = move || s.rename(kind, id.get_value(), value.get_untracked());
    view! {
        <ModalHead title="Rename".into() />
        <form class="modal-body" on:submit=ev_fn(leptos::ev::submit, move |ev| { ev.prevent_default(); go() })>
            <input node_ref=input class="wide" prop:value=rx(move || value.get()) on:input=ev_fn(leptos::ev::input, move |ev| value.set(event_target_value(&ev))) />
        </form>
        <div class="modal-foot">
            <span class="spacer"></span>
            <button class="btn" on:click=ev_fn(leptos::ev::click, move |_| close())>"Cancel"</button>
            <button class="btn primary" on:click=ev_fn(leptos::ev::click, move |_| go())>"Save"</button>
        </div>
    }
}

#[component]
fn ConfirmDialog(title: String, body: String, action: ConfirmAction) -> impl IntoView {
    let s = store();
    let action = StoredValue::new(action);
    let label = if matches!(action.get_value(), ConfirmAction::CloseDirtyTab(_)) { "Don't save" } else { "Delete" };
    view! {
        <ModalHead title=title />
        <div class="modal-body"><p>{body}</p></div>
        <div class="modal-foot">
            <span class="spacer"></span>
            <button class="btn" on:click=ev_fn(leptos::ev::click, move |_| close())>"Cancel"</button>
            <button class="btn danger" on:click=ev_fn(leptos::ev::click, move |_| s.delete(action.get_value()))>{label}</button>
        </div>
    }
}

#[component]
fn SaveAsDialog(tab: u64) -> impl IntoView {
    let s = store();
    let Some(t) = s.tab(tab) else { return view! { <p>"Tab closed"</p> }.into_any() };
    let name = RwSignal::new({
        let n = t.name.get_untracked();
        if n == "Untitled Request" {
            t.draft.with_untracked(|d| d.url.clone()).chars().take(80).collect::<String>()
        } else {
            n
        }
    });
    if name.get_untracked().trim().is_empty() {
        name.set("Untitled Request".into());
    }
    // (collection id, folder id)
    let target = RwSignal::new(s.collections.with_untracked(|c| c.first().map(|c| (c.id.clone(), None::<String>))));
    // flat list of collections and folders with depth, for the picker
    let rows = move || {
        let mut out = vec![];
        let items = s.items.get();
        fn walk(items: &[Item], cid: &str, parent: Option<&str>, depth: usize, out: &mut Vec<(String, Option<String>, String, usize)>) {
            let mut kids: Vec<&Item> = items.iter().filter(|i| i.collection_id == cid && i.parent_id.as_deref() == parent && i.data.is_folder()).collect();
            crate::util::sort_with(&mut kids, |a, b| a.sort.partial_cmp(&b.sort).unwrap_or(std::cmp::Ordering::Equal));
            for k in kids {
                out.push((cid.to_string(), Some(k.id.clone()), k.name.clone(), depth));
                walk(items, cid, Some(&k.id), depth + 1, out);
            }
        }
        for c in s.collections.get() {
            out.push((c.id.clone(), None, c.name.clone(), 0));
            walk(&items, &c.id, None, 1, &mut out);
        }
        out
    };
    let new_col = RwSignal::new(String::new());
    let save = move || match target.get_untracked() {
        Some((cid, folder)) => s.save_as(t, cid, folder, name.get_untracked()),
        None => s.error("Choose a collection (or create one) first."),
    };
    view! {
        <ModalHead title="Save request".into() />
        <div class="modal-body">
            <label class="field"><span>"Request name"</span>
                <input class="wide" prop:value=rx(move || name.get()) on:input=ev_fn(leptos::ev::input, move |ev| name.set(event_target_value(&ev)))
                    on:keydown=ev_fn(leptos::ev::keydown, move |ev| if ev.key() == "Enter" && !ev.is_composing() { save() }) /></label>
            <div class="sub-label">"Save to"</div>
            <div class="picker">
                {move || rows().into_iter().map(|(cid, fid, label, depth)| {
                    let key = (cid.clone(), fid.clone());
                    let key2 = key.clone();
                    view! {
                        <div class="row" class:selected=rx(move || target.get().as_ref() == Some(&key))
                            style=format!("padding-left:{}px", 10 + depth * 16)
                            on:click=ev_fn(leptos::ev::click, move |_| target.set(Some(key2.clone())))>
                            {if fid.is_some() { icon("folder").into_any() } else { icon("collection").into_any() }}" "{label}
                        </div>
                    }
                }).collect_view()}
            </div>
            <form class="inline" on:submit=ev_fn(leptos::ev::submit, move |ev| {
                ev.prevent_default();
                let n = new_col.get_untracked();
                if n.trim().is_empty() { return }
                let Some(tid) = s.workspace_id.get_untracked() else { return };
                spawn_local(async move {
                    match api::post::<Collection>(&format!("/workspaces/{tid}/collections"), &serde_json::json!({ "name": n })).await {
                        Ok(c) => { target.set(Some((c.id.clone(), None))); s.apply(Event::CollectionUpserted { workspace_id: tid, collection: c }); new_col.set(String::new()) }
                        Err(e) => s.error(e.msg),
                    }
                });
            })>
                <input placeholder="New collection name" prop:value=rx(move || new_col.get()) on:input=ev_fn(leptos::ev::input, move |ev| new_col.set(event_target_value(&ev))) />
                <button class="btn" type="submit">"+ Create collection"</button>
            </form>
        </div>
        <div class="modal-foot">
            <span class="spacer"></span>
            <button class="btn" on:click=ev_fn(leptos::ev::click, move |_| close())>"Cancel"</button>
            <button class="btn primary" disabled=rx(move || target.get().is_none() || t.saving.get()) on:click=ev_fn(leptos::ev::click, move |_| save())>"Save"</button>
        </div>
    }
    .into_any()
}

const ROLES: [(&str, &str); 4] = [("viewer", "Viewer — can view and send"), ("editor", "Editor — can edit"), ("admin", "Admin — can manage members"), ("owner", "Owner")];

/// A team: its people (add by email, invite links, roles), its workspaces, its name.
#[component]
fn TeamDialog(id: String) -> impl IntoView {
    let s = store();
    let tid = StoredValue::new(id);
    let team = Memo::new(move |_| s.team(&tid.get_value()));
    let members = RwSignal::new(Vec::<Member>::new());
    let email = RwSignal::new(String::new());
    let role = RwSignal::new("editor".to_string());
    // (email, temporary password) of an account that adding by email just created
    let fresh = RwSignal::new(None::<(String, String)>);
    let can_manage = move || team.get().is_some_and(|t| t.role.can_manage());
    let load = move || {
        let tid = tid.get_value();
        spawn_local(async move {
            match api::get::<Vec<Member>>(&format!("/teams/{tid}/members")).await {
                Ok(m) => members.set(m),
                Err(e) => s.error(e.msg),
            }
        });
    };
    load();
    let me_id = StoredValue::new(s.my_id());
    let team_name = RwSignal::new(team.get_untracked().map(|t| t.name).unwrap_or_default());
    // this team's workspaces that I can open
    let workspaces = move || {
        s.me.with(|m| m.as_ref().map(|m| m.workspaces.iter().filter(|w| w.team_id.as_deref() == Some(tid.get_value().as_str())).cloned().collect::<Vec<_>>()).unwrap_or_default())
    };
    // leaving or deleting the team takes the open workspace with it: that is no surprise
    let losing_open = move || {
        if s.workspace_untracked().is_some_and(|w| w.team_id.as_deref() == Some(tid.get_value().as_str())) {
            s.leaving_workspace();
        }
    };
    view! {
        <ModalHead title=format!("Team: {}", team.get_untracked().map(|t| t.name).unwrap_or_default()) />
        <div class="modal-body">
            <When when=rx(move || team.get().is_none())>
                <p class="muted">"You are no longer in this team."</p>
            </When>
            <When when=rx(can_manage)>
                <form class="inline" on:submit=ev_fn(leptos::ev::submit, move |ev| {
                    ev.prevent_default();
                    let body = serde_json::json!({ "email": email.get_untracked(), "role": role.get_untracked() });
                    let tid = tid.get_value();
                    spawn_local(async move {
                        match api::post::<serde_json::Value>(&format!("/teams/{tid}/members"), &body).await {
                            Ok(v) => {
                                let made = v.get("temp_password").and_then(|p| p.as_str()).map(|p| p.to_string());
                                let who = v.pointer("/user/email").and_then(|e| e.as_str()).unwrap_or_default().to_string();
                                match made {
                                    Some(pw) => fresh.set(Some((who, pw))),
                                    None => { fresh.set(None); s.toast("Added to the team") }
                                }
                                email.set(String::new());
                                load()
                            }
                            Err(e) => s.error(e.msg),
                        }
                    });
                })>
                    <input type="email" required placeholder="teammate@company.com" prop:value=rx(move || email.get()) on:input=ev_fn(leptos::ev::input, move |ev| email.set(event_target_value(&ev))) />
                    <select prop:value=rx(move || role.get()) on:change=ev_fn(leptos::ev::change, move |ev| role.set(event_target_value(&ev)))>
                        {ROLES.iter().map(|(v, l)| view! { <option value=*v>{*l}</option> }).collect_view()}
                    </select>
                    <button class="btn primary" type="submit">"Add to team"</button>
                </form>
                // (making an account for someone is a server admin's job; everyone else invites)
                <p class="muted small">{move || if s.me.with(|m| m.as_ref().is_some_and(|m| m.user.is_admin)) {
                    "No account for that email yet? One is created, with a temporary password for you to pass on. Or share an invite link and people sign up themselves."
                } else {
                    "For people who already have an account on this server. Anyone else joins with an invite link (below) and chooses their own password."
                }}</p>
                {move || fresh.get().map(|(em, pw)| view! { <TempPassword email=em password=pw team=team_name.get_untracked() /> })}
                <InviteLinks team=tid.get_value() />
            </When>
            <div class="sub-label">"Members"</div>
            <table class="kv readonly members">
                <thead><tr><th>"Name"</th><th>"Email"</th><th>"Role in the team"</th><th></th></tr></thead>
                <tbody>
                    {each(move || members.get(), |m| (m.user_id.clone(), m.role, m.name.clone()), move |m| view! {
                        {
                            let uid = StoredValue::new(m.user_id.clone());
                            let is_me = m.user_id == me_id.get_value();
                            view! {
                                <tr>
                                    <td>{m.name.clone()}{is_me.then_some(" (you)")}</td>
                                    <td>{m.email.clone()}</td>
                                    <td>
                                        <select disabled=rx(move || !can_manage()) prop:value=m.role.as_str()
                                            on:change=ev_fn(leptos::ev::change, move |ev| {
                                                let body = serde_json::json!({ "role": event_target_value(&ev) });
                                                let path = format!("/teams/{}/members/{}", tid.get_value(), uid.get_value());
                                                spawn_local(async move {
                                                    if let Err(e) = api::put::<serde_json::Value>(&path, &body).await { s.error(e.msg) }
                                                    load();
                                                });
                                            })>
                                            {ROLES.iter().map(|(v, _)| view! { <option value=*v>{*v}</option> }).collect_view()}
                                        </select>
                                    </td>
                                    <td>
                                        <When when=rx(move || can_manage() || is_me)>
                                            <button class="btn small danger" on:click=ev_fn(leptos::ev::click, move |_| {
                                                let path = format!("/teams/{}/members/{}", tid.get_value(), uid.get_value());
                                                if is_me {
                                                    if !window().confirm_with_message("Leave this team? You lose its workspaces.").unwrap_or(false) { return }
                                                    losing_open();
                                                }
                                                spawn_local(async move {
                                                    match api::del(&path).await {
                                                        Ok(_) => { if is_me { s.modal.set(None) } else { load() } }
                                                        Err(e) => s.error(e.msg),
                                                    }
                                                });
                                            })>{if is_me { "Leave" } else { "Remove" }}</button>
                                        </When>
                                    </td>
                                </tr>
                            }
                        }
                    })}
                </tbody>
            </table>
            <div class="sub-label">"Workspaces of this team"</div>
            <table class="kv readonly fit">
                <tbody>
                    {move || workspaces().into_iter().map(|w| {
                        let (id, id2) = (w.id.clone(), w.id.clone());
                        view! {
                            <tr>
                                <td class="ico-text">{if w.private { icon("lock").into_any() } else { icon("users").into_any() }}" "{w.name.clone()}</td>
                                <td>{if w.private { "Private: only the people added to it" } else { "Everyone in the team" }}</td>
                                <td class="actions">
                                    <button class="btn small" on:click=ev_fn(leptos::ev::click, move |_| s.switch_workspace(id.clone()))>"Open"</button>
                                    <button class="btn small" on:click=ev_fn(leptos::ev::click, move |_| s.modal.set(Some(Modal::Workspace { id: id2.clone() })))>"Settings"</button>
                                </td>
                            </tr>
                        }
                    }).collect_view()}
                </tbody>
            </table>
            <div class="inline">
                <When when=rx(move || team.get().is_some_and(|t| t.role.can_edit()))>
                    <button class="btn" on:click=ev_fn(leptos::ev::click, move |_| s.modal.set(Some(Modal::NewWorkspace { team: Some(tid.get_value()) })))>"+ New workspace"</button>
                </When>
                <span class="muted small">"Your own workspace joins a team from its Workspace settings → Move."</span>
            </div>
            <When when=rx(can_manage)>
                <div class="sub-label">"Team settings"</div>
                <form class="inline" on:submit=ev_fn(leptos::ev::submit, move |ev| {
                    ev.prevent_default();
                    let tid = tid.get_value();
                    let body = serde_json::json!({ "name": team_name.get_untracked() });
                    spawn_local(async move {
                        match api::put::<serde_json::Value>(&format!("/teams/{tid}"), &body).await {
                            Ok(_) => s.toast("Team renamed"),
                            Err(e) => s.error(e.msg),
                        }
                    });
                })>
                    <input prop:value=rx(move || team_name.get()) on:input=ev_fn(leptos::ev::input, move |ev| team_name.set(event_target_value(&ev))) />
                    <button class="btn" type="submit">"Rename team"</button>
                    <span class="spacer"></span>
                    <When when=rx(move || team.get().is_some_and(|t| t.role == Role::Owner))>
                        <button type="button" class="btn danger" on:click=ev_fn(leptos::ev::click, move |_| {
                            let ok = window().confirm_with_message("Delete this team with ALL its workspaces, collections and environments, for everyone? This can't be undone.").unwrap_or(false);
                            if !ok { return }
                            losing_open();
                            let tid = tid.get_value();
                            spawn_local(async move {
                                match api::del(&format!("/teams/{tid}")).await {
                                    Ok(_) => s.modal.set(None),
                                    Err(e) => s.error(e.msg),
                                }
                            });
                        })>"Delete team"</button>
                    </When>
                </form>
            </When>
        </div>
    }
}

/// Invite links: anyone with the link can create an account (even when sign-up is closed)
/// or sign in, and joins this team with the chosen role.
#[component]
fn InviteLinks(team: String) -> impl IntoView {
    let s = store();
    let team = StoredValue::new(team);
    let tid = move || team.get_value();
    let invites = RwSignal::new(Vec::<serde_json::Value>::new());
    let role = RwSignal::new("editor".to_string());
    let created = RwSignal::new(None::<String>);
    let load = move || {
        let tid = tid();
        spawn_local(async move {
            if let Ok(v) = api::get::<Vec<serde_json::Value>>(&format!("/teams/{tid}/invites")).await {
                invites.set(v);
            }
        });
    };
    load();
    let share = api::share_origin();
    let origin = move || share.get_untracked();
    let create = move |_| {
        let tid = tid();
        let body = serde_json::json!({ "role": role.get_untracked(), "days": 7 });
        spawn_local(async move {
            match api::post::<serde_json::Value>(&format!("/teams/{tid}/invites"), &body).await {
                Ok(v) => {
                    let link = format!("{}/invite/{}", origin(), v.get("token").and_then(|t| t.as_str()).unwrap_or(""));
                    if api::copy_text(link.clone()).await {
                        s.toast("Invite link copied");
                    }
                    created.set(Some(link));
                    load();
                }
                Err(e) => s.error(e.msg),
            }
        });
    };
    view! {
        <div class="sub-label">"Invite link"</div>
        <div class="inline">
            <select prop:value=rx(move || role.get()) on:change=ev_fn(leptos::ev::change, move |ev| role.set(event_target_value(&ev)))>
                {ROLES.iter().filter(|(v, _)| *v != "owner").map(|(v, l)| view! { <option value=*v>{*l}</option> }).collect_view()}
            </select>
            <button class="btn" on:click=ev_fn(leptos::ev::click, create)>"Create invite link"</button>
        </div>
        {move || created.get().map(|link| view! {
            <div class="inline invite-link">
                <input readonly class="wide" prop:value=link.clone() on:focus=ev_fn(leptos::ev::focus, move |ev| { let i: web_sys::HtmlInputElement = event_target(&ev); i.select() }) />
                <button class="btn" on:click=ev_fn(leptos::ev::click, { let link = link.clone(); move |_| { let l = link.clone(); spawn_local(async move { if api::copy_text(l).await { store().toast("Copied") } }) } })>"Copy"</button>
                <button class="btn" title="Where to download Apiferry, the server address and how to join, ready to paste in chat" on:click=ev_fn(leptos::ev::click, move |_| {
                    let name = s.team(&tid()).map(|t| t.name);
                    let m = apiferry_core::welcome::message(name.as_deref(), &origin(), apiferry_core::welcome::Access::Invite { link: &link });
                    spawn_local(async move { if api::copy_text(m).await { store().toast("Message copied") } })
                })>"Copy message for them"</button>
            </div>
            <p class="muted small">"Valid for 7 days, up to 25 people. It's shown only once."</p>
        })}
        <When when=rx(move || invites.with(|i| !i.is_empty()))>
            <table class="kv readonly">
                <thead><tr><th>"Role"</th><th>"Created by"</th><th>"Used"</th><th>"Expires"</th><th></th></tr></thead>
                <tbody>
                    {move || invites.get().into_iter().map(|i| {
                        let id = i.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string();
                        let exp = i.get("expires_at").and_then(|x| x.as_i64()).unwrap_or(0);
                        let days = ((exp as f64 - api::now_ms() / 1000.0) / 86400.0).ceil().max(0.0);
                        view! {
                            <tr>
                                <td>{i.get("role").and_then(|x| x.as_str()).unwrap_or("").to_string()}</td>
                                <td>{i.get("created_by").and_then(|x| x.as_str()).unwrap_or("").to_string()}</td>
                                <td>{format!("{} / {}", i.get("uses").and_then(|x| x.as_i64()).unwrap_or(0), i.get("max_uses").and_then(|x| x.as_i64()).unwrap_or(0))}</td>
                                <td>{format!("in {days} days")}</td>
                                <td><button class="btn small danger" on:click=ev_fn(leptos::ev::click, move |_| {
                                    let id = id.clone();
                                    spawn_local(async move {
                                        match api::del(&format!("/invites/{id}")).await { Ok(_) => load(), Err(e) => s.error(e.msg) }
                                    });
                                })>"Revoke"</button></td>
                            </tr>
                        }
                    }).collect_view()}
                </tbody>
            </table>
        </When>
    }
}

#[component]
fn NewTeamDialog() -> impl IntoView {
    let s = store();
    let name = RwSignal::new(String::new());
    let go = move || {
        let n = name.get_untracked();
        if n.trim().is_empty() {
            return;
        }
        spawn_local(async move {
            #[derive(serde::Deserialize)]
            struct Made {
                team: TeamInfo,
                workspace: WorkspaceInfo,
            }
            match api::post::<Made>("/teams", &serde_json::json!({ "name": n })).await {
                Ok(m) => {
                    // known right away, so the team dialog opening next already has it
                    let (tid, wid) = (m.team.id.clone(), m.workspace.id.clone());
                    s.me.update(|me| {
                        if let Some(me) = me {
                            if !me.teams.iter().any(|x| x.id == m.team.id) {
                                me.teams.push(m.team);
                            }
                            if !me.workspaces.iter().any(|x| x.id == m.workspace.id) {
                                me.workspaces.push(m.workspace);
                            }
                        }
                    });
                    s.switch_workspace(wid);
                    s.modal.set(Some(Modal::Team { id: tid }));
                }
                Err(e) => s.error(e.msg),
            }
        });
    };
    view! {
        <ModalHead title="Create team".into() />
        <form class="modal-body" on:submit=ev_fn(leptos::ev::submit, move |ev| { ev.prevent_default(); go() })>
            <p class="muted">"A team is a group of people with shared workspaces: everything saved there syncs to every member instantly. It starts with one workspace; add more, or move your own workspaces into it, any time."</p>
            <label class="field"><span>"Team name"</span>
                <input class="wide" placeholder="e.g. Backend" prop:value=rx(move || name.get()) on:input=ev_fn(leptos::ev::input, move |ev| name.set(event_target_value(&ev))) /></label>
        </form>
        <div class="modal-foot">
            <span class="spacer"></span>
            <button class="btn" on:click=ev_fn(leptos::ev::click, move |_| close())>"Cancel"</button>
            <button class="btn primary" disabled=rx(move || name.with(|n| n.trim().is_empty())) on:click=ev_fn(leptos::ev::click, move |_| go())>"Create team"</button>
        </div>
    }
}

/// The teams this user may put workspaces in (Editor and up).
fn teams_i_can_add_to(s: Store) -> Vec<TeamInfo> {
    s.me.with(|m| m.as_ref().map(|m| m.teams.iter().filter(|t| t.role.can_edit()).cloned().collect()).unwrap_or_default())
}

#[component]
fn NewWorkspaceDialog(team: Option<String>) -> impl IntoView {
    let s = store();
    let name = RwSignal::new(String::new());
    // "" = personal, otherwise a team id
    let place = RwSignal::new(team.unwrap_or_default());
    let private = RwSignal::new(false);
    let go = move || {
        let n = name.get_untracked();
        if n.trim().is_empty() {
            return;
        }
        let team = Some(place.get_untracked()).filter(|t| !t.is_empty());
        let body = serde_json::json!({ "name": n, "team_id": team, "private": private.get_untracked() && team.is_some() });
        spawn_local(async move {
            match api::post::<WorkspaceInfo>("/workspaces", &body).await {
                Ok(w) => {
                    let (id, is_private) = (w.id.clone(), w.private);
                    s.me.update(|me| {
                        if let Some(me) = me {
                            if !me.workspaces.iter().any(|x| x.id == w.id) {
                                me.workspaces.push(w);
                            }
                        }
                    });
                    s.switch_workspace(id.clone());
                    if is_private {
                        // next step for a private workspace: choose who is in it
                        s.modal.set(Some(Modal::Workspace { id }));
                    }
                }
                Err(e) => s.error(e.msg),
            }
        });
    };
    view! {
        <ModalHead title="Create workspace".into() />
        <form class="modal-body" on:submit=ev_fn(leptos::ev::submit, move |ev| { ev.prevent_default(); go() })>
            <label class="field"><span>"Workspace name"</span>
                <input class="wide" placeholder="e.g. Payments API" prop:value=rx(move || name.get()) on:input=ev_fn(leptos::ev::input, move |ev| name.set(event_target_value(&ev))) /></label>
            <label class="field"><span>"Who is it for"</span>
                <select prop:value=rx(move || place.get()) on:change=ev_fn(leptos::ev::change, move |ev| place.set(event_target_value(&ev)))>
                    <option value="">"Only me (personal)"</option>
                    {move || teams_i_can_add_to(s).into_iter().map(|t| {
                        let sel = place.get_untracked() == t.id;
                        view! { <option value=t.id.clone() selected=sel>{format!("Team: {}", t.name)}</option> }
                    }).collect_view()}
                </select>
            </label>
            <When when=rx(move || !place.get().is_empty())>
                <label class="radio"><input type="checkbox" prop:checked=rx(move || private.get()) on:change=ev_fn(leptos::ev::change, move |ev| private.set(event_target_checked(&ev))) />
                    "Private: only the people I add (and the team's admins)"</label>
            </When>
            <p class="muted small">{move || if place.get().is_empty() {
                "Only you can see a personal workspace. You can move it into a team later."
            } else if private.get() {
                "Teammates see it only after you add them."
            } else {
                "Everyone in the team sees it, with the role they have in the team."
            }}</p>
        </form>
        <div class="modal-foot">
            <span class="spacer"></span>
            <button class="btn" on:click=ev_fn(leptos::ev::click, move |_| close())>"Cancel"</button>
            <button class="btn primary" disabled=rx(move || name.with(|n| n.trim().is_empty())) on:click=ev_fn(leptos::ev::click, move |_| go())>"Create workspace"</button>
        </div>
    }
}

/// A workspace: its name, who can see it, its people, moving it into a team, deleting it.
#[component]
fn WorkspaceDialog(id: String) -> impl IntoView {
    let s = store();
    let wid = StoredValue::new(id);
    let ws = Memo::new(move |_| s.me.with(|m| m.as_ref().and_then(|m| m.workspaces.iter().find(|w| w.id == wid.get_value()).cloned())));
    let name = RwSignal::new(ws.get_untracked().map(|w| w.name).unwrap_or_default());
    let members = RwSignal::new(Vec::<Member>::new());
    let teammates = RwSignal::new(Vec::<Member>::new());
    let add_user = RwSignal::new(String::new());
    let add_role = RwSignal::new("editor".to_string());
    let move_to = RwSignal::new(String::new());
    let can_manage = move || ws.get().is_some_and(|w| w.role.can_manage());
    let is_owner = move || ws.get().is_some_and(|w| w.role == Role::Owner);
    let team_id = move || ws.get().and_then(|w| w.team_id);
    let team_name = move || team_id().and_then(|t| s.team(&t)).map(|t| t.name).unwrap_or_default();
    let load = move || {
        let wid = wid.get_value();
        let team = ws.get_untracked().and_then(|w| w.team_id);
        spawn_local(async move {
            if let Ok(m) = api::get::<Vec<Member>>(&format!("/workspaces/{wid}/members")).await {
                members.set(m);
            }
            if let Some(t) = team {
                if let Ok(m) = api::get::<Vec<Member>>(&format!("/teams/{t}/members")).await {
                    teammates.set(m);
                }
            }
        });
    };
    load();
    // the workspace moved or changed (also by someone else): show its people as they are now
    Effect::new(move |seen: Option<()>| {
        ws.track();
        if seen.is_some() {
            load();
        }
    });
    let update = move |body: serde_json::Value, done: &'static str| {
        let wid = wid.get_value();
        spawn_local(async move {
            match api::put::<serde_json::Value>(&format!("/workspaces/{wid}"), &body).await {
                Ok(_) => {
                    s.toast(done);
                    s.refresh_me();
                }
                Err(e) => s.error(e.msg),
            }
        });
    };
    let set_member = move |uid: String, role: String| {
        let path = format!("/workspaces/{}/members/{uid}", wid.get_value());
        spawn_local(async move {
            if let Err(e) = api::put::<serde_json::Value>(&path, &serde_json::json!({ "role": role })).await {
                s.error(e.msg)
            }
            load();
        });
    };
    let me_id = StoredValue::new(s.my_id());
    // teammates who don't have their own role here yet
    let addable = move || {
        let have: Vec<String> = members.with(|m| m.iter().filter(|m| !m.via_team).map(|m| m.user_id.clone()).collect());
        teammates.with(|t| t.iter().filter(|m| !have.contains(&m.user_id)).cloned().collect::<Vec<_>>())
    };
    // teams it could move to
    let targets = move || {
        let cur = team_id();
        teams_i_can_add_to(s).into_iter().filter(|t| Some(&t.id) != cur.as_ref()).collect::<Vec<_>>()
    };
    view! {
        <ModalHead title=format!("Workspace: {}", ws.get_untracked().map(|w| w.name).unwrap_or_default()) />
        <div class="modal-body">
            <When when=rx(move || ws.get().is_none())>
                <p class="muted">"You no longer have access to this workspace."</p>
            </When>
            <When when=rx(move || ws.get().is_some())>
                <form class="inline" on:submit=ev_fn(leptos::ev::submit, move |ev| { ev.prevent_default(); update(serde_json::json!({ "name": name.get_untracked() }), "Workspace renamed") })>
                    <input disabled=rx(move || !can_manage()) prop:value=rx(move || name.get()) on:input=ev_fn(leptos::ev::input, move |ev| name.set(event_target_value(&ev))) />
                    <button class="btn" type="submit" disabled=rx(move || !can_manage())>"Rename"</button>
                </form>

                <div class="sub-label">"Who can see it"</div>
                {move || match team_id() {
                    None => view! { <p class="muted">"Personal: only you. Move it into a team (below) to share it."</p> }.into_any(),
                    Some(_) => {
                        let private = ws.get().is_some_and(|w| w.private);
                        view! {
                            <label class="radio block"><input type="radio" name="vis" prop:checked=!private disabled=rx(move || !can_manage())
                                on:change=ev_fn(leptos::ev::change, move |_| update(serde_json::json!({ "private": false }), "Now open to the whole team")) />
                                {format!("Everyone in the team \"{}\"", team_name())}</label>
                            <label class="radio block"><input type="radio" name="vis" prop:checked=private disabled=rx(move || !can_manage())
                                on:change=ev_fn(leptos::ev::change, move |_| update(serde_json::json!({ "private": true }), "Now private")) />
                                "Private: only the people listed below (and the team's admins)"</label>
                        }.into_any()
                    }
                }}

                <When when=rx(move || team_id().is_some())>
                    <div class="sub-label">"People"</div>
                    <table class="kv readonly members">
                        <thead><tr><th>"Name"</th><th>"Email"</th><th>"Role here"</th><th></th></tr></thead>
                        <tbody>
                            {each(move || members.get(), |m| (m.user_id.clone(), m.role, m.via_team, m.name.clone()), move |m| view! {
                                {
                                    let uid = StoredValue::new(m.user_id.clone());
                                    let is_me = m.user_id == me_id.get_value();
                                    let via_team = m.via_team;
                                    view! {
                                        <tr>
                                            <td>{m.name.clone()}{is_me.then_some(" (you)")}</td>
                                            <td>{m.email.clone()}</td>
                                            <td>
                                                <select disabled=rx(move || !can_manage()) prop:value=m.role.as_str()
                                                    on:change=ev_fn(leptos::ev::change, move |ev| set_member(uid.get_value(), event_target_value(&ev)))>
                                                    {ROLES.iter().map(|(v, _)| view! { <option value=*v>{*v}</option> }).collect_view()}
                                                </select>
                                                {via_team.then(|| view! { <span class="muted small">" from the team"</span> })}
                                            </td>
                                            <td>
                                                <When when=rx(move || !via_team && (can_manage() || is_me))>
                                                    <button class="btn small danger" title="Take away the role given here. In a workspace open to the team they keep their team role."
                                                        on:click=ev_fn(leptos::ev::click, move |_| {
                                                            let path = format!("/workspaces/{}/members/{}", wid.get_value(), uid.get_value());
                                                            spawn_local(async move {
                                                                if let Err(e) = api::del(&path).await { s.error(e.msg) }
                                                                load();
                                                            });
                                                        })>"Remove"</button>
                                                </When>
                                            </td>
                                        </tr>
                                    }
                                }
                            })}
                        </tbody>
                    </table>
                    <When when=rx(move || can_manage() && !addable().is_empty())>
                        <form class="inline" on:submit=ev_fn(leptos::ev::submit, move |ev| {
                            ev.prevent_default();
                            let uid = add_user.get_untracked();
                            if uid.is_empty() { return }
                            let path = format!("/workspaces/{}/members", wid.get_value());
                            let body = serde_json::json!({ "user_id": uid, "role": add_role.get_untracked() });
                            spawn_local(async move {
                                match api::post::<serde_json::Value>(&path, &body).await {
                                    Ok(_) => { add_user.set(String::new()); s.toast("Added to the workspace") }
                                    Err(e) => s.error(e.msg),
                                }
                                load();
                            });
                        })>
                            <select prop:value=rx(move || add_user.get()) on:change=ev_fn(leptos::ev::change, move |ev| add_user.set(event_target_value(&ev)))>
                                <option value="">"Choose a teammate…"</option>
                                {move || addable().into_iter().map(|m| view! { <option value=m.user_id.clone()>{format!("{} ({})", m.name, m.email)}</option> }).collect_view()}
                            </select>
                            <select prop:value=rx(move || add_role.get()) on:change=ev_fn(leptos::ev::change, move |ev| add_role.set(event_target_value(&ev)))>
                                {ROLES.iter().filter(|(v, _)| *v != "owner").map(|(v, l)| view! { <option value=*v>{*l}</option> }).collect_view()}
                            </select>
                            <button class="btn" type="submit" disabled=rx(move || add_user.with(|u| u.is_empty()))>"Add to workspace"</button>
                        </form>
                    </When>
                    <p class="muted small">{move || if ws.get().is_some_and(|w| w.private) {
                        "Only these people can open this workspace. New people join the team first (Workspaces → the team's Members & invites)."
                    } else {
                        "Everyone in the team has their team role here. Give someone their own role to raise it in this workspace only."
                    }}</p>
                </When>

                <When when=rx(is_owner)>
                    <div class="sub-label">{move || if team_id().is_none() { "Share with a team" } else { "Move" }}</div>
                    <form class="inline" on:submit=ev_fn(leptos::ev::submit, move |ev| {
                        ev.prevent_default();
                        let to = move_to.get_untracked();
                        if to == "personal" {
                            if !window().confirm_with_message("Make this workspace personal? Everyone else loses access to it.").unwrap_or(false) { return }
                            update(serde_json::json!({ "team_id": null }), "This workspace is now personal");
                        } else if !to.is_empty() {
                            update(serde_json::json!({ "team_id": to }), "Moved: the team can see it now");
                        }
                        move_to.set(String::new());
                    })>
                        <select prop:value=rx(move || move_to.get()) on:change=ev_fn(leptos::ev::change, move |ev| move_to.set(event_target_value(&ev)))>
                            <option value="">"Move to…"</option>
                            {move || team_id().is_some().then(|| view! { <option value="personal">"Personal (only me)"</option> })}
                            {move || targets().into_iter().map(|t| view! { <option value=t.id.clone()>{format!("Team: {}", t.name)}</option> }).collect_view()}
                        </select>
                        <button class="btn" type="submit" disabled=rx(move || move_to.with(|m| m.is_empty()))>"Move"</button>
                    </form>
                    <p class="muted small">{move || if team_id().is_none() {
                        if targets().is_empty() {
                            "You aren't in a team yet. Create one from Workspaces → Create team, then move this workspace into it."
                        } else {
                            "Everyone in that team will see this workspace, its collections and environments."
                        }
                    } else {
                        "Collections, environments and open tabs come along."
                    }}</p>

                    <div class="sub-label">"Delete"</div>
                    <button class="btn danger" on:click=ev_fn(leptos::ev::click, move |_| {
                        if !window().confirm_with_message("Delete this workspace with ALL its collections and environments, for everyone? This can't be undone.").unwrap_or(false) { return }
                        let id = wid.get_value();
                        if s.workspace_id.get_untracked().as_ref() == Some(&id) {
                            s.leaving_workspace();
                        }
                        spawn_local(async move {
                            match api::del(&format!("/workspaces/{id}")).await {
                                Ok(_) => { s.modal.set(None); s.toast("Workspace deleted") }
                                Err(e) => s.error(e.msg),
                            }
                        });
                    })>"Delete workspace"</button>
                </When>
            </When>
        </div>
    }
}

/// Your own name and password. Also where a person with a temporary password (an account
/// someone else made) chooses their own: then it can't be closed until that is done.
#[component]
fn AccountDialog() -> impl IntoView {
    let s = store();
    let must = Memo::new(move |_| s.me.with(|m| m.as_ref().is_some_and(|m| m.must_change)));
    let name = RwSignal::new(s.me.with_untracked(|m| m.as_ref().map(|m| m.user.name.clone()).unwrap_or_default()));
    let email = s.me.with_untracked(|m| m.as_ref().map(|m| m.user.email.clone()).unwrap_or_default());
    let (cur, new) = (RwSignal::new(String::new()), RwSignal::new(String::new()));
    let busy = RwSignal::new(false);
    view! {
        <div class="modal-head">
            <h3>{move || if must.get() { "Choose your own password" } else { "Account" }}</h3>
            <When when=rx(move || !must.get())><button class="icon-btn" on:click=ev_fn(leptos::ev::click, move |_| close())>"×"</button></When>
        </div>
        <div class="modal-body">
            <When when=rx(move || must.get())>
                <p class="hint">"Your account was set up for you with a temporary password. Choose your own to continue."</p>
            </When>
            <When when=rx(move || !must.get())>
                <form class="inline" on:submit=ev_fn(leptos::ev::submit, move |ev| {
                    ev.prevent_default();
                    let body = serde_json::json!({ "name": name.get_untracked() });
                    spawn_local(async move {
                        match api::put::<User>("/me", &body).await {
                            Ok(u) => {
                                s.me.update(|m| if let Some(m) = m { m.user.name = u.name });
                                s.toast("Name changed");
                            }
                            Err(e) => s.error(e.msg),
                        }
                    });
                })>
                    <input required maxlength="200" placeholder="Your name" prop:value=rx(move || name.get()) on:input=ev_fn(leptos::ev::input, move |ev| name.set(event_target_value(&ev))) />
                    <button class="btn" type="submit">"Save name"</button>
                </form>
                <p class="muted small">{format!("You sign in as {email}. Teammates see your name on what you save and post.")}</p>
                <div class="sub-label">"Password"</div>
            </When>
            <form class="inline wrap" on:submit=ev_fn(leptos::ev::submit, move |ev| {
                ev.prevent_default();
                if busy.get_untracked() { return }
                busy.set(true);
                let body = serde_json::json!({ "current": cur.get_untracked(), "new": new.get_untracked() });
                spawn_local(async move {
                    match api::post::<serde_json::Value>("/auth/password", &body).await {
                        Ok(_) => {
                            let was_forced = s.must_change();
                            s.me.update(|m| if let Some(m) = m { m.must_change = false });
                            s.toast("Password changed");
                            cur.set(String::new());
                            new.set(String::new());
                            if was_forced { s.modal.set(None) }
                        }
                        Err(e) => s.error(e.msg),
                    }
                    busy.set(false);
                });
            })>
                <input type="password" required autocomplete="current-password" placeholder=rx(move || if must.get() { "Temporary password" } else { "Current password" })
                    prop:value=rx(move || cur.get()) on:input=ev_fn(leptos::ev::input, move |ev| cur.set(event_target_value(&ev))) />
                <input type="password" required minlength="8" autocomplete="new-password" placeholder="New password (8+ characters)"
                    prop:value=rx(move || new.get()) on:input=ev_fn(leptos::ev::input, move |ev| new.set(event_target_value(&ev))) />
                <button class="btn primary" type="submit" disabled=rx(move || busy.get())>"Change password"</button>
            </form>
            <p class="muted small">"Changing it signs you out everywhere else."</p>
            <When when=rx(move || !must.get() && !api::is_local())>
                <crate::signin::TwoStep />
            </When>
            <When when=rx(move || must.get())>
                <button class="link" on:click=ev_fn(leptos::ev::click, move |_| s.sign_out())>"Sign out instead"</button>
            </When>
        </div>
    }
}

#[component]
fn UsersDialog() -> impl IntoView {
    let s = store();
    let users = RwSignal::new(Vec::<User>::new());
    let (name, email, pw, admin) = (RwSignal::new(String::new()), RwSignal::new(String::new()), RwSignal::new(String::new()), RwSignal::new(false));
    // (email, temporary password) of the account just made without a password
    let fresh = RwSignal::new(None::<(String, String)>);
    // (name, email, code, minutes) of a reset code just made, and the requests waiting
    let code = RwSignal::new(None::<(String, String, String, i64)>);
    let reqs = RwSignal::new(Vec::<serde_json::Value>::new());
    let access = RwSignal::new(Vec::<serde_json::Value>::new());
    let load_reqs = move || {
        spawn_local(async move {
            if let Ok(v) = api::get::<serde_json::Value>("/admin/reset-requests").await {
                let r = v["requests"].as_array().cloned().unwrap_or_default();
                let a = v["access"].as_array().cloned().unwrap_or_default();
                s.pending_resets.set((r.len() + a.len()) as i64);
                reqs.set(r);
                access.set(a);
            }
        })
    };
    load_reqs();
    // POST to an approve / reset-code path and show what comes back
    let get_code = move |path: String| {
        spawn_local(async move {
            match api::post::<serde_json::Value>(&path, &serde_json::json!({})).await {
                Ok(v) => code.set(Some((
                    v["name"].as_str().unwrap_or_default().to_string(),
                    v["email"].as_str().unwrap_or_default().to_string(),
                    v["code"].as_str().unwrap_or_default().to_string(),
                    v["minutes"].as_i64().unwrap_or(30),
                ))),
                Err(e) => s.error(e.msg),
            }
            load_reqs();
        })
    };
    let load = move || {
        spawn_local(async move {
            match api::get::<Vec<User>>("/admin/users").await {
                Ok(u) => users.set(u),
                Err(e) => s.error(e.msg),
            }
        })
    };
    load();
    let me_id = s.my_id();
    view! {
        <ModalHead title="Users".into() />
        <div class="modal-body">
            <form class="inline wrap" on:submit=ev_fn(leptos::ev::submit, move |ev| {
                ev.prevent_default();
                let body = serde_json::json!({ "name": name.get_untracked(), "email": email.get_untracked(), "password": pw.get_untracked(), "is_admin": admin.get_untracked() });
                spawn_local(async move {
                    match api::post::<serde_json::Value>("/admin/users", &body).await {
                        Ok(v) => {
                            let who = v.get("email").and_then(|e| e.as_str()).unwrap_or_default().to_string();
                            match v.get("temp_password").and_then(|p| p.as_str()) {
                                Some(p) => fresh.set(Some((who, p.to_string()))),
                                None => {
                                    fresh.set(None);
                                    s.toast(format!("Account created for {who}. Pass the password on yourself; they choose their own at first sign-in."));
                                }
                            }
                            name.set(String::new());
                            email.set(String::new());
                            pw.set(String::new());
                            load()
                        }
                        Err(e) => s.error(e.msg),
                    }
                });
            })>
                <input required type="email" placeholder="Email" prop:value=rx(move || email.get()) on:input=ev_fn(leptos::ev::input, move |ev| email.set(event_target_value(&ev))) />
                <input placeholder="Name (optional)" prop:value=rx(move || name.get()) on:input=ev_fn(leptos::ev::input, move |ev| name.set(event_target_value(&ev))) />
                <input minlength="8" placeholder="Password (optional)" title="Leave empty and a temporary password is made for you to pass on" prop:value=rx(move || pw.get()) on:input=ev_fn(leptos::ev::input, move |ev| pw.set(event_target_value(&ev))) />
                <label class="radio"><input type="checkbox" prop:checked=rx(move || admin.get()) on:change=ev_fn(leptos::ev::change, move |ev| admin.set(event_target_checked(&ev))) />"Server admin"</label>
                <button class="btn primary" type="submit">"Add user"</button>
            </form>
            <p class="muted small">"Only the email is needed: a temporary password is made, and the person chooses their own at first sign-in. No limit on users. Each gets a personal \"My Workspace\"; add them to a team from Workspaces → the team's Members & invites."</p>
            {move || fresh.get().map(|(em, pw)| view! { <TempPassword email=em password=pw /> })}
            {move || code.get().map(|(n, e, c, m)| view! { <ResetCode name=n email=e code=c minutes=m done=Callback::new(move |_| code.set(None)) /> })}
            <When when=rx(move || !access.with(|r| r.is_empty()))>
                <div class="sub-label">"TEAM ACCESS"</div>
                <p class="muted small">"They have an account but no team yet, so they see no team workspaces. Add them if you know them: they join as editors (change it in the team's Members)."</p>
                <table class="kv readonly fit">
                    <thead><tr><th>"Name"</th><th>"Email"</th><th>"Asked"</th><th></th></tr></thead>
                    <tbody>
                        {each(move || access.get(), |r| r["user"]["id"].as_str().unwrap_or_default().to_string(), move |r| {
                            let uid = r["user"]["id"].as_str().unwrap_or_default().to_string();
                            let em = r["user"]["email"].as_str().unwrap_or_default().to_string();
                            let team = s.me.with_untracked(|m| m.as_ref().and_then(|m| m.teams.iter().find(|t| t.role.can_manage()).cloned()));
                            let uid2 = uid.clone();
                            let em2 = em.clone();
                            view! {
                                <tr>
                                    <td>{r["user"]["name"].as_str().unwrap_or_default().to_string()}</td>
                                    <td>{em}</td>
                                    <td>{format!("asked {}", crate::util::ago(r["created_at"].as_i64().unwrap_or(0)))}</td>
                                    <td class="actions">
                                        {team.map(|t| {
                                            let label = format!("Add to {}", t.name);
                                            view! {
                                                <button class="btn small primary" on:click=ev_fn(leptos::ev::click, move |_| {
                                                    let path = format!("/teams/{}/members", t.id);
                                                    let body = serde_json::json!({ "email": em2, "role": "editor" });
                                                    let (em3, tn) = (em2.clone(), t.name.clone());
                                                    spawn_local(async move {
                                                        match api::post::<serde_json::Value>(&path, &body).await {
                                                            Ok(_) => s.toast(format!("{em3} is in {tn} now")),
                                                            Err(e) => s.error(e.msg),
                                                        }
                                                        load_reqs();
                                                    });
                                                })>{label}</button>
                                            }
                                        })}
                                        <button class="btn small" on:click=ev_fn(leptos::ev::click, move |_| {
                                            let path = format!("/admin/access-requests/{uid2}");
                                            spawn_local(async move { if let Err(e) = api::del(&path).await { s.error(e.msg) } load_reqs() });
                                        })>"Turn down"</button>
                                    </td>
                                </tr>
                            }
                        })}
                    </tbody>
                </table>
            </When>
            <When when=rx(move || !reqs.with(|r| r.is_empty()))>
                <div class="sub-label">{move || if access.with(|a| a.is_empty()) { "PASSWORD RESET REQUESTS" } else { "PASSWORD RESETS" }}</div>
                <p class="muted small">"Approve only if you know they asked (check with them): you get a code to tell them, and only someone who has the code can set a new password."</p>
                <table class="kv readonly fit">
                    <thead><tr><th>"Name"</th><th>"Email"</th><th>"Asked"</th><th>"From"</th><th></th></tr></thead>
                    <tbody>
                        {each(move || reqs.get(), |r| r["id"].as_str().unwrap_or_default().to_string(), move |r| {
                            let id = StoredValue::new(r["id"].as_str().unwrap_or_default().to_string());
                            view! {
                                <tr>
                                    <td>{r["user"]["name"].as_str().unwrap_or_default().to_string()}</td>
                                    <td>{r["user"]["email"].as_str().unwrap_or_default().to_string()}</td>
                                    <td>{crate::util::ago(r["created_at"].as_i64().unwrap_or(0))}</td>
                                    <td>{r["ip"].as_str().unwrap_or_default().to_string()}</td>
                                    <td class="actions">
                                        <button class="btn small primary" on:click=ev_fn(leptos::ev::click, move |_| get_code(format!("/admin/reset-requests/{}/approve", id.get_value())))>"Approve"</button>
                                        <button class="btn small" on:click=ev_fn(leptos::ev::click, move |_| {
                                            let path = format!("/admin/reset-requests/{}", id.get_value());
                                            spawn_local(async move { if let Err(e) = api::del(&path).await { s.error(e.msg) } load_reqs() });
                                        })>"Turn down"</button>
                                    </td>
                                </tr>
                            }
                        })}
                    </tbody>
                </table>
            </When>
            <table class="kv readonly fit">
                <thead><tr><th>"Name"</th><th>"Email"</th><th>"Role"</th><th></th></tr></thead>
                <tbody>
                    {each(move || users.get(), |u| (u.id.clone(), u.is_admin, u.name.clone()), move |u| view! {
                        {
                            let uid = StoredValue::new(u.id.clone());
                            let me = u.id == me_id;
                            let name2 = u.name.clone();
                            view! {
                                <tr>
                                    <td>{u.name.clone()}</td>
                                    <td>{u.email.clone()}</td>
                                    <td>{if u.is_admin { "Admin" } else { "Member" }}</td>
                                    <td class="actions">
                                        <button class="btn small" title="Make a short code to tell them; they choose a new password with it" on:click=ev_fn(leptos::ev::click, move |_| get_code(format!("/admin/users/{}/reset-code", uid.get_value())))>"Reset password"</button>
                                        <button class="btn small" on:click=ev_fn(leptos::ev::click, move |_| {
                                            let Some(p) = window().prompt_with_message(&format!("New password for {name2} (8+ characters):")).ok().flatten() else { return };
                                            let path = format!("/admin/users/{}", uid.get_value());
                                            spawn_local(async move {
                                                match api::put::<serde_json::Value>(&path, &serde_json::json!({ "password": p })).await {
                                                    Ok(_) => s.toast(if me { "Password changed. Your other sessions were signed out." } else { "Password reset. They were signed out everywhere and choose their own at next sign-in." }),
                                                    Err(e) => s.error(e.msg),
                                                }
                                            });
                                        })>"Set password"</button>
                                        <button class="btn small" title="For someone who lost the phone with their authenticator app" on:click=ev_fn(leptos::ev::click, move |_| {
                                            let path = format!("/admin/users/{}/2fa", uid.get_value());
                                            spawn_local(async move {
                                                match api::del(&path).await {
                                                    Ok(_) => s.toast("Two-step sign-in is off for them; their password alone signs in."),
                                                    Err(e) => s.error(e.msg),
                                                }
                                            });
                                        })>"Turn off two-step"</button>
                                        {(!me).then(|| view! {
                                            <button class="btn small" on:click=ev_fn(leptos::ev::click, move |_| {
                                                let path = format!("/admin/users/{}", uid.get_value());
                                                let body = serde_json::json!({ "is_admin": !u.is_admin });
                                                spawn_local(async move { if let Err(e) = api::put::<serde_json::Value>(&path, &body).await { s.error(e.msg) } load() });
                                            })>{if u.is_admin { "Remove admin" } else { "Make admin" }}</button>
                                            <button class="btn small danger" on:click=ev_fn(leptos::ev::click, move |_| {
                                                if !window().confirm_with_message("Delete this user? Their personal workspaces are deleted too.").unwrap_or(false) { return }
                                                let path = format!("/admin/users/{}", uid.get_value());
                                                spawn_local(async move { if let Err(e) = api::del(&path).await { s.error(e.msg) } load() });
                                            })>"Delete"</button>
                                        })}
                                    </td>
                                </tr>
                            }
                        }
                    })}
                </tbody>
            </table>
        </div>
    }
}

/// What the browser (or the desktop app) says about system notifications, in plain words.
fn notify_hint(state: &str) -> &'static str {
    match state {
        "granted" => "System notifications are allowed.",
        "denied" => "Blocked in this browser: allow notifications for this site in the browser's site settings.",
        "insecure" => "Browsers only allow them on https or localhost. The badge, the in-app message and the sound still work here; the desktop app notifies on any server.",
        "unsupported" => "This browser has no system notifications. The badge, the in-app message and the sound still work.",
        _ => "You are asked once to allow them.",
    }
}

#[component]
fn SettingsDialog() -> impl IntoView {
    let s = store();
    let settings = s.settings;
    let save = move |f: &dyn Fn(&mut Settings)| {
        settings.update(|st| f(st));
        api::ls_set("af.settings", &serde_json::to_string(&settings.get_untracked()).unwrap_or_default());
    };
    let is_admin = s.me.with_untracked(|m| m.as_ref().is_some_and(|m| m.user.is_admin));
    let notify_state = RwSignal::new(api::js_call("afNotifyState", &[]).as_string().unwrap_or_default());
    // the answer to the browser's permission question arrives later
    let asked = window_event_listener_untyped("af-notify-state", move |_| {
        notify_state.set(api::js_call("afNotifyState", &[]).as_string().unwrap_or_default());
    });
    on_cleanup(move || asked.remove());
    view! {
        <ModalHead title="Settings".into() />
        <div class="modal-body settings">
            <Appearance />
            <div class="sub-label">"REQUESTS"</div>
            <label class="setting">
                <span><b>"Autosave"</b><br /><span class="muted small">"Save changes to requests, collections and environments by themselves. Off: you save with Ctrl+S, like Postman."</span></span>
                <input type="checkbox" prop:checked=rx(move || settings.get().autosave) on:change=ev_fn(leptos::ev::change, move |ev| { let c = event_target_checked(&ev); save(&|st| st.autosave = c) }) />
            </label>
            <When when=rx(move || settings.get().autosave)>
                <label class="setting">
                    <span><b>"Autosave delay (seconds)"</b><br /><span class="muted small">"How long after your last change. Short keeps the team current; long means fewer saves while you type."</span></span>
                    <input type="number" min="0.5" max="600" step="0.5" class="num" prop:value=rx(move || (settings.get().autosave_ms as f64 / 1000.0).to_string())
                        on:change=ev_fn(leptos::ev::change, move |ev| {
                            let secs = event_target_value(&ev).parse::<f64>().unwrap_or(2.0);
                            let v = ((secs * 1000.0).round().max(0.0) as u64).clamp(AUTOSAVE_MIN_MS, AUTOSAVE_MAX_MS);
                            save(&|st| st.autosave_ms = v)
                        }) />
                </label>
            </When>
            <label class="setting">
                <span><b>"SSL certificate verification"</b><br /><span class="muted small">"Turn off to call internal servers with self-signed certificates."</span></span>
                <input type="checkbox" prop:checked=rx(move || !settings.get().insecure) on:change=ev_fn(leptos::ev::change, move |ev| { let c = event_target_checked(&ev); save(&|st| st.insecure = !c) }) />
            </label>
            <label class="setting">
                <span><b>"Request timeout (ms)"</b><br /><span class="muted small">"How long to wait for a response."</span></span>
                <input type="number" min="1000" step="1000" class="num" prop:value=rx(move || settings.get().timeout_ms.to_string())
                    on:change=ev_fn(leptos::ev::change, move |ev| { let v = event_target_value(&ev).parse().unwrap_or(60_000u64).max(1000); save(&|st| st.timeout_ms = v) }) />
            </label>
            <NetSettings />
            <When when=rx(move || is_admin || s.notices_on())>
                <div class="sub-label">"TEAM UPDATES"</div>
            </When>
            {is_admin.then(|| view! {
                <label class="setting">
                    <span><b>"Team updates on this server"</b><br /><span class="muted small">"A feed in every workspace where people tell the team what they changed, with a notification for everyone in it. For all users of this server; only admins see this switch."</span></span>
                    <input type="checkbox" prop:checked=rx(move || s.notices_on()) on:change=ev_fn(leptos::ev::change, move |ev| {
                        let on = event_target_checked(&ev);
                        spawn_local(async move {
                            match api::put::<serde_json::Value>("/admin/settings", &serde_json::json!({ "notices": on })).await {
                                Ok(_) => {
                                    s.on_server_settings(on);
                                    s.toast(if on { "Team updates are on: the bell at the top opens them" } else { "Team updates are off" });
                                }
                                Err(e) => s.error(e.msg),
                            }
                        });
                    }) />
                </label>
            })}
            <When when=rx(move || s.notices_on())>
                <label class="setting">
                    <span><b>"System notification"</b><br /><span class="muted small">"When a teammate posts while Apiferry is in the background. "{move || notify_hint(&notify_state.get())}</span></span>
                    <input type="checkbox" prop:checked=rx(move || settings.get().notify) on:change=ev_fn(leptos::ev::change, move |ev| {
                        let c = event_target_checked(&ev);
                        save(&|st| st.notify = c);
                        if c { api::js_call("afNotifyAsk", &[]); }
                    }) />
                </label>
                <label class="setting">
                    <span><b>"Sound"</b><br /><span class="muted small">"A short, quiet tone when a teammate posts."</span></span>
                    <input type="checkbox" prop:checked=rx(move || settings.get().sound) on:change=ev_fn(leptos::ev::change, move |ev| {
                        let c = event_target_checked(&ev);
                        save(&|st| st.sound = c);
                        if c { api::js_call("afBeep", &[]); }
                    }) />
                </label>
            </When>
            {api::is_desktop().then(|| view! {
                <div class="sub-label">"SERVER"</div>
                <p class="muted">{if api::is_local() {
                    view! { "Working on this computer: no server, everything is kept on this PC. Add or switch to a team server from the This computer menu at the top." }.into_any()
                } else {
                    view! { "Connected to " <code>{api::ls_get("af.server").unwrap_or_default()}</code> ". Switch to this computer or another server from the server menu at the top." }.into_any()
                }}</p>
            })}
{(is_admin && !api::is_local()).then(|| view! { <crate::signin::SigninAdmin /> })}
            {(is_admin && !api::is_local()).then(|| view! { <crate::signin::GitBackupAdmin /> })}
            {(is_admin && !api::is_local()).then(|| view! { <AiToolsAdmin /> })}
            <ApiTokens />
            <div class="sub-label">"ACCOUNT"</div>
            <p class="muted"><button class="link" on:click=ev_fn(leptos::ev::click, move |_| s.modal.set(Some(Modal::Account)))>"Change your name or password"</button></p>
            <p class="muted small">{format!("Apiferry {} · ", env!("CARGO_PKG_VERSION"))}
                <a href="https://buymeacoffee.com/njmsaikat" target="_blank" rel="noopener">"☕ Buy me a coffee"</a></p>
        </div>
    }
}

/// Theme, glow and opening animation. All stored per browser (localStorage), applied instantly.
#[component]
fn Appearance() -> impl IntoView {
    let theme = expect_context::<RwSignal<String>>();
    // (id, label, [bg, panel, accent, send])
    const THEMES: &[(&str, &str, [&str; 4])] = &[
        ("system", "System", ["#212121", "#ffffff", "#22c7e0", "#097bed"]),
        ("dark", "Dark", ["#212121", "#2f2f2f", "#22c7e0", "#097bed"]),
        ("light", "Light", ["#ffffff", "#f2f2f2", "#0e8fa8", "#097bed"]),
        ("midnight", "Midnight", ["#0b1020", "#141d33", "#22d3ee", "#7c5cff"]),
        ("harbor", "Harbor", ["#0d1b1e", "#14292e", "#2dd4bf", "#0e9fd8"]),
        ("paper", "Paper", ["#fbf8f1", "#f1ebdd", "#0f766e", "#2563eb"]),
        ("contrast", "High contrast", ["#000000", "#141414", "#ffd400", "#1d8cff"]),
    ];
    // Decoration is opt-in: both are off unless switched on here.
    let flag = |key: &'static str, off: &'static str| {
        let sig = RwSignal::new(api::ls_get(key).as_deref() == Some("on"));
        let set = move |on: bool| {
            let v = if on { "on" } else { off };
            api::ls_set(key, v);
            if let Some(el) = document().document_element() {
                let _ = el.set_attribute(&format!("data-{}", key.trim_start_matches("af.")), v);
            }
            sig.set(on);
        };
        (sig, set)
    };
    let (glow, set_glow) = flag("af.glow", "off");
    let (intro, set_intro) = flag("af.intro", "auto");
    view! {
        <div class="sub-label">"APPEARANCE"</div>
        <div class="themes">
            {THEMES.iter().map(|(id, label, c)| {
                let id = *id;
                view! {
                    <button class="theme-chip" class:on=rx(move || theme.get() == id) on:click=ev_fn(leptos::ev::click, move |_| { api::ls_set("af.theme", id); theme.set(id.into()) })>
                        <div class="sw">{c.iter().map(|c| view! { <i style=format!("background:{c}")></i> }).collect_view()}</div>
                        {*label}
                    </button>
                }
            }).collect_view()}
        </div>
        <label class="setting">
            <span><b>"Glow effects"</b><br /><span class="muted small">"Soft highlights on Send, the active tab, focus and methods. Off by default: shadows make every repaint a little heavier."</span></span>
            <input type="checkbox" prop:checked=rx(move || glow.get()) on:change=ev_fn(leptos::ev::change, move |ev| set_glow(event_target_checked(&ev))) />
        </label>
        <label class="setting">
            <span><b>"Opening animation"</b><br /><span class="muted small">"Play the ferry intro on every start (about a second; click to skip). Off: it only shows when loading is slow."</span></span>
            <input type="checkbox" prop:checked=rx(move || intro.get()) on:change=ev_fn(leptos::ev::change, move |ev| set_intro(event_target_checked(&ev))) />
        </label>
    }
}

const AI_TOOLS: [(&str, &str); 10] = [
    ("Claude Code", "Run this in a terminal. It works in every project, in the terminal and in VS Code."),
    ("Gemini CLI", "Run this in a terminal."),
    ("OpenAI Codex CLI", "Add this to ~/.codex/config.toml."),
    ("Cursor", "Add this to ~/.cursor/mcp.json."),
    ("VS Code (Copilot)", "Add this to .vscode/mcp.json in your project."),
    ("Windsurf", "Add this to ~/.codeium/windsurf/mcp_config.json."),
    ("Cline", "Cline → MCP Servers → Configure, then add this."),
    ("Zed", "Add this to your Zed settings file."),
    ("LM Studio", "Program → Install → Edit mcp.json, then add this."),
    ("Other tool", "Add this as a command in the tool's MCP settings (needs Node.js)."),
];

/// The text to paste into `tool`'s settings (or terminal) to connect it to this server.
fn mcp_setup(tool: &str, base: &str, token: &str) -> String {
    let url = format!("{}/mcp", base.trim_end_matches('/'));
    let auth = format!("Bearer {token}");
    let json = |shape: &str| shape.replace("URL", &url).replace("AUTH", &auth);
    match tool {
        "Claude Code" => format!("claude mcp add --scope user --transport http apiferry {url} --header \"Authorization: {auth}\""),
        "Gemini CLI" => format!("gemini mcp add --transport http --header \"Authorization: {auth}\" apiferry {url}"),
        "OpenAI Codex CLI" => format!("# ~/.codex/config.toml\n[mcp_servers.apiferry]\nurl = \"{url}\"\nhttp_headers = {{ \"Authorization\" = \"{auth}\" }}\n"),
        "Cursor" | "LM Studio" => json(r#"{"mcpServers":{"apiferry":{"url":"URL","headers":{"Authorization":"AUTH"}}}}"#),
        "VS Code (Copilot)" => json(r#"{"servers":{"apiferry":{"type":"http","url":"URL","headers":{"Authorization":"AUTH"}}}}"#),
        "Windsurf" => json(r#"{"mcpServers":{"apiferry":{"serverUrl":"URL","headers":{"Authorization":"AUTH"}}}}"#),
        "Cline" => json(r#"{"mcpServers":{"apiferry":{"type":"streamableHttp","url":"URL","headers":{"Authorization":"AUTH"}}}}"#),
        "Zed" => json(r#""context_servers": {"apiferry": {"url":"URL","headers":{"Authorization":"AUTH"}}}"#),
        _ => format!("npx -y mcp-remote {url} --header \"Authorization:{auth}\""),
    }
}

/// Personal API tokens: connect an AI tool (guided) or make a plain token for scripts.
#[component]
fn ApiTokens() -> impl IntoView {
    let s = store();
    let tokens = s.tokens;
    let name = RwSignal::new("Claude".to_string());
    let pick = RwSignal::new(None::<usize>);
    let script = RwSignal::new(false);
    // (text to show, token name, tool name; empty for a script token)
    let fresh = RwSignal::new(None::<(String, String, String)>);
    let load = move || s.load_tokens();
    load();
    let share = api::share_origin();
    // while the new token has no tool: look again every 5 s, for 10 minutes at most
    let watch = move |tname: String| {
        let n = std::rc::Rc::new(std::cell::Cell::new(0u32));
        let h = std::rc::Rc::new(std::cell::Cell::new(None::<IntervalHandle>));
        let (n2, h2) = (n.clone(), h.clone());
        h.set(set_interval_with_handle(move || {
            n2.set(n2.get() + 1);
            let still = fresh.try_get_untracked().flatten().is_some_and(|f| f.1 == tname);
            let done = tokens.try_with_untracked(|t| t.iter().any(|x| x["name"] == tname.as_str() && x["clients"].as_array().is_some_and(|c| !c.is_empty()))).unwrap_or(true);
            if !still || done || n2.get() >= 120 {
                if let Some(h) = h2.take() { h.clear() }
            } else {
                s.load_tokens();
            }
        }, std::time::Duration::from_secs(5)).ok());
    };
    let create = move |tname: String, tool: Option<&'static str>| {
        let body = serde_json::json!({ "name": tname.clone() });
        spawn_local(async move {
            match api::post::<serde_json::Value>("/tokens", &body).await {
                Ok(v) => {
                    let t = v.get("token").and_then(|t| t.as_str()).unwrap_or("").to_string();
                    let (text, tool) = match tool { Some(k) => (mcp_setup(k, &share.get_untracked(), &t), k.to_string()), None => (t, String::new()) };
                    fresh.set(Some((text, tname.clone(), tool)));
                    load();
                    watch(tname);
                }
                Err(e) => s.error(e.msg),
            }
        });
    };
    let unique = move |base: &str| {
        tokens.with_untracked(|t| {
            let has = |n: &str| t.iter().any(|x| x["name"] == n);
            let mut n = base.to_string();
            let mut i = 2;
            while has(&n) { n = format!("{base} {i}"); i += 1 }
            n
        })
    };
    view! {
        <div class="sub-label" id="ai-connect">"AI / MCP · API TOKENS"</div>
        <p class="muted small">"Connect Claude or another MCP client: it can read and build your collections, import API docs and send requests, with your permissions. Changes sync to your team live."</p>
        <When when=rx(move || !script.get())>
            <div class="chips">
                {AI_TOOLS.iter().enumerate().map(|(i, (k, _))| view! {
                    <button class="btn small" class:primary=rx(move || pick.get() == Some(i)) on:click=ev_fn(leptos::ev::click, move |_| { pick.set(Some(i)); fresh.set(None) })>{*k}</button>
                }).collect_view()}
            </div>
            {move || pick.get().map(|i| {
                let (k, hint) = AI_TOOLS[i];
                view! {
                    <p class="muted small">{hint}</p>
                    <When when=rx(move || fresh.with(|f| f.is_none()))>
                        <button class="btn primary" on:click=ev_fn(leptos::ev::click, move |_| create(unique(k), Some(k)))>"Create token and show setup"</button>
                    </When>
                }
            })}
            <p class="muted small"><button class="link" on:click=ev_fn(leptos::ev::click, move |_| { script.set(true); fresh.set(None) })>"Create a token for a script instead"</button></p>
        </When>
        <When when=rx(move || script.get())>
            <form class="inline" on:submit=ev_fn(leptos::ev::submit, move |ev| {
                ev.prevent_default();
                create(name.get_untracked(), None);
            })>
                <input required placeholder="Token name" prop:value=rx(move || name.get()) on:input=ev_fn(leptos::ev::input, move |ev| name.set(event_target_value(&ev))) />
                <button class="btn" type="submit">"Create token"</button>
            </form>
            <p class="muted small"><button class="link" on:click=ev_fn(leptos::ev::click, move |_| { script.set(false); fresh.set(None) })>"Connect an AI tool instead"</button></p>
        </When>
        {move || fresh.get().map(|(text, tname, tool)| {
            let t2 = text.clone();
            let json = text.starts_with('{') || text.starts_with('"');
            let tn = tname.clone();
            let status = move || {
                let c = tokens.with(|t| t.iter().find(|x| x["name"] == tn.as_str()).and_then(|x| x["clients"].as_array().and_then(|c| c.first().cloned())));
                match c {
                    Some(c) => view! { <p><i class="dot green"></i>{format!("Connected: {}", crate::util::tool_label(&c))}" "<button class="btn small" on:click=ev_fn(leptos::ev::click, move |_| fresh.set(None))>"Done"</button></p> }.into_any(),
                    None => view! { <p class="muted"><i class="dot idle"></i>{format!("Waiting for {} to connect… Restart it if it was open (in VS Code: reload the window).", if tool.is_empty() { "your tool" } else { tool.as_str() })}</p> }.into_any(),
                }
            };
            view! {
                <p class="hint">"Copy it now: it won't be shown again."</p>
                <div class="inline invite-link">
                    <textarea readonly rows="4" class="wide code-font" prop:value=text.clone() on:focus=ev_fn(leptos::ev::focus, move |ev| { let i: web_sys::HtmlTextAreaElement = event_target(&ev); i.select() })></textarea>
                    <button class="btn" on:click=ev_fn(leptos::ev::click, move |_| { let l = t2.clone(); spawn_local(async move { if api::copy_text(l).await { store().toast("Copied") } }) })>"Copy"</button>
                </div>
                {json.then(|| view! { <p class="faint">"If the file already lists other servers, add only the apiferry part."</p> })}
                {(!tname.is_empty() && !script.get_untracked()).then_some(status)}
            }
        })}
        <When when=rx(move || tokens.with(|t| !t.is_empty()))>
            <table class="kv readonly">
                <thead><tr><th>"Name"</th><th>"Last used"</th><th></th></tr></thead>
                <tbody>
                    {move || tokens.get().into_iter().map(|t| {
                        let id = t.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string();
                        let used = t.get("last_used").and_then(|x| x.as_i64()).unwrap_or(0);
                        let clients = t["clients"].as_array().cloned().unwrap_or_default();
                        view! {
                            <tr>
                                <td>{t.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string()}
                                    {if clients.is_empty() { view! { <span class="ai-tools faint">"not used by an AI tool"</span> }.into_any() } else {
                                        clients.into_iter().map(|c| { let a = c["seen_ago"].as_i64().unwrap_or(i64::MAX); view! { <span class="ai-tools"><i class=if a < 300 { "dot green" } else { "dot idle" }></i>{format!("{} · {}", crate::util::tool_label(&c), crate::util::age_short(a))}</span> } }).collect_view().into_any()
                                    }}
                                </td>
                                <td>{if used == 0 { "never".to_string() } else { crate::util::ago(used) }}</td>
                                <td><button class="btn small danger" on:click=ev_fn(leptos::ev::click, move |_| {
                                    let id = id.clone();
                                    spawn_local(async move { match api::del(&format!("/tokens/{id}")).await { Ok(_) => load(), Err(e) => s.error(e.msg) } });
                                })>"Revoke"</button></td>
                            </tr>
                        }
                    }).collect_view()}
                </tbody>
            </table>
        </When>
    }
}

/// Server admins: every AI tool in use on this server, with a way to revoke its token.
#[component]
fn AiToolsAdmin() -> impl IntoView {
    let s = store();
    let rows = RwSignal::new(Vec::<serde_json::Value>::new());
    let filter = RwSignal::new(0u8); // 0 active, 1 today, 2 all
    let load = move || spawn_local(async move {
        if let Ok(v) = api::get::<Vec<serde_json::Value>>("/admin/ai-tools").await {
            // open on the first filter that has something in it
            let n = |l: i64| v.iter().filter(|x| x["seen_ago"].as_i64().unwrap_or(i64::MAX) < l).count();
            if n(300) == 0 { filter.set(if n(86400) > 0 { 1 } else { 2 }) }
            rows.set(v)
        }
    });
    load();
    let age = |r: &serde_json::Value| r["seen_ago"].as_i64().unwrap_or(i64::MAX);
    let limit = |f: u8| match f { 0 => 300, 1 => 86400, _ => i64::MAX };
    let count = move |f: u8| rows.with(|r| r.iter().filter(|x| age(x) < limit(f)).count());
    view! {
        <div class="sub-label">"AI TOOLS IN USE"</div>
        <div class="inline">
            {[(0u8, "Active now"), (1, "Today"), (2, "All")].map(|(f, l)| view! {
                <button class="btn small" class:primary=rx(move || filter.get() == f) on:click=ev_fn(leptos::ev::click, move |_| filter.set(f))>{move || format!("{l} {}", count(f))}</button>
            })}
        </div>
        <table class="kv readonly">
            <thead><tr><th>"Member"</th><th>"Tool"</th><th>"Token"</th><th>"Last active"</th><th></th></tr></thead>
            <tbody>
                {move || rows.get().into_iter().filter(|r| age(r) < limit(filter.get())).map(|r| {
                    let a = age(&r);
                    let user = r["user_name"].as_str().unwrap_or("").to_string();
                    let tname = r["token_name"].as_str().unwrap_or("").to_string();
                    let tid = r["token_id"].as_str().unwrap_or("").to_string();
                    let (u2, t2) = (user.clone(), tname.clone());
                    view! {
                        <tr>
                            <td>{user}</td>
                            <td><i class=if a < 300 { "dot green" } else { "dot idle" }></i>{crate::util::tool_label(&r)}</td>
                            <td>{tname}</td>
                            <td>{crate::util::age_short(a)}</td>
                            <td><button class="btn small danger" on:click=ev_fn(leptos::ev::click, move |_| {
                                if !window().confirm_with_message(&format!("Revoke {u2}'s token '{t2}'? The AI tools using it stop working.")).unwrap_or(false) { return }
                                let tid = tid.clone();
                                spawn_local(async move { match api::del(&format!("/admin/tokens/{tid}")).await { Ok(_) => { load(); s.load_tokens() } Err(e) => s.error(e.msg) } });
                            })>"Revoke"</button></td>
                        </tr>
                    }
                }).collect_view()}
            </tbody>
        </table>
        {move || (count(filter.get()) == 0).then(|| view! { <p class="muted small">{if rows.with(|r| r.is_empty()) { "Nobody has connected an AI tool yet." } else { "None in this period." }}</p> })}
    }
}

#[component]
fn ShortcutsDialog() -> impl IntoView {
    let rows = [
        ("Send request", "Ctrl / ⌘ + Enter"),
        ("Save request", "Ctrl / ⌘ + S"),
        ("New tab", "Ctrl + T (desktop) · Alt + T (web)"),
        ("Close tab", "Ctrl + W (desktop) · Alt + W (web)"),
        ("Save as", "Ctrl / ⌘ + Shift + S"),
        ("Focus URL", "Ctrl / ⌘ + L"),
        ("New request", "Ctrl + N (desktop)"),
        ("Next / previous tab", "Ctrl + Tab / Ctrl + Shift + Tab (desktop)"),
        ("Import", "Ctrl / ⌘ + O"),
        ("Search", "Ctrl / ⌘ + K"),
        ("Settings", "Ctrl / ⌘ + ,"),
        ("Find in response", "Ctrl / ⌘ + F"),
        ("Console", "Ctrl / ⌘ + Alt + C"),
        ("Two-pane view", "Ctrl / ⌘ + Alt + V"),
        ("Show / hide sidebar", "Ctrl / ⌘ + \\"),
        ("Keyboard shortcuts", "Ctrl / ⌘ + /"),
        ("Close dialog / menu", "Esc"),
        ("Open request permanently", "Double-click"),
    ];
    view! {
        <ModalHead title="Keyboard shortcuts".into() />
        <div class="modal-body">
            <table class="kv readonly">
                <tbody>{rows.iter().map(|(a, b)| view! { <tr><td>{*a}</td><td><kbd>{*b}</kbd></td></tr> }).collect_view()}</tbody>
            </table>
        </div>
    }
}

#[allow(dead_code)]
fn _cast(e: web_sys::EventTarget) -> Option<web_sys::HtmlInputElement> {
    e.dyn_into().ok()
}

/// Code snippet (Postman's `</>`): the request as it would be sent, in another language.
#[component]
fn CodeDialog(tab: u64) -> impl IntoView {
    use apiferry_core::snippet::{generate, LANGS};
    let s = store();
    let lang = RwSignal::new(api::ls_get("af.snippet").unwrap_or_else(|| "curl".into()));
    let req = s.tabs.with_untracked(|ts| ts.iter().find(|t| t.key == tab).copied()).map(|t| s.built_request(&t));
    let code = Memo::new(move |_| req.as_ref().map(|r| generate(&lang.get(), r)).unwrap_or_default());
    view! {
        <ModalHead title="Code snippet".into() />
        <div class="modal-body code-dialog">
            <div class="inline">
                <select prop:value=rx(move || lang.get()) on:change=ev_fn(leptos::ev::change, move |ev| {
                    let v = event_target_value(&ev);
                    api::ls_set("af.snippet", &v);
                    lang.set(v);
                })>
                    {LANGS.iter().map(|(id, label)| view! { <option value=*id>{*label}</option> }).collect_view()}
                </select>
                <span class="spacer"></span>
                <button class="btn primary" on:click=ev_fn(leptos::ev::click, move |_| {
                    let text = code.get_untracked();
                    spawn_local(async move {
                        if api::copy_text(text).await { s.toast("Copied to clipboard") } else { s.error("Could not copy: the browser blocked clipboard access.") }
                    });
                })>"Copy snippet"</button>
            </div>
            <pre class="snippet">{move || code.get()}</pre>
            <p class="muted small">"Variables are filled in with their current values, and the request's auth is included."</p>
        </div>
    }
}

/// Manage Cookies, as in Postman: the jar per domain; delete one, a domain's, or add one.
#[component]
fn CookiesDialog() -> impl IntoView {
    use crate::cookies::{all, save, Cookie};
    let list = RwSignal::new(all());
    let domain = RwSignal::new(String::new());
    let name = RwSignal::new(String::new());
    let value = RwSignal::new(String::new());
    let set = move |l: Vec<Cookie>| { save(&l); list.set(l) };
    let add = move || {
        let (d, n) = (domain.get_untracked().trim().trim_start_matches('.').to_ascii_lowercase(), name.get_untracked().trim().to_string());
        if d.is_empty() || n.is_empty() {
            return store().error("Enter a domain and a cookie name.");
        }
        let mut l = list.get_untracked();
        l.retain(|c| !(c.domain == d && c.name == n && c.path == "/"));
        l.push(Cookie { domain: d, path: "/".into(), name: n, value: value.get_untracked(), expires: None, secure: false, http_only: false, host_only: false });
        set(l);
        name.set(String::new());
        value.set(String::new());
    };
    view! {
        <ModalHead title="Manage Cookies".into() />
        <div class="modal-body cookies">
            <form class="inline cookie-add" on:submit=ev_fn(leptos::ev::submit, move |ev| { ev.prevent_default(); add() })>
                <input placeholder="Domain, e.g. api.example.com" prop:value=rx(move || domain.get()) on:input=ev_fn(leptos::ev::input, move |ev| domain.set(event_target_value(&ev))) />
                <input placeholder="Name" prop:value=rx(move || name.get()) on:input=ev_fn(leptos::ev::input, move |ev| name.set(event_target_value(&ev))) />
                <input placeholder="Value" prop:value=rx(move || value.get()) on:input=ev_fn(leptos::ev::input, move |ev| value.set(event_target_value(&ev))) />
                <button class="btn primary" type="submit">"Add"</button>
            </form>
            {move || {
                let l = list.get();
                if l.is_empty() {
                    return view! { <p class="muted small">"No cookies yet. Cookies a response sets are kept here and sent with later requests to the same domain."</p> }.into_any();
                }
                let mut domains: Vec<String> = l.iter().map(|c| c.domain.clone()).collect();
                crate::util::sort_with(&mut domains, |a, b| a.cmp(b));
                domains.dedup();
                domains.into_iter().map(|d| {
                    let d2 = d.clone();
                    let cookies: Vec<Cookie> = l.iter().filter(|c| c.domain == d).cloned().collect();
                    view! {
                        <div class="cookie-domain">
                            <div class="cookie-dh"><b>{d.clone()}</b><span class="muted small">{format!("{} cookie{}", cookies.len(), if cookies.len() == 1 { "" } else { "s" })}</span>
                                <span class="spacer"></span>
                                <button class="link small danger" on:click=ev_fn(leptos::ev::click, move |_| set(list.get_untracked().into_iter().filter(|c| c.domain != d2).collect()))>"Clear all"</button></div>
                            <div class="chips">
                                {cookies.into_iter().map(|c| {
                                    let key = (c.domain.clone(), c.path.clone(), c.name.clone());
                                    let title = format!("{}={}; Path={}{}{}", c.name, c.value, c.path, if c.secure { "; Secure" } else { "" }, if c.http_only { "; HttpOnly" } else { "" });
                                    view! {
                                        <span class="chip" title=title>{c.name}
                                            <button class="x" title="Delete" on:click=ev_fn(leptos::ev::click, move |_| set(list.get_untracked().into_iter().filter(|x| (x.domain.clone(), x.path.clone(), x.name.clone()) != key).collect()))>"×"</button>
                                        </span>
                                    }
                                }).collect_view()}
                            </div>
                        </div>
                    }
                }).collect_view().into_any()
            }}
        </div>
    }
}

/// Globals: the lowest-priority variables, for every request in this workspace. Kept in this
/// browser (like Postman's current values), so a token here is never shared.
#[component]
fn GlobalsDialog(vault: bool) -> impl IntoView {
    let s = store();
    let rows = RwSignal::new(if vault { s.vault() } else { s.globals() });
    view! {
        <ModalHead title=(if vault { "Vault" } else { "Globals" }).into() />
        <div class="modal-body">
            <p class="muted small">{if vault {
                "Secrets for your own use: {{vault:name}} in requests, pm.vault.get(\"name\") in scripts. Kept in this browser only: never saved to the server, never shared, never exported."
            } else {
                "Used as {{name}} in every request of this workspace and by pm.globals in scripts. Environment and collection variables with the same name win. Kept in this browser only."
            }}</p>
            <KvTable rows=Signal::derive(move || rows.get()) on_change=Callback::new(move |v: Vec<KV>| { let k: Vec<KV> = v.iter().filter(|k| !k.is_blank()).cloned().collect(); if vault { s.set_vault(&k) } else { s.set_globals(&k) }; rows.set(v) }) key_label=if vault { "Secret" } else { "Variable" } description=false />
        </div>
    }
}

/// Reads a picked text file (a PEM certificate or key) into a callback.
fn pick_text(on: impl Fn(String) + 'static + Copy) -> impl Fn(leptos::ev::Event) + 'static + Copy {
    move |ev: leptos::ev::Event| {
        let el: web_sys::HtmlInputElement = event_target(&ev);
        let Some(f) = el.files().and_then(|l| l.get(0)) else { return };
        el.set_value("");
        leptos::task::spawn_local(async move {
            if let Ok(v) = wasm_bindgen_futures::JsFuture::from(f.text()).await {
                on(v.as_string().unwrap_or_default());
            }
        });
    }
}

/// Postman's Settings > Proxy and Certificates. Kept on this device only.
#[component]
fn NetSettings() -> impl IntoView {
    let s = store();
    let settings = s.settings;
    let save = move |f: &dyn Fn(&mut Settings)| {
        settings.update(|st| f(st));
        api::ls_set("af.settings", &serde_json::to_string(&settings.get_untracked()).unwrap_or_default());
    };
    let mode = move || match settings.with(|st| st.proxy.trim().to_string()).as_str() {
        "" => "system",
        "none" => "none",
        _ => "custom",
    };
    let custom = RwSignal::new(settings.with_untracked(|st| if st.proxy == "none" { String::new() } else { st.proxy.clone() }));
    let set_mode = move |m: String| {
        let v = match m.as_str() { "system" => String::new(), "none" => "none".into(), _ => { let c = custom.get_untracked(); if c.trim().is_empty() { "http://".into() } else { c } } };
        save(&|st| st.proxy = v.clone());
    };
    let via_server = !api::is_desktop() || !api::is_local();
    let ca_pick = pick_text(move |t| save(&|st| st.ca_pem = t.clone()));
    view! {
        <div class="sub-label">"PROXY"</div>
        <label class="setting">
            <span><b>"Proxy"</b><br /><span class="muted small">{if via_server {
                "Used by whatever sends your requests: the desktop app, or the Apiferry server for the web app."
            } else { "Used for every request this app sends." }}</span></span>
            <select prop:value=mode on:change=ev_fn(leptos::ev::change, move |ev| set_mode(event_target_value(&ev)))>
                <option value="system">"System proxy (HTTP_PROXY / HTTPS_PROXY)"</option>
                <option value="none">"No proxy"</option>
                <option value="custom">"Custom proxy"</option>
            </select>
        </label>
        <When when=rx(move || mode() == "custom")>
            <div class="net-rows">
                <label class="field"><span>"Proxy URL"</span>
                    <input spellcheck="false" placeholder="http://user:password@proxy.local:3128" prop:value=rx(move || custom.get())
                        on:change=ev_fn(leptos::ev::change, move |ev| { let v = event_target_value(&ev); custom.set(v.clone()); save(&|st| st.proxy = if v.trim().is_empty() { "http://".into() } else { v.trim().to_string() }) }) /></label>
                <label class="field"><span>"Bypass proxy for"</span>
                    <input spellcheck="false" placeholder="localhost,127.0.0.1,.corp.local" prop:value=rx(move || settings.with(|st| st.no_proxy.clone()))
                        on:change=ev_fn(leptos::ev::change, move |ev| { let v = event_target_value(&ev); save(&|st| st.no_proxy = v.clone()) }) /></label>
            </div>
        </When>
        <div class="sub-label">"CERTIFICATES"</div>
        <label class="setting">
            <span><b>"CA certificates"</b><br /><span class="muted small">"Trust servers signed by your own certificate authority (a PEM file). The usual public CAs stay trusted."</span></span>
            <span class="inline">
                <span class="muted small">{move || if settings.with(|st| st.ca_pem.trim().is_empty()) { "None".to_string() } else { format!("{} certificate(s)", settings.with(|st| st.ca_pem.matches("BEGIN CERTIFICATE").count())) }}</span>
                <label class="btn small">"Select File"<input type="file" accept=".pem,.crt,.cer" style="display:none" on:change=ev_fn(leptos::ev::change, ca_pick) /></label>
                <When when=rx(move || settings.with(|st| !st.ca_pem.is_empty()))>
                    <button class="btn small" on:click=ev_fn(leptos::ev::click, move |_| save(&|st| st.ca_pem.clear()))>"Remove"</button>
                </When>
            </span>
        </label>
        <div class="setting col">
            <span><b>"Client certificates"</b><br /><span class="muted small">"Sent to servers that ask for one (mutual TLS), chosen by host. PEM certificate and private key."
                {via_server.then_some(" With the web app they are sent to the Apiferry server with each request to that host.")}</span></span>
            <table class="kv certs">
                <thead><tr><th>"Host"</th><th>"Certificate"</th><th>"Key"</th><th class="x"></th></tr></thead>
                <tbody>
                    {move || settings.with(|st| st.certs.clone()).into_iter().enumerate().map(|(i, c)| {
                        let cert_pick = pick_text(move |t| save(&|st| if let Some(c) = st.certs.get_mut(i) { c.cert = t.clone() }));
                        let key_pick = pick_text(move |t| save(&|st| if let Some(c) = st.certs.get_mut(i) { c.key = t.clone() }));
                        view! {
                            <tr>
                                <td><input class="cell" spellcheck="false" placeholder="api.corp.local:8443" prop:value=c.host.clone()
                                    on:change=ev_fn(leptos::ev::change, move |ev| { let v = event_target_value(&ev); save(&|st| if let Some(c) = st.certs.get_mut(i) { c.host = v.trim().to_string() }) }) /></td>
                                <td><label class="btn small">{if c.cert.is_empty() { "Select File" } else { "Loaded, change" }}<input type="file" accept=".pem,.crt,.cer" style="display:none" on:change=ev_fn(leptos::ev::change, cert_pick) /></label></td>
                                <td><label class="btn small">{if c.key.is_empty() { "Select File" } else { "Loaded, change" }}<input type="file" accept=".pem,.key" style="display:none" on:change=ev_fn(leptos::ev::change, key_pick) /></label></td>
                                <td class="x"><button class="icon-btn del" title="Remove" on:click=ev_fn(leptos::ev::click, move |_| save(&|st| { if i < st.certs.len() { st.certs.remove(i); } }))>"×"</button></td>
                            </tr>
                        }
                    }).collect_view()}
                </tbody>
            </table>
            <button class="btn small" on:click=ev_fn(leptos::ev::click, move |_| save(&|st| st.certs.push(Default::default())))>"Add Certificate"</button>
        </div>
    }
}
