//! Dialogs: New, Import, Rename, Confirm, Save As, Team members, Users (admin), Settings.
use crate::api;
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
            let wide = matches!(m, Modal::Team | Modal::Users | Modal::Import | Modal::SaveAs { .. });
            // dialogs that are about typing a name: cursor in the field, text selected (like Postman)
            let focus_first = matches!(m, Modal::NewTeam | Modal::Rename { .. } | Modal::SaveAs { .. });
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
                <div class="modal-backdrop" on:mousedown=move |ev| {
                    // close when clicking the backdrop itself
                    if ev.target() == ev.current_target() { s.modal.set(None) }
                }>
                    <div class="modal" class:wide=wide node_ref=el>
                        {match m {
                            Modal::NewMenu => view! { <NewMenu /> }.into_any(),
                            Modal::Import => view! { <ImportDialog /> }.into_any(),
                            Modal::Rename { kind, id, name } => view! { <RenameDialog kind=kind id=id name=name /> }.into_any(),
                            Modal::Confirm { title, body, action } => view! { <ConfirmDialog title=title body=body action=action /> }.into_any(),
                            Modal::SaveAs { tab } => view! { <SaveAsDialog tab=tab /> }.into_any(),
                            Modal::Team => view! { <TeamDialog /> }.into_any(),
                            Modal::NewTeam => view! { <NewTeamDialog /> }.into_any(),
                            Modal::Users => view! { <UsersDialog /> }.into_any(),
                            Modal::Settings => view! { <SettingsDialog /> }.into_any(),
                            Modal::Shortcuts => view! { <ShortcutsDialog /> }.into_any(),
                        }}
                    </div>
                </div>
            }
        })}
    }
}

fn close() {
    store().modal.set(None);
}

#[component]
fn ModalHead(title: String) -> impl IntoView {
    view! {
        <div class="modal-head">
            <h3>{title}</h3>
            <button class="icon-btn" on:click=move |_| close()>"×"</button>
        </div>
    }
}

#[component]
fn NewMenu() -> impl IntoView {
    let s = store();
    let tile = move |ico: &'static str, title: &'static str, desc: &'static str, f: Callback<()>| {
        view! {
            <button class="tile" on:click=move |_| { close(); f.run(()) }>
                <span class="tile-ico">{ico}</span>
                <span><b>{title}</b><br /><span class="muted small">{desc}</span></span>
            </button>
        }
    };
    view! {
        <ModalHead title="Create New".into() />
        <div class="modal-body new-grid">
            {tile("⇄", "HTTP Request", "Create a basic HTTP request", Callback::new(move |_| s.new_request_tab(RequestData::default(), "Untitled Request")))}
            {tile("📁", "Collection", "Save your requests in a collection", Callback::new(move |_| s.create_collection("New Collection")))}
            {tile("🌐", "Environment", "Save values you use often in variables", Callback::new(move |_| s.create_env()))}
            {tile("⇪", "Import", "Postman, Insomnia, Hoppscotch, OpenAPI", Callback::new(move |_| s.modal.set(Some(Modal::Import))))}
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
        let Some(tid) = s.team_id.get_untracked() else { return };
        busy.set(true);
        spawn_local(async move {
            let mut out = vec![];
            for (name, t, link) in texts {
                let res = if link {
                    api::post::<serde_json::Value>(&format!("/teams/{tid}/import-url"), &serde_json::json!({ "url": t.trim() })).await
                } else {
                    api::post::<serde_json::Value>(&format!("/teams/{tid}/import"), &serde_json::json!({ "text": t })).await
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
            on:dragover=move |ev| { ev.prevent_default(); over.set(true) }
            on:drop=move |ev: leptos::ev::DragEvent| {
                ev.prevent_default();
                over.set(false);
                if let Some(files) = ev.data_transfer().and_then(|d| d.files()) { if files.length() > 0 { read_files(files) } }
            }>
            <div class="dropzone" class:over=move || over.get() on:dragleave=move |_| over.set(false)>
                <p><b>"Drop anywhere to import"</b></p>
                <p class="muted small">"Postman collections & environments (v2.0 / v2.1, data dumps), Insomnia v4 JSON, Hoppscotch, OpenAPI 3 / Swagger 2 (JSON or YAML). From Apidog, export as Postman or OpenAPI."</p>
                <label class="btn">
                    "Choose files"
                    <input type="file" multiple accept=".json,.yaml,.yml,application/json,application/yaml" style="display:none"
                        on:change=move |ev| {
                            let input: web_sys::HtmlInputElement = event_target(&ev);
                            if let Some(files) = input.files() { read_files(files) }
                        } />
                </label>
            </div>
            <div class="sub-label">"…or paste raw text or a link"</div>
            <textarea class="code short" placeholder="Paste raw text, or a link: an OpenAPI / Swagger spec URL, a Swagger UI or ReDoc docs page, a Postman collection link"
                prop:value=move || text.get() on:input=move |ev| text.set(event_target_value(&ev))></textarea>
            <div class="results">
                {move || results.get().into_iter().map(|(r, ok)| view! { <div class:ok=ok class:bad=!ok>{r}</div> }).collect_view()}
            </div>
        </div>
        <div class="modal-foot">
            <span class="muted small">{move || if busy.get() { "Importing…" } else { "" }}</span>
            <span class="spacer"></span>
            <button class="btn" on:click=move |_| close()>"Close"</button>
            <button class="btn primary" disabled=move || busy.get() || text.with(|t| t.trim().is_empty())
                on:click=move |_| {
                    let t = text.get_untracked();
                    let link = is_link(&t);
                    run(vec![(if link { t.trim().to_string() } else { "Pasted text".into() }, t, link)])
                }>"Import"</button>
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
        <form class="modal-body" on:submit=move |ev| { ev.prevent_default(); go() }>
            <input node_ref=input class="wide" prop:value=move || value.get() on:input=move |ev| value.set(event_target_value(&ev)) />
        </form>
        <div class="modal-foot">
            <span class="spacer"></span>
            <button class="btn" on:click=move |_| close()>"Cancel"</button>
            <button class="btn primary" on:click=move |_| go()>"Save"</button>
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
            <button class="btn" on:click=move |_| close()>"Cancel"</button>
            <button class="btn danger" on:click=move |_| s.delete(action.get_value())>{label}</button>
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
            kids.sort_by(|a, b| a.sort.partial_cmp(&b.sort).unwrap_or(std::cmp::Ordering::Equal));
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
        <ModalHead title="Save Request".into() />
        <div class="modal-body">
            <label class="field"><span>"Request name"</span>
                <input class="wide" prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev))
                    on:keydown=move |ev| if ev.key() == "Enter" && !ev.is_composing() { save() } /></label>
            <div class="sub-label">"Save to"</div>
            <div class="picker">
                {move || rows().into_iter().map(|(cid, fid, label, depth)| {
                    let key = (cid.clone(), fid.clone());
                    let key2 = key.clone();
                    view! {
                        <div class="row" class:selected=move || target.get().as_ref() == Some(&key)
                            style=format!("padding-left:{}px", 10 + depth * 16)
                            on:click=move |_| target.set(Some(key2.clone()))>
                            {if fid.is_some() { "🗀 " } else { "📁 " }}{label}
                        </div>
                    }
                }).collect_view()}
            </div>
            <form class="inline" on:submit=move |ev| {
                ev.prevent_default();
                let n = new_col.get_untracked();
                if n.trim().is_empty() { return }
                let Some(tid) = s.team_id.get_untracked() else { return };
                spawn_local(async move {
                    match api::post::<Collection>(&format!("/teams/{tid}/collections"), &serde_json::json!({ "name": n })).await {
                        Ok(c) => { target.set(Some((c.id.clone(), None))); s.apply(Event::CollectionUpserted { team_id: tid, collection: c }); new_col.set(String::new()) }
                        Err(e) => s.error(e.msg),
                    }
                });
            }>
                <input placeholder="New collection name" prop:value=move || new_col.get() on:input=move |ev| new_col.set(event_target_value(&ev)) />
                <button class="btn" type="submit">"+ Create collection"</button>
            </form>
        </div>
        <div class="modal-foot">
            <span class="spacer"></span>
            <button class="btn" on:click=move |_| close()>"Cancel"</button>
            <button class="btn primary" disabled=move || target.get().is_none() || t.saving.get() on:click=move |_| save()>"Save"</button>
        </div>
    }
    .into_any()
}

const ROLES: [(&str, &str); 4] = [("viewer", "Viewer — can view and send"), ("editor", "Editor — can edit"), ("admin", "Admin — can manage members"), ("owner", "Owner")];

#[component]
fn TeamDialog() -> impl IntoView {
    let s = store();
    let members = RwSignal::new(Vec::<Member>::new());
    let email = RwSignal::new(String::new());
    let role = RwSignal::new("editor".to_string());
    let team = move || {
        let tid = s.team_id.get();
        s.me.with(|m| m.as_ref().and_then(|m| m.teams.iter().find(|t| Some(&t.id) == tid.as_ref()).cloned()))
    };
    let can_manage = move || team().is_some_and(|t| t.role.can_manage());
    let tid = move || s.team_id.get_untracked().unwrap_or_default();
    let load = move || {
        let tid = tid();
        spawn_local(async move {
            match api::get::<Vec<Member>>(&format!("/teams/{tid}/members")).await {
                Ok(m) => members.set(m),
                Err(e) => s.error(e.msg),
            }
        });
    };
    load();
    let me_id = move || s.me.with_untracked(|m| m.as_ref().map(|m| m.user.id.clone()).unwrap_or_default());
    let team_name = RwSignal::new(team().map(|t| t.name).unwrap_or_default());
    view! {
        <ModalHead title=format!("Team: {}", team().map(|t| t.name).unwrap_or_default()) />
        <div class="modal-body">
            <Show when=can_manage>
                <form class="inline" on:submit=move |ev| {
                    ev.prevent_default();
                    let body = serde_json::json!({ "email": email.get_untracked(), "role": role.get_untracked() });
                    let tid = tid();
                    spawn_local(async move {
                        match api::post::<serde_json::Value>(&format!("/teams/{tid}/members"), &body).await {
                            Ok(_) => { email.set(String::new()); s.toast("Member added"); load() }
                            Err(e) => s.error(e.msg),
                        }
                    });
                }>
                    <input type="email" required placeholder="teammate@company.com" prop:value=move || email.get() on:input=move |ev| email.set(event_target_value(&ev)) />
                    <select prop:value=move || role.get() on:change=move |ev| role.set(event_target_value(&ev))>
                        {ROLES.iter().map(|(v, l)| view! { <option value=*v>{*l}</option> }).collect_view()}
                    </select>
                    <button class="btn primary" type="submit">"Add to team"</button>
                </form>
                <p class="muted small">"Adding by email needs an existing account. Or share an invite link: people create their own account and join."</p>
                <InviteLinks />
            </Show>
            <table class="kv readonly members">
                <thead><tr><th>"Name"</th><th>"Email"</th><th>"Role"</th><th></th></tr></thead>
                <tbody>
                    <For each=move || members.get() key=|m| (m.user_id.clone(), m.role) let:m>
                        {
                            let uid = StoredValue::new(m.user_id.clone());
                            let is_me = m.user_id == me_id();
                            view! {
                                <tr>
                                    <td>{m.name.clone()}{is_me.then(|| " (you)")}</td>
                                    <td>{m.email.clone()}</td>
                                    <td>
                                        <select disabled=move || !can_manage() prop:value=m.role.as_str()
                                            on:change=move |ev| {
                                                let body = serde_json::json!({ "role": event_target_value(&ev) });
                                                let path = format!("/teams/{}/members/{}", tid(), uid.get_value());
                                                spawn_local(async move {
                                                    if let Err(e) = api::put::<serde_json::Value>(&path, &body).await { s.error(e.msg) }
                                                    load();
                                                });
                                            }>
                                            {ROLES.iter().map(|(v, _)| view! { <option value=*v>{*v}</option> }).collect_view()}
                                        </select>
                                    </td>
                                    <td>
                                        <Show when=move || can_manage() || is_me>
                                            <button class="btn small danger" on:click=move |_| {
                                                let path = format!("/teams/{}/members/{}", tid(), uid.get_value());
                                                spawn_local(async move {
                                                    match api::del(&path).await {
                                                        Ok(_) => { if is_me { close() } else { load() } }
                                                        Err(e) => s.error(e.msg),
                                                    }
                                                });
                                            }>{if is_me { "Leave" } else { "Remove" }}</button>
                                        </Show>
                                    </td>
                                </tr>
                            }
                        }
                    </For>
                </tbody>
            </table>
            <Show when=can_manage>
                <div class="sub-label">"Team settings"</div>
                <form class="inline" on:submit=move |ev| {
                    ev.prevent_default();
                    let tid = tid();
                    let body = serde_json::json!({ "name": team_name.get_untracked() });
                    spawn_local(async move {
                        match api::put::<serde_json::Value>(&format!("/teams/{tid}"), &body).await {
                            Ok(_) => s.toast("Team renamed"),
                            Err(e) => s.error(e.msg),
                        }
                    });
                }>
                    <input prop:value=move || team_name.get() on:input=move |ev| team_name.set(event_target_value(&ev)) />
                    <button class="btn" type="submit">"Rename team"</button>
                    <span class="spacer"></span>
                    <Show when=move || team().is_some_and(|t| t.role == Role::Owner)>
                        <button type="button" class="btn danger" on:click=move |_| {
                            let ok = window().confirm_with_message("Delete this team and ALL its collections and environments for everyone? This can't be undone.").unwrap_or(false);
                            if !ok { return }
                            let tid = tid();
                            spawn_local(async move {
                                match api::del(&format!("/teams/{tid}")).await {
                                    Ok(_) => close(),
                                    Err(e) => s.error(e.msg),
                                }
                            });
                        }>"Delete team"</button>
                    </Show>
                </form>
            </Show>
        </div>
    }
}

/// Invite links: anyone with the link can create an account (even when sign-up is closed)
/// or sign in, and joins this team with the chosen role.
#[component]
fn InviteLinks() -> impl IntoView {
    let s = store();
    let tid = move || s.team_id.get_untracked().unwrap_or_default();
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
            <select prop:value=move || role.get() on:change=move |ev| role.set(event_target_value(&ev))>
                {ROLES.iter().filter(|(v, _)| *v != "owner").map(|(v, l)| view! { <option value=*v>{*l}</option> }).collect_view()}
            </select>
            <button class="btn" on:click=create>"Create invite link"</button>
        </div>
        {move || created.get().map(|link| view! {
            <div class="inline invite-link">
                <input readonly class="wide" prop:value=link.clone() on:focus=move |ev| { let i: web_sys::HtmlInputElement = event_target(&ev); i.select() } />
                <button class="btn" on:click=move |_| { let l = link.clone(); spawn_local(async move { if api::copy_text(l).await { store().toast("Copied") } }) }>"Copy"</button>
            </div>
            <p class="muted small">"Valid for 7 days, up to 25 people. It's shown only once."</p>
        })}
        <Show when=move || invites.with(|i| !i.is_empty())>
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
                                <td><button class="btn small danger" on:click=move |_| {
                                    let id = id.clone();
                                    spawn_local(async move {
                                        match api::del(&format!("/invites/{id}")).await { Ok(_) => load(), Err(e) => s.error(e.msg) }
                                    });
                                }>"Revoke"</button></td>
                            </tr>
                        }
                    }).collect_view()}
                </tbody>
            </table>
        </Show>
    }
}

#[component]
fn NewTeamDialog() -> impl IntoView {
    let s = store();
    let name = RwSignal::new(String::new());
    let go = move || {
        let n = name.get_untracked();
        spawn_local(async move {
            match api::post::<TeamInfo>("/teams", &serde_json::json!({ "name": n })).await {
                Ok(t) => {
                    // add it right away, so the team dialog opening next already knows it
                    s.me.update(|m| {
                        if let Some(m) = m {
                            if !m.teams.iter().any(|x| x.id == t.id) {
                                m.teams.push(t.clone());
                            }
                        }
                    });
                    s.refresh_me();
                    s.switch_team(t.id);
                    s.modal.set(Some(Modal::Team));
                }
                Err(e) => s.error(e.msg),
            }
        });
    };
    view! {
        <ModalHead title="Create team workspace".into() />
        <form class="modal-body" on:submit=move |ev| { ev.prevent_default(); go() }>
            <p class="muted">"A team workspace is shared: everything saved there syncs to every member instantly."</p>
            <label class="field"><span>"Team name"</span>
                <input class="wide" placeholder="e.g. Payments API" prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev)) /></label>
        </form>
        <div class="modal-foot">
            <span class="spacer"></span>
            <button class="btn" on:click=move |_| close()>"Cancel"</button>
            <button class="btn primary" disabled=move || name.with(|n| n.trim().is_empty()) on:click=move |_| go()>"Create"</button>
        </div>
    }
}

#[component]
fn UsersDialog() -> impl IntoView {
    let s = store();
    let users = RwSignal::new(Vec::<User>::new());
    let (name, email, pw, admin) = (RwSignal::new(String::new()), RwSignal::new(String::new()), RwSignal::new(String::new()), RwSignal::new(false));
    let load = move || {
        spawn_local(async move {
            match api::get::<Vec<User>>("/admin/users").await {
                Ok(u) => users.set(u),
                Err(e) => s.error(e.msg),
            }
        })
    };
    load();
    let me_id = s.me.with_untracked(|m| m.as_ref().map(|m| m.user.id.clone()).unwrap_or_default());
    view! {
        <ModalHead title="Users".into() />
        <div class="modal-body">
            <form class="inline wrap" on:submit=move |ev| {
                ev.prevent_default();
                let body = serde_json::json!({ "name": name.get_untracked(), "email": email.get_untracked(), "password": pw.get_untracked(), "is_admin": admin.get_untracked() });
                spawn_local(async move {
                    match api::post::<User>("/admin/users", &body).await {
                        Ok(u) => { s.toast(format!("Account created for {}. Share the password with them; they can change it in Settings.", u.email)); name.set(String::new()); email.set(String::new()); pw.set(String::new()); load() }
                        Err(e) => s.error(e.msg),
                    }
                });
            }>
                <input required placeholder="Full name" prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev)) />
                <input required type="email" placeholder="Email" prop:value=move || email.get() on:input=move |ev| email.set(event_target_value(&ev)) />
                <input required minlength="8" placeholder="Initial password (8+ chars)" prop:value=move || pw.get() on:input=move |ev| pw.set(event_target_value(&ev)) />
                <label class="radio"><input type="checkbox" prop:checked=move || admin.get() on:change=move |ev| admin.set(event_target_checked(&ev)) />"Server admin"</label>
                <button class="btn primary" type="submit">"Add user"</button>
            </form>
            <p class="muted small">"No limit on users. Each person gets a private \"My Workspace\"; add them to team workspaces from Workspaces → Manage members."</p>
            <table class="kv readonly">
                <thead><tr><th>"Name"</th><th>"Email"</th><th>"Role"</th><th></th></tr></thead>
                <tbody>
                    <For each=move || users.get() key=|u| (u.id.clone(), u.is_admin, u.name.clone()) let:u>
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
                                        <button class="btn small" on:click=move |_| {
                                            let Some(p) = window().prompt_with_message(&format!("New password for {name2} (8+ characters):")).ok().flatten() else { return };
                                            let path = format!("/admin/users/{}", uid.get_value());
                                            spawn_local(async move {
                                                match api::put::<serde_json::Value>(&path, &serde_json::json!({ "password": p })).await {
                                                    Ok(_) => s.toast("Password reset. They were signed out everywhere."),
                                                    Err(e) => s.error(e.msg),
                                                }
                                            });
                                        }>"Reset password"</button>
                                        {(!me).then(|| view! {
                                            <button class="btn small" on:click=move |_| {
                                                let path = format!("/admin/users/{}", uid.get_value());
                                                let body = serde_json::json!({ "is_admin": !u.is_admin });
                                                spawn_local(async move { if let Err(e) = api::put::<serde_json::Value>(&path, &body).await { s.error(e.msg) } load() });
                                            }>{if u.is_admin { "Remove admin" } else { "Make admin" }}</button>
                                            <button class="btn small danger" on:click=move |_| {
                                                if !window().confirm_with_message("Delete this user? Their personal workspace is deleted too.").unwrap_or(false) { return }
                                                let path = format!("/admin/users/{}", uid.get_value());
                                                spawn_local(async move { if let Err(e) = api::del(&path).await { s.error(e.msg) } load() });
                                            }>"Delete"</button>
                                        })}
                                    </td>
                                </tr>
                            }
                        }
                    </For>
                </tbody>
            </table>
        </div>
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
    let (cur, new) = (RwSignal::new(String::new()), RwSignal::new(String::new()));
    view! {
        <ModalHead title="Settings".into() />
        <div class="modal-body settings">
            <Appearance />
            <div class="sub-label">"REQUESTS"</div>
            <label class="setting">
                <span><b>"SSL certificate verification"</b><br /><span class="muted small">"Turn off to call internal servers with self-signed certificates."</span></span>
                <input type="checkbox" prop:checked=move || !settings.get().insecure on:change=move |ev| { let c = event_target_checked(&ev); save(&|st| st.insecure = !c) } />
            </label>
            <label class="setting">
                <span><b>"Request timeout (ms)"</b><br /><span class="muted small">"How long to wait for a response."</span></span>
                <input type="number" min="1000" step="1000" class="num" prop:value=move || settings.get().timeout_ms.to_string()
                    on:change=move |ev| { let v = event_target_value(&ev).parse().unwrap_or(60_000u64).max(1000); save(&|st| st.timeout_ms = v) } />
            </label>
            {api::is_desktop().then(|| view! {
                <div class="sub-label">"SERVER"</div>
                <p class="muted">"Connected to " <code>{api::ls_get("af.server").unwrap_or_default()}</code> ". Sign out to connect to a different server."</p>
            })}
            <ApiTokens />
            <div class="sub-label">"ACCOUNT"</div>
            <form class="inline wrap" on:submit=move |ev| {
                ev.prevent_default();
                let body = serde_json::json!({ "current": cur.get_untracked(), "new": new.get_untracked() });
                spawn_local(async move {
                    match api::post::<serde_json::Value>("/auth/password", &body).await {
                        Ok(_) => { s.toast("Password changed"); cur.set(String::new()); new.set(String::new()) }
                        Err(e) => s.error(e.msg),
                    }
                });
            }>
                <input type="password" required autocomplete="current-password" placeholder="Current password" prop:value=move || cur.get() on:input=move |ev| cur.set(event_target_value(&ev)) />
                <input type="password" required minlength="8" autocomplete="new-password" placeholder="New password" prop:value=move || new.get() on:input=move |ev| new.set(event_target_value(&ev)) />
                <button class="btn" type="submit">"Change password"</button>
            </form>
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
                    <button class="theme-chip" class:on=move || theme.get() == id on:click=move |_| { api::ls_set("af.theme", id); theme.set(id.into()) }>
                        <div class="sw">{c.iter().map(|c| view! { <i style=format!("background:{c}")></i> }).collect_view()}</div>
                        {*label}
                    </button>
                }
            }).collect_view()}
        </div>
        <label class="setting">
            <span><b>"Glow effects"</b><br /><span class="muted small">"Soft highlights on Send, the active tab, focus and methods. Off by default: shadows make every repaint a little heavier."</span></span>
            <input type="checkbox" prop:checked=move || glow.get() on:change=move |ev| set_glow(event_target_checked(&ev)) />
        </label>
        <label class="setting">
            <span><b>"Opening animation"</b><br /><span class="muted small">"Play the ferry intro on every start (about a second; click to skip). Off: it only shows when loading is slow."</span></span>
            <input type="checkbox" prop:checked=move || intro.get() on:change=move |ev| set_intro(event_target_checked(&ev)) />
        </label>
    }
}

/// Personal API tokens: connect Claude (or any MCP client) and scripts to this workspace.
#[component]
fn ApiTokens() -> impl IntoView {
    let s = store();
    let tokens = RwSignal::new(Vec::<serde_json::Value>::new());
    let name = RwSignal::new("Claude".to_string());
    let fresh = RwSignal::new(None::<String>);
    let load = move || {
        spawn_local(async move {
            if let Ok(v) = api::get::<Vec<serde_json::Value>>("/tokens").await {
                tokens.set(v);
            }
        });
    };
    load();
    let share = api::share_origin();
    let cmd = move |t: &str| format!("claude mcp add --transport http apiferry {}/mcp --header \"Authorization: Bearer {t}\"", share.get());
    view! {
        <div class="sub-label">"AI / MCP · API TOKENS"</div>
        <p class="muted small">"Connect Claude or another MCP client: it can read and build your collections, import API docs and send requests, with your permissions. Changes sync to your team live."</p>
        <form class="inline" on:submit=move |ev| {
            ev.prevent_default();
            let body = serde_json::json!({ "name": name.get_untracked() });
            spawn_local(async move {
                match api::post::<serde_json::Value>("/tokens", &body).await {
                    Ok(v) => { fresh.set(v.get("token").and_then(|t| t.as_str()).map(|t| t.to_string())); load() }
                    Err(e) => s.error(e.msg),
                }
            });
        }>
            <input required placeholder="Token name" prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev)) />
            <button class="btn" type="submit">"Create token"</button>
        </form>
        {move || fresh.get().map(|t| {
            let c = cmd(&t);
            let c2 = c.clone();
            view! {
                <p class="hint">"Copy it now: it won't be shown again. For Claude Code, run:"</p>
                <div class="inline invite-link">
                    <input readonly class="wide code-font" prop:value=c.clone() on:focus=move |ev| { let i: web_sys::HtmlInputElement = event_target(&ev); i.select() } />
                    <button class="btn" on:click=move |_| { let l = c2.clone(); spawn_local(async move { if api::copy_text(l).await { store().toast("Copied") } }) }>"Copy"</button>
                </div>
                <p class="muted small">"Other MCP clients: URL " <code>{move || format!("{}/mcp", share.get())}</code> ", header " <code>"Authorization: Bearer <token>"</code></p>
            }
        })}
        <Show when=move || tokens.with(|t| !t.is_empty())>
            <table class="kv readonly">
                <thead><tr><th>"Name"</th><th>"Last used"</th><th></th></tr></thead>
                <tbody>
                    {move || tokens.get().into_iter().map(|t| {
                        let id = t.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string();
                        let used = t.get("last_used").and_then(|x| x.as_i64()).unwrap_or(0);
                        view! {
                            <tr>
                                <td>{t.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string()}</td>
                                <td>{if used == 0 { "never".to_string() } else { crate::util::ago(used) }}</td>
                                <td><button class="btn small danger" on:click=move |_| {
                                    let id = id.clone();
                                    spawn_local(async move { match api::del(&format!("/tokens/{id}")).await { Ok(_) => load(), Err(e) => s.error(e.msg) } });
                                }>"Revoke"</button></td>
                            </tr>
                        }
                    }).collect_view()}
                </tbody>
            </table>
        </Show>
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
