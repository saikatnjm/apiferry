//! App shell: sign-in screen, header, tab bar, status bar, keyboard shortcuts.
use crate::api;
use crate::modals::Modals;
use crate::request::TabBody;
use crate::sidebar::{ContextMenu, Menu, Sidebar};
use crate::store::*;
use crate::util::*;
use apiferry_core::*;
use leptos::prelude::*;
use leptos::task::spawn_local;

#[component]
pub fn App() -> impl IntoView {
    let s = Store::new();
    provide_context(s);
    crate::store::set_global(s);
    provide_context(RwSignal::new(None::<Menu>));
    let theme = RwSignal::new(api::ls_get("af.theme").unwrap_or_else(|| "dark".into()));
    provide_context(theme);
    Effect::new(move |_| {
        if let Some(el) = document().document_element() {
            let _ = el.set_attribute("data-theme", &theme.get());
        }
    });
    s.boot();
    let _ = load_ms(); // record "app running" now, not when the workspace first shows (that could be after sign-in)
    // Only the signed-in / signed-out transition rebuilds the shell, not every /me refresh.
    let authed = Memo::new(move |_| s.me.with(|m| m.is_some()));
    view! {
        {move || if !s.booted.get() {
            view! { <div class="boot">"Loading…"</div> }.into_any()
        } else if !authed.get() {
            view! { <AuthScreen /> }.into_any()
        } else {
            view! { <Workspace /> }.into_any()
        }}
        <Toasts />
    }
}

#[component]
fn Toasts() -> impl IntoView {
    let s = store();
    view! {
        <div class="toasts">
            <For each=move || s.toasts.get() key=|t| t.0 let:t>
                <div class="toast" class:err=t.2>{t.1}</div>
            </For>
        </div>
    }
}

// ---------------- sign in / first-run setup ----------------

#[component]
fn AuthScreen() -> impl IntoView {
    let s = store();
    let desktop = api::is_desktop();
    let server = RwSignal::new(api::ls_get("af.server").unwrap_or_default());
    let info = RwSignal::new(None::<serde_json::Value>);
    let checking = RwSignal::new(false);
    let mode = RwSignal::new("login");
    let name = RwSignal::new(String::new());
    let email = RwSignal::new(String::new());
    let password = RwSignal::new(String::new());
    let code = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let err = RwSignal::new(String::new());
    // Opened from an invite link: offer to create an account and join in one step.
    let invite = RwSignal::new(None::<serde_json::Value>);
    if let Some(t) = api::ls_get("af.invite") {
        spawn_local(async move {
            match api::get::<serde_json::Value>(&format!("/invite/{t}")).await {
                Ok(v) => {
                    invite.set(Some(v));
                    mode.set("join");
                }
                Err(e) => {
                    api::ls_del("af.invite");
                    err.set(e.msg);
                }
            }
        });
    }
    let invite_team = move || invite.with(|i| i.as_ref().and_then(|i| i.get("team")).and_then(|t| t.as_str()).unwrap_or("").to_string());

    let check = move || {
        checking.set(true);
        err.set(String::new());
        spawn_local(async move {
            match api::get::<serde_json::Value>("/info").await {
                Ok(v) => {
                    if v.get("needs_setup").and_then(|x| x.as_bool()).unwrap_or(false) && mode.get_untracked() != "join" {
                        mode.set("setup");
                    }
                    info.set(Some(v));
                }
                Err(e) => {
                    info.set(None);
                    if !desktop || !server.get_untracked().is_empty() {
                        err.set(format!("Can't reach the Apiferry server. {}", e.msg));
                    }
                }
            }
            checking.set(false);
        });
    };
    if !desktop || !server.get_untracked().is_empty() {
        check();
    }

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        err.set(String::new());
        let m = mode.get_untracked();
        spawn_local(async move {
            let res = if m == "join" {
                let t = api::ls_get("af.invite").unwrap_or_default();
                let r = api::post::<serde_json::Value>(
                    &format!("/invite/{t}"),
                    &serde_json::json!({ "name": name.get_untracked(), "email": email.get_untracked(), "password": password.get_untracked() }),
                )
                .await;
                if r.is_ok() {
                    api::ls_del("af.invite"); // already joined
                }
                r
            } else if m == "login" {
                api::post::<serde_json::Value>("/auth/login", &serde_json::json!({ "email": email.get_untracked(), "password": password.get_untracked() })).await
            } else {
                api::post::<serde_json::Value>(
                    "/auth/register",
                    &serde_json::json!({ "name": name.get_untracked(), "email": email.get_untracked(), "password": password.get_untracked(), "setup_code": code.get_untracked() }),
                )
                .await
            };
            match res {
                Ok(v) => {
                    if let Some(t) = v.get("token").and_then(|t| t.as_str()) {
                        api::ls_set("af.token", t);
                        match api::get::<Me>("/me").await {
                            Ok(me) => s.signed_in(me),
                            Err(e) => err.set(e.msg),
                        }
                    }
                }
                Err(e) => err.set(e.msg),
            }
            busy.set(false);
        });
    };

    let signup_open = move || info.with(|i| i.as_ref().and_then(|i| i.get("signup_open")).and_then(|x| x.as_bool()).unwrap_or(false));

    view! {
        <div class="auth-wrap">
            <div class="auth-card">
                <div class="brand big"><Logo /><span>"Apiferry"</span></div>
                <p class="muted tagline">"Fast, self-hosted API client for your team"</p>
                {desktop.then(|| view! {
                    <form class="server-row" on:submit=move |ev| { ev.prevent_default(); api::ls_set("af.server", server.get_untracked().trim()); check() }>
                        <label class="field">
                            <span>"Server URL"</span>
                            <div class="inline">
                                <input placeholder="http://192.168.1.10:8080" prop:value=move || server.get() on:input=move |ev| server.set(event_target_value(&ev)) />
                                <button class="btn" type="submit" disabled=move || checking.get()>{move || if checking.get() { "Checking…" } else { "Connect" }}</button>
                            </div>
                        </label>
                    </form>
                })}
                <Show when=move || info.with(|i| i.is_some())>
                    <form class="auth-form" on:submit=submit>
                        <h2>{move || match mode.get() { "setup" => "Create the admin account".to_string(), "register" => "Create your account".to_string(), "join" => format!("Join {}", invite_team()), _ => "Sign in".to_string() }}</h2>
                        <Show when=move || invite.with(|i| i.is_some())>
                            <p class="hint">{move || format!("You were invited to the team \"{}\" as {}. {}", invite_team(),
                                invite.with(|i| i.as_ref().and_then(|i| i.get("role")).and_then(|r| r.as_str()).unwrap_or("member").to_string()),
                                if mode.get() == "join" { "Create your account to join." } else { "Sign in to join." })}</p>
                        </Show>
                        <Show when=move || mode.get() == "setup">
                            <p class="hint">"This is a new server. The first account becomes the administrator, who can add your teammates."</p>
                            <label class="field"><span>"Setup code"</span>
                                <input required autocomplete="off" placeholder="Shown in the server console on first start" prop:value=move || code.get() on:input=move |ev| code.set(event_target_value(&ev)) /></label>
                        </Show>
                        <Show when=move || mode.get() != "login">
                            <label class="field"><span>"Name"</span>
                                <input required prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev)) /></label>
                        </Show>
                        <label class="field"><span>"Email"</span>
                            <input type="email" required autocomplete="username" prop:value=move || email.get() on:input=move |ev| email.set(event_target_value(&ev)) /></label>
                        <label class="field"><span>"Password"</span>
                            <input type="password" required minlength="8" autocomplete=move || if mode.get() == "login" { "current-password" } else { "new-password" }
                                prop:value=move || password.get() on:input=move |ev| password.set(event_target_value(&ev)) /></label>
                        <button class="btn primary wide" type="submit" disabled=move || busy.get()>
                            {move || if busy.get() { "Please wait…" } else if mode.get() == "login" { "Sign in" } else { "Create account" }}
                        </button>
                        <Show when=move || invite.with(|i| i.is_some())>
                            <button type="button" class="link" on:click=move |_| mode.set(if mode.get_untracked() == "join" { "login" } else { "join" })>
                                {move || if mode.get() == "join" { "Already have an account? Sign in" } else { "New here? Create an account" }}
                            </button>
                        </Show>
                        <Show when=move || mode.get() != "setup" && signup_open() && invite.with(|i| i.is_none())>
                            <button type="button" class="link" on:click=move |_| mode.set(if mode.get_untracked() == "login" { "register" } else { "login" })>
                                {move || if mode.get() == "login" { "New here? Create an account" } else { "Have an account? Sign in" }}
                            </button>
                        </Show>
                        <Show when=move || mode.get() == "login" && !signup_open() && invite.with(|i| i.is_none())>
                            <p class="muted small">"No account? Ask your Apiferry admin to add you."</p>
                        </Show>
                    </form>
                </Show>
                <Show when=move || !err.get().is_empty()><div class="form-error">{move || err.get()}</div></Show>
            </div>
        </div>
    }
}

#[component]
pub fn Logo() -> impl IntoView {
    view! {
        <svg class="logo" viewBox="0 0 32 32" width="22" height="22" aria-hidden="true">
            <rect x="12" y="7" width="9" height="6" rx="1.5" fill="var(--accent)" opacity=".75" />
            <path d="M3 14 H29 L25.5 22 H6.5 Z" fill="var(--accent)" />
            <circle cx="11" cy="17.5" r="1.3" fill="#fff" /><circle cx="16" cy="17.5" r="1.3" fill="#fff" /><circle cx="21" cy="17.5" r="1.3" fill="#fff" />
            <path d="M3 26 q3.25 -2.5 6.5 0 t6.5 0 t6.5 0 t6.5 0" fill="none" stroke="var(--accent)" stroke-width="2" stroke-linecap="round" />
        </svg>
    }
}

// ---------------- workspace ----------------

#[component]
fn Workspace() -> impl IntoView {
    let s = store();
    let menu = expect_context::<RwSignal<Option<Menu>>>();
    // keyboard shortcuts (Ctrl on Windows/Linux, Cmd on macOS)
    let k = window_event_listener(leptos::ev::keydown, move |ev| {
        let m = ev.ctrl_key() || ev.meta_key();
        let mut key = ev.key().to_lowercase();
        // Alt+T on macOS types "†": match the physical key instead.
        if ev.alt_key() {
            if let Some(c) = ev.code().strip_prefix("Key") {
                key = c.to_lowercase();
            }
        }
        if key == "escape" {
            s.modal.set(None);
            menu.set(None);
            return;
        }
        if s.modal.get_untracked().is_some() {
            if m && key == "s" {
                ev.prevent_default(); // not the browser's "Save page"
            }
            return;
        }
        let tab = s.active_tab_untracked();
        let req_tab = tab.filter(|t| t.kind.with_value(|k| *k == TabKind::Request));
        match (m, ev.alt_key(), key.as_str()) {
            (true, _, "enter") => {
                if let Some(t) = req_tab {
                    ev.prevent_default();
                    if !t.sending.get_untracked() {
                        s.send(t);
                    }
                }
            }
            (true, _, "s") => {
                ev.prevent_default();
                if let Some(t) = req_tab {
                    if ev.shift_key() {
                        s.modal.set(Some(Modal::SaveAs { tab: t.key }));
                    } else {
                        s.save(t, false);
                    }
                } else if tab.is_some() {
                    s.save_signal.update(|n| *n += 1);
                }
            }
            (true, false, "t") | (false, true, "t") => {
                if api::is_desktop() || ev.alt_key() {
                    ev.prevent_default();
                    s.new_request_tab(RequestData::default(), "Untitled Request");
                }
            }
            (true, false, "w") | (false, true, "w") => {
                if api::is_desktop() || ev.alt_key() {
                    ev.prevent_default();
                    if let Some(t) = tab {
                        s.close_tab(t.key);
                    }
                }
            }
            // Postman: Ctrl+L focuses the URL, Ctrl+Shift+S is "Save as"
            (true, false, "l") => {
                if req_tab.is_some() {
                    ev.prevent_default();
                    if let Some(el) = document().query_selector(".url-bar input.url").ok().flatten() {
                        use wasm_bindgen::JsCast;
                        if let Ok(i) = el.dyn_into::<web_sys::HtmlInputElement>() {
                            let _ = i.focus();
                            i.select();
                        }
                    }
                }
            }
            (true, false, "n") if api::is_desktop() => {
                ev.prevent_default();
                s.new_request_tab(RequestData::default(), "Untitled Request");
            }
            (true, false, "tab") if api::is_desktop() => {
                ev.prevent_default();
                let tabs = s.tabs.get_untracked();
                if let Some(i) = tabs.iter().position(|t| Some(t.key) == s.active.get_untracked()) {
                    let n = tabs.len();
                    let j = if ev.shift_key() { (i + n - 1) % n } else { (i + 1) % n };
                    s.active.set(Some(tabs[j].key));
                }
            }
            (true, _, "o") => {
                ev.prevent_default();
                s.modal.set(Some(Modal::Import));
            }
            (true, _, "/") => {
                ev.prevent_default();
                s.modal.set(Some(Modal::Shortcuts));
            }
            _ => {}
        }
    });
    let b = window_event_listener(leptos::ev::beforeunload, move |_| s.persist_tabs());
    // A file dropped outside a drop zone would make the browser open it and unload the app;
    // dropping files anywhere opens Import instead.
    let has_files = |ev: &leptos::ev::DragEvent| ev.data_transfer().is_some_and(|d| d.types().includes(&wasm_bindgen::JsValue::from_str("Files"), 0));
    let dov = window_event_listener(leptos::ev::dragover, move |ev| {
        if has_files(&ev) {
            ev.prevent_default();
        }
    });
    let dr = window_event_listener(leptos::ev::drop, move |ev| {
        if has_files(&ev) {
            ev.prevent_default();
            if s.modal.get_untracked().is_none() && s.can_edit() {
                s.modal.set(Some(Modal::Import));
            }
        }
    });
    // Unsaved edits survive a crash or power cut: save open tabs every few seconds.
    let autosave = set_interval_with_handle(move || s.persist_tabs(), std::time::Duration::from_secs(4)).ok();
    on_cleanup(move || {
        if let Some(h) = autosave {
            h.clear();
        }
        k.remove();
        b.remove();
        dov.remove();
        dr.remove();
    });
    // Rebuild the editor only when the active tab changes, not on every tab-list change.
    let active = Memo::new(move |_| s.active.get());

    view! {
        <div class="shell">
            <Header />
            <div class="main">
                <Sidebar />
                <section class="editor">
                    <TabsBar />
                    {move || match active.get().and_then(|k| s.tab_untracked(k)) {
                        Some(t) => view! { <TabBody tab=t /> }.into_any(),
                        None => view! { <Landing /> }.into_any(),
                    }}
                </section>
            </div>
            <StatusBar />
            <Modals />
            <ContextMenu />
        </div>
    }
}

#[component]
fn Header() -> impl IntoView {
    let s = store();
    let ws_open = RwSignal::new(false);
    let user_open = RwSignal::new(false);
    let current = move || {
        let tid = s.team_id.get();
        s.me.with(|m| m.as_ref().and_then(|m| m.teams.iter().find(|t| Some(&t.id) == tid.as_ref()).cloned()))
    };
    let theme = expect_context::<RwSignal<String>>();
    view! {
        <header class="header">
            <div class="brand"><Logo /><span>"Apiferry"</span></div>
            <div class="dropdown">
                <button class="btn ghost" on:click=move |_| ws_open.update(|o| *o = !*o)>
                    "Workspaces: " <b>{move || current().map(|t| t.name).unwrap_or_default()}</b> " ▾"
                </button>
                <Show when=move || ws_open.get()>
                    <div class="menu-backdrop" on:click=move |_| ws_open.set(false)></div>
                    <div class="dropdown-menu">
                        <div class="menu-title">"Your workspaces"</div>
                        {move || s.me.with(|m| m.as_ref().map(|m| m.teams.clone()).unwrap_or_default()).into_iter().map(|t| {
                            let id = t.id.clone();
                            let active = Some(t.id.clone()) == s.team_id.get();
                            view! {
                                <button class="menu-item" class:active=active on:click=move |_| { ws_open.set(false); s.switch_team(id.clone()) }>
                                    <span>{if t.personal { "👤 " } else { "👥 " }}{t.name.clone()}</span>
                                    <span class="role">{t.role.as_str()}</span>
                                </button>
                            }
                        }).collect_view()}
                        <div class="menu-sep"></div>
                        <button class="menu-item" on:click=move |_| { ws_open.set(false); s.modal.set(Some(Modal::NewTeam)) }>"+ Create team workspace"</button>
                        <Show when=move || current().is_some_and(|t| !t.personal)>
                            <button class="menu-item" on:click=move |_| { ws_open.set(false); s.modal.set(Some(Modal::Team)) }>"Manage members…"</button>
                        </Show>
                    </div>
                </Show>
            </div>
            <span class="spacer"></span>
            <Show when=move || current().is_some_and(|t| !t.personal)>
                <button class="btn ghost" on:click=move |_| s.modal.set(Some(Modal::Team))>"👥 Invite"</button>
            </Show>
            <button class="icon-btn" title="Toggle theme" on:click=move |_| {
                // quick switch between the light and dark families; Settings has every theme
                let next = if matches!(theme.get_untracked().as_str(), "light" | "paper") { "dark" } else { "light" };
                api::ls_set("af.theme", next);
                theme.set(next.into());
            }>{move || if matches!(theme.get().as_str(), "light" | "paper") { "☾" } else { "☀" }}</button>
            <button class="icon-btn" title="Settings" on:click=move |_| s.modal.set(Some(Modal::Settings))>"⚙"</button>
            <div class="dropdown">
                <button class="avatar" on:click=move |_| user_open.update(|o| *o = !*o) title=move || s.me.with(|m| m.as_ref().map(|m| m.user.email.clone()).unwrap_or_default())>
                    {move || s.me.with(|m| m.as_ref().and_then(|m| m.user.name.chars().next()).unwrap_or('?').to_uppercase().to_string())}
                </button>
                <Show when=move || user_open.get()>
                    <div class="menu-backdrop" on:click=move |_| user_open.set(false)></div>
                    <div class="dropdown-menu right">
                        <div class="menu-title">{move || s.me.with(|m| m.as_ref().map(|m| format!("{} · {}", m.user.name, m.user.email)).unwrap_or_default())}</div>
                        <Show when=move || s.me.with(|m| m.as_ref().is_some_and(|m| m.user.is_admin))>
                            <button class="menu-item" on:click=move |_| { user_open.set(false); s.modal.set(Some(Modal::Users)) }>"Users (admin)"</button>
                        </Show>
                        <button class="menu-item" on:click=move |_| { user_open.set(false); s.modal.set(Some(Modal::Settings)) }>"Settings"</button>
                        <button class="menu-item" on:click=move |_| { user_open.set(false); s.modal.set(Some(Modal::Shortcuts)) }>"Keyboard shortcuts"</button>
                        <div class="menu-sep"></div>
                        <button class="menu-item danger" on:click=move |_| { user_open.set(false); s.sign_out() }>"Sign out"</button>
                    </div>
                </Show>
            </div>
        </header>
    }
}

#[component]
fn TabsBar() -> impl IntoView {
    let s = store();
    view! {
        <div class="tabsbar">
            <div class="tabs">
                <For each=move || s.tabs.get() key=|t| t.key let:t>
                    {
                        let label = move || match t.kind.get_value() {
                            TabKind::Request => {
                                let m = t.draft.with(|d| d.method.clone());
                                view! { <span class=format!("tmethod {}", method_class(&m))>{method_short(&m)}</span> }.into_any()
                            }
                            TabKind::Collection(_) => view! { <span class="tmethod">"📁"</span> }.into_any(),
                            TabKind::Environment(_) => view! { <span class="tmethod">"🌐"</span> }.into_any(),
                        };
                        view! {
                            <div class="tab" class:active=move || s.active.get() == Some(t.key) class:preview=move || t.preview.get()
                                title=move || t.name.get()
                                on:click=move |_| s.active.set(Some(t.key))
                                on:dblclick=move |_| t.preview.set(false)
                                on:auxclick=move |ev| if ev.button() == 1 { s.close_tab(t.key) }>
                                {label}
                                <span class="tname">{move || t.name.get()}</span>
                                <span class="tclose" class:dirty=move || t.dirty()
                                    on:click=move |ev| { ev.stop_propagation(); s.close_tab(t.key) }>
                                    <span class="dot-dirty">"●"</span><span class="x">"×"</span>
                                </span>
                            </div>
                        }
                    }
                </For>
                <button class="icon-btn newtab" title="New tab" on:click=move |_| s.new_request_tab(RequestData::default(), "Untitled Request")>"+"</button>
            </div>
            <div class="env-select">
                <select prop:value=move || { s.envs.track(); s.active_env.get().unwrap_or_default() }
                    on:change=move |ev| { let v = event_target_value(&ev); s.set_env(if v.is_empty() { None } else { Some(v) }) }>
                    <option value="">"No Environment"</option>
                    {move || s.envs.get().into_iter().map(|e| view! { <option value=e.id.clone()>{e.name.clone()}</option> }).collect_view()}
                </select>
                <button class="icon-btn" title="Environment quick look" disabled=move || s.active_env.get().is_none()
                    on:click=move |_| if let Some(id) = s.active_env.get_untracked() { s.open_env_tab(&id) }>"👁"</button>
            </div>
        </div>
    }
}

#[component]
fn Landing() -> impl IntoView {
    let s = store();
    view! {
        <div class="landing">
            <h2>"Get started"</h2>
            <div class="landing-grid">
                <button class="tile" on:click=move |_| s.new_request_tab(RequestData::default(), "Untitled Request")>
                    <span class="tile-ico m-get">"GET"</span><span>"New HTTP request"</span></button>
                <button class="tile" disabled=move || !s.can_edit() on:click=move |_| s.create_collection("New Collection")>
                    <span class="tile-ico">"📁"</span><span>"New collection"</span></button>
                <button class="tile" disabled=move || !s.can_edit() on:click=move |_| s.modal.set(Some(Modal::Import))>
                    <span class="tile-ico">"⇪"</span><span>"Import Postman, Insomnia, Hoppscotch, OpenAPI"</span></button>
                <button class="tile" disabled=move || !s.can_edit() on:click=move |_| s.create_env()>
                    <span class="tile-ico">"🌐"</span><span>"New environment"</span></button>
            </div>
            <p class="muted small">"Tip: Ctrl+Enter sends, Ctrl+S saves. Everything you save syncs to your team instantly."</p>
        </div>
    }
}

#[component]
fn StatusBar() -> impl IntoView {
    let s = store();
    view! {
        <footer class="statusbar">
            <span class=move || if s.online.get() { "sync on" } else { "sync off" }>
                {move || if s.online.get() { "● Synced" } else { "● Offline — reconnecting…" }}
            </span>
            <span class="muted">{move || {
                let r = s.role();
                if r.can_edit() { String::new() } else { "View only".to_string() }
            }}</span>
            <span class="spacer"></span>
            <span class="muted">{move || if api::is_desktop() { "Requests sent from this PC" } else { "Requests sent via server" }}</span>
            {load_ms().map(|ms| view! { <span class="muted load-ms" title="Time from opening to a running app. Rust compiled to WebAssembly.">{format!("🦀 ready in {ms} ms")}</span> })}
            <button class="link small" on:click=move |_| s.modal.set(Some(Modal::Shortcuts))>"Shortcuts"</button>
            <a class="coffee" href="https://buymeacoffee.com/njmsaikat" target="_blank" rel="noopener">"☕ Buy me a coffee"</a>
        </footer>
    }
}

#[allow(dead_code)]
fn _unused(_: Collection) {
    let _ = method_short("GET");
}

/// Load time measured by index.html (navigation start → app running), if available.
/// Measured the first time the workspace appears, then shared with the intro screen.
fn load_ms() -> Option<u64> {
    let key = wasm_bindgen::JsValue::from_str("afLoadMs");
    if let Some(v) = js_sys::Reflect::get(&window(), &key).ok().and_then(|v| v.as_f64()) {
        return Some(v as u64);
    }
    let ms = window().performance()?.now().round();
    let _ = js_sys::Reflect::set(&window(), &key, &ms.into());
    Some(ms as u64)
}
