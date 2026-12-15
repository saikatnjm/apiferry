//! App shell: sign-in screen, header, tab bar, status bar, keyboard shortcuts.
use crate::icons::icon;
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
    // "System" follows the operating system's light/dark setting, live.
    let os_light = RwSignal::new(false);
    if let Ok(Some(mq)) = window().match_media("(prefers-color-scheme: light)") {
        os_light.set(mq.matches());
        let mq2 = mq.clone();
        let cb = wasm_bindgen::closure::Closure::<dyn FnMut()>::new(move || os_light.set(mq2.matches()));
        mq.set_onchange(Some(wasm_bindgen::JsCast::unchecked_ref(cb.as_ref())));
        cb.forget();
    }
    Effect::new(move |_| {
        let t = theme.get();
        let t = if t == "system" { if os_light.get() { "light".to_string() } else { "dark".to_string() } } else { t };
        if let Some(el) = document().document_element() {
            let _ = el.set_attribute("data-theme", &t);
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
            {each(move || s.toasts.get(), |t| t.0, move |t| view! {
                <div class="toast" class:err=t.2>{t.1}</div>
            })}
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
    // two-step sign-in: the password was right, the app's code is asked next
    let otp = RwSignal::new(String::new());
    let need_code = RwSignal::new(false);
    // single sign-on only: the password form is behind a link (admins)
    let show_pw = RwSignal::new(false);
    crate::signin::pick_up(err);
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
                    // A server from another release speaks a different API: say so plainly.
                    let level = v.get("api").and_then(|x| x.as_u64()).unwrap_or(1);
                    if level != api::API_LEVEL {
                        info.set(None);
                        err.set(format!(
                            "This server runs Apiferry {}, and this app is {}. They need to be the same release: update {}.",
                            v.get("version").and_then(|x| x.as_str()).unwrap_or("an older version"),
                            env!("CARGO_PKG_VERSION"),
                            if level < api::API_LEVEL { "the server" } else { "this app" }
                        ));
                    } else {
                        if v.get("needs_setup").and_then(|x| x.as_bool()).unwrap_or(false) && mode.get_untracked() != "join" {
                            mode.set("setup");
                        }
                        info.set(Some(v));
                    }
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
                api::post::<serde_json::Value>("/auth/login", &serde_json::json!({ "email": email.get_untracked(), "password": password.get_untracked(), "code": otp.get_untracked() })).await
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
                        api::set_token(t);
                        match api::get::<Me>("/me").await {
                            Ok(me) => s.signed_in(me),
                            Err(e) => err.set(e.msg),
                        }
                    }
                }
                Err(e) => {
                    if e.body.get("need_code").and_then(|x| x.as_bool()) == Some(true) {
                        need_code.set(true);
                    }
                    err.set(e.msg)
                }
            }
            busy.set(false);
        });
    };
    let signin = move |k: &str| info.with(|i| i.as_ref().map(|i| i["signin"][k].clone()).unwrap_or_default());
    let sso_name = move || signin("sso").as_str().map(str::to_string);
    let ldap_on = move || signin("ldap").as_bool() == Some(true);
    let pw_form = move || signin("password_login").as_bool() != Some(false) || show_pw.get() || mode.get() != "login";

    let signup_open = move || info.with(|i| i.as_ref().and_then(|i| i.get("signup_open")).and_then(|x| x.as_bool()).unwrap_or(false));

    view! {
        <div class="auth-wrap">
            <div class="auth-card">
                <div class="brand big"><Logo /><span>"Apiferry"</span></div>
                <p class="muted tagline">"Fast, self-hosted API client for your team"</p>
                {desktop.then(|| view! {
                    <div class="local-choice">
                        <button class="btn primary wide" on:click=ev_fn(leptos::ev::click, move |_| api::switch_conn(api::LOCAL))>{icon("laptop")}" Use on this computer"</button>
                        <p class="muted small">"No server needed. Everything is kept on this PC, only for you. You can add team servers any time."</p>
                        <div class="or"><span>"or connect to a team server"</span></div>
                    </div>
                    <form class="server-row" on:submit=ev_fn(leptos::ev::submit, move |ev| {
                        ev.prevent_default();
                        // an invite link works too: connect to its server and open the join form
                        let raw = server.get_untracked();
                        let raw = raw.trim();
                        let url = match raw.split_once("/invite/") {
                            Some((srv, tok)) => {
                                let tok = tok.trim_matches('/').split(['?', '#']).next().unwrap_or("");
                                if !tok.is_empty() {
                                    api::ls_set("af.invite", tok);
                                }
                                srv.to_string()
                            }
                            None => raw.to_string(),
                        };
                        api::use_server(&url);
                        if url != raw {
                            // the invite is read when the screen starts
                            if let Some(w) = web_sys::window() { let _ = w.location().reload(); }
                            return;
                        }
                        check()
                    })>
                        <label class="field">
                            <span>"Server address or invite link"</span>
                            <div class="inline">
                                <input placeholder="http://192.168.1.10:8080  or  http://…/invite/…" prop:value=rx(move || server.get()) on:input=ev_fn(leptos::ev::input, move |ev| server.set(event_target_value(&ev))) />
                                <button class="btn" type="submit" disabled=rx(move || checking.get())>{move || if checking.get() { "Checking…" } else { "Connect" }}</button>
                            </div>
                        </label>
                    </form>
                })}
                <When when=rx(move || mode.get() == "login" && sso_name().is_some())>
                    <div class="sso-choice">
                        <a class="btn primary wide" href=crate::signin::start_url()>{move || format!("Sign in with {}", sso_name().unwrap_or_default())}</a>
                        <When when=rx(move || !pw_form())>
                            <button type="button" class="link small" on:click=ev_fn(leptos::ev::click, move |_| show_pw.set(true))>"Admin? Sign in with a password"</button>
                        </When>
                        <When when=rx(move || pw_form())><div class="or"><span>"or"</span></div></When>
                    </div>
                </When>
                <When when=rx(move || info.with(|i| i.is_some()) && pw_form())>
                    <form class="auth-form" on:submit=ev_fn(leptos::ev::submit, submit)>
                        <h2>{move || match mode.get() { "setup" => "Create the admin account".to_string(), "register" => "Create your account".to_string(), "join" => format!("Join {}", invite_team()), _ => "Sign in".to_string() }}</h2>
                        <When when=rx(move || invite.with(|i| i.is_some()))>
                            <p class="hint">{move || format!("You were invited to the team \"{}\" as {}. {}", invite_team(),
                                invite.with(|i| i.as_ref().and_then(|i| i.get("role")).and_then(|r| r.as_str()).unwrap_or("member").to_string()),
                                if mode.get() == "join" { "Create your account to join." } else { "Sign in to join." })}</p>
                        </When>
                        <When when=rx(move || mode.get() == "setup")>
                            <p class="hint">"This is a new server. The first account becomes the administrator, who can add your teammates."</p>
                        </When>
                        <When when=rx(move || mode.get() != "login")>
                            <label class="field"><span>"Name"</span>
                                <input required prop:value=rx(move || name.get()) on:input=ev_fn(leptos::ev::input, move |ev| name.set(event_target_value(&ev))) /></label>
                        </When>
                        <label class="field"><span>{move || if ldap_on() && mode.get() == "login" { "Email or username" } else { "Email" }}</span>
                            <input type=rx(move || if ldap_on() && mode.get() == "login" { "text" } else { "email" }) required autocomplete="username" prop:value=rx(move || email.get()) on:input=ev_fn(leptos::ev::input, move |ev| email.set(event_target_value(&ev))) /></label>
                        <label class="field"><span>"Password"</span>
                            <input type="password" required minlength="8" autocomplete=rx(move || if mode.get() == "login" { "current-password" } else { "new-password" })
                                prop:value=rx(move || password.get()) on:input=ev_fn(leptos::ev::input, move |ev| password.set(event_target_value(&ev))) /></label>
                        <When when=rx(move || need_code.get() && mode.get() == "login")>
                            <label class="field"><span>"Authentication code"</span>
                                <input required inputmode="numeric" autocomplete="one-time-code" maxlength="7" placeholder="6-digit code from your authenticator app"
                                    prop:value=rx(move || otp.get()) on:input=ev_fn(leptos::ev::input, move |ev| otp.set(event_target_value(&ev))) /></label>
                        </When>
                        // Last, and marked as a one-time code: browsers fill the first text box of a
                        // sign-in form with a saved username, which landed in this field.
                        <When when=rx(move || mode.get() == "setup" && !info.with(|i| i.as_ref().and_then(|i| i.get("setup_here")).and_then(|x| x.as_bool()).unwrap_or(false)))>
                            <label class="field"><span>"Setup code"</span>
                                <input required name="setup-code" autocomplete="one-time-code" spellcheck="false" autocapitalize="characters" placeholder="8 letters and digits, e.g. K7MPQ2XR"
                                    prop:value=rx(move || code.get()) on:input=ev_fn(leptos::ev::input, move |ev| code.set(event_target_value(&ev))) /></label>
                            <p class="muted small">"On the server PC, run "<code>"apiferry-server --setup-code"</code>", or open Apiferry there as "<code>"http://localhost:8080"</code>": no code is needed on the server itself."</p>
                        </When>
                        <button class="btn primary wide" type="submit" disabled=rx(move || busy.get())>
                            {move || if busy.get() { "Please wait…" } else if mode.get() == "login" { "Sign in" } else { "Create account" }}
                        </button>
                        <When when=rx(move || invite.with(|i| i.is_some()))>
                            <button type="button" class="link" on:click=ev_fn(leptos::ev::click, move |_| mode.set(if mode.get_untracked() == "join" { "login" } else { "join" }))>
                                {move || if mode.get() == "join" { "Already have an account? Sign in" } else { "New here? Create an account" }}
                            </button>
                        </When>
                        <When when=rx(move || mode.get() != "setup" && signup_open() && invite.with(|i| i.is_none()))>
                            <button type="button" class="link" on:click=ev_fn(leptos::ev::click, move |_| mode.set(if mode.get_untracked() == "login" { "register" } else { "login" }))>
                                {move || if mode.get() == "login" { "New here? Create an account" } else { "Have an account? Sign in" }}
                            </button>
                        </When>
                        <When when=rx(move || mode.get() == "login" && !signup_open() && invite.with(|i| i.is_none()))>
                            <p class="muted small">"No account? Ask your Apiferry admin to add you."</p>
                        </When>
                    </form>
                    <When when=rx(move || mode.get() == "login")>
                        <crate::signin::Forgot email=email password=password />
                    </When>
                </When>
                <When when=rx(move || !err.get().is_empty())><div class="form-error">{move || err.get()}</div></When>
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
            s.palette.set(false);
            if !s.must_change() {
                s.modal.set(None);
            }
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
            // Postman: Ctrl+F searches the response
            (true, false, "f") if req_tab.is_some_and(|t| t.response.with_untracked(|r| matches!(r, Some(RespState::Done(_))))) => {
                ev.prevent_default();
                s.find_open.set(true);
            }
            // Postman: Ctrl+Alt+V switches to the two-pane view
            (true, true, "v") => {
                ev.prevent_default();
                s.toggle_two_pane();
            }
            // Postman: Ctrl+\ hides / shows the sidebar
            (true, false, "\\") => {
                ev.prevent_default();
                s.toggle_sidebar();
            }
            // Postman: Alt+Ctrl+C opens the Console
            (true, true, "c") => {
                ev.prevent_default();
                s.console_open.update(|o| *o = !*o);
            }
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
            (true, false, ",") => {
                ev.prevent_default();
                s.modal.set(Some(Modal::Settings));
            }
            (true, false, "k") => {
                ev.prevent_default();
                s.palette.set(true);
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
    // Open tabs (and unsaved edits) are remembered in this browser after each change, so a
    // crash or power cut loses nothing; no timer runs while nothing changes.
    Effect::new(move |seen: Option<()>| {
        s.active.track();
        if seen.is_some() {
            s.persist_soon();
        }
    });
    // An account someone else made still has the password they chose: set your own first.
    Effect::new(move |_| {
        if s.me.with(|m| m.as_ref().is_some_and(|m| m.must_change)) && s.modal.with(|m| *m != Some(Modal::Account)) {
            s.modal.set(Some(Modal::Account));
        }
    });
    // Unread team updates show in the window title (the browser tab, the taskbar).
    Effect::new(move |_| {
        let n = s.unread_total();
        let title = if n > 0 { format!("({n}) Apiferry") } else { "Apiferry".to_string() };
        // skip the first run when there is nothing to show: the title is already right
        if n > 0 || document().title() != title {
            crate::api::js_call("afTitle", &[&title]);
        }
    });
    // Coming back to the window with the updates panel open: they are read now.
    let fo = window_event_listener(leptos::ev::focus, move |_| {
        if s.dock.get_untracked() && s.notices_on_untracked() {
            s.mark_read();
        }
    });
    // A system notification was clicked (index.html relays it).
    let nc = window_event_listener_untyped("af-open-notice", move |ev| {
        let detail = js_sys::Reflect::get(&ev, &wasm_bindgen::JsValue::from_str("detail")).ok().and_then(|d| d.as_string()).unwrap_or_default();
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&detail) else { return };
        if let Some(w) = v.get("w").and_then(|w| w.as_str()) {
            s.open_notice_target(w.to_string(), v.get("i").and_then(|i| i.as_str()).map(|i| i.to_string()));
        }
    });
    on_cleanup(move || {
        k.remove();
        b.remove();
        dov.remove();
        dr.remove();
        fo.remove();
        nc.remove();
        crate::api::js_call("afTitle", &["Apiferry"]);
    });
    // Rebuild the editor only when the active tab changes, not on every tab-list change.
    let active = Memo::new(move |_| s.active.get());
    let wait_gone = RwSignal::new(false);
    let waiting = Memo::new(move |_| !wait_gone.get() && s.me.with(|m| m.as_ref().is_some_and(|m| m.waiting_for_team && m.teams.is_empty())));

    view! {
        <div class="shell">
            <Header />
            <When when=rx(move || waiting.get())>
                <div class="toast" style="position:fixed;bottom:36px;left:16px;z-index:150;display:flex;gap:10px;align-items:flex-start">
                    <span>"You're not in a team yet. An admin has been asked to add you: the team's workspaces appear here as soon as they do."</span>
                    <button class="btn small" title="Dismiss" on:click=ev_fn(leptos::ev::click, move |_| wait_gone.set(true))>"Dismiss"</button>
                </div>
            </When>
            <div class="main">
                <When when=rx(move || !s.sidebar_hidden.get())><Sidebar /></When>
                <section class="editor">
                    <TabsBar />
                    {move || match active.get().and_then(|k| s.tab_untracked(k)) {
                        Some(t) => view! { <TabBody tab=t /> }.into_any(),
                        None => view! { <Landing /> }.into_any(),
                    }}
                </section>
                <crate::collab::SidePanel />
                <When when=rx(move || s.dock.get() && s.notices_on())><crate::updates::UpdatesDock /></When>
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
    let current = move || s.workspace();
    let theme = expect_context::<RwSignal<String>>();
    let open = move |m: Modal| {
        ws_open.set(false);
        s.modal.set(Some(m));
    };
    // unread team updates somewhere other than the open workspace
    let elsewhere = move || {
        let cur = s.workspace_id.get();
        s.notices_on() && s.unread.with(|u| u.iter().any(|(k, n)| *n > 0 && Some(k) != cur.as_ref()))
    };
    view! {
        <header class="header">
            <div class="brand"><Logo /><span>"Apiferry"</span></div>
            <div class="dropdown">
                <button class="btn ghost ws-btn" on:click=ev_fn(leptos::ev::click, move |_| ws_open.update(|o| *o = !*o))>
                    "Workspaces: " <b>{move || current().map(|w| w.name).unwrap_or_default()}</b> " ▾"
                    <When when=rx(elsewhere)><span class="dot-new" title="Unread team updates in another workspace"></span></When>
                </button>
                <When when=rx(move || ws_open.get())>
                    <div class="menu-backdrop" on:click=ev_fn(leptos::ev::click, move |_| ws_open.set(false))></div>
                    <div class="dropdown-menu ws-menu">
                        {move || {
                            let (workspaces, teams) = s.me.with(|m| m.as_ref().map(|m| (m.workspaces.clone(), m.teams.clone())).unwrap_or_default());
                            let cur = s.workspace_id.get();
                            let badges = s.notices_on();
                            // one workspace row: what kind it is, unread updates, your role
                            let row = |w: &WorkspaceInfo| {
                                let id = w.id.clone();
                                let n = if badges { s.unread_in(&w.id) } else { 0 };
                                view! {
                                    <button class="menu-item" class:active=Some(&w.id) == cur.as_ref()
                                        on:click=ev_fn(leptos::ev::click, move |_| { ws_open.set(false); s.switch_workspace(id.clone()) })>
                                        <span class="ico-text">{if w.personal() { icon("user").into_any() } else if w.private { icon("lock").into_any() } else { icon("users").into_any() }}{w.name.clone()}</span>
                                        <span class="role">{(n > 0).then(|| view! { <span class="badge">{n}</span> })}{w.role.as_str()}</span>
                                    </button>
                                }
                            };
                            view! {
                                <div class="menu-title">"Personal · only you"</div>
                                {workspaces.iter().filter(|w| w.personal()).map(&row).collect_view()}
                                <button class="menu-item add" on:click=ev_fn(leptos::ev::click, move |_| open(Modal::NewWorkspace { team: None }))>"+ New workspace"</button>
                                {teams.iter().map(|t| {
                                    let (tid, tid2) = (t.id.clone(), t.id.clone());
                                    view! {
                                        <div class="menu-sep"></div>
                                        <div class="menu-title team">
                                            <span>{format!("Team · {}", t.name)}</span>
                                            <button class="link small" on:click=ev_fn(leptos::ev::click, move |_| open(Modal::Team { id: tid.clone() }))>
                                                {if t.role.can_manage() { "Members & invites" } else { "Members" }}
                                            </button>
                                        </div>
                                        {workspaces.iter().filter(|w| w.team_id.as_deref() == Some(t.id.as_str())).map(&row).collect_view()}
                                        {t.role.can_edit().then(|| view! {
                                            <button class="menu-item add" on:click=ev_fn(leptos::ev::click, move |_| open(Modal::NewWorkspace { team: Some(tid2.clone()) }))>"+ New workspace"</button>
                                        })}
                                    }
                                }).collect_view()}
                                <div class="menu-sep"></div>
                                <button class="menu-item" on:click=ev_fn(leptos::ev::click, move |_| open(Modal::NewTeam))>"+ Create team"</button>
                                <button class="menu-item" on:click=ev_fn(leptos::ev::click, move |_| if let Some(w) = s.workspace_untracked() { open(Modal::Workspace { id: w.id }) })>"Workspace settings…"</button>
                                <button class="menu-item" on:click=ev_fn(leptos::ev::click, move |_| open(Modal::Packages))>"Packages (pm.require)…"</button>
                            }
                        }}
                    </div>
                </When>
            </div>
            <span class="spacer"></span>
            <button class="search-box" title="Search requests, collections, environments and commands" on:click=ev_fn(leptos::ev::click, move |_| s.palette.set(true))>
                <span class="ico">{icon("search")}</span><span class="ph">"Search Apiferry"</span><kbd>"Ctrl K"</kbd>
            </button>
            <span class="spacer"></span>
            {move || current().map(|w| {
                let wid = w.id.clone();
                match w.team_id {
                    Some(tid) => view! {
                        <button class="btn ghost" on:click=ev_fn(leptos::ev::click, move |_| s.modal.set(Some(Modal::Team { id: tid.clone() })))>{icon("users")}" Invite"</button>
                    }.into_any(),
                    None if api::is_local() => ().into_any(),
                    None => view! {
                        <button class="btn ghost" title="Move this workspace into a team to share it" on:click=ev_fn(leptos::ev::click, move |_| s.modal.set(Some(Modal::Workspace { id: wid.clone() })))>{icon("users")}" Share"</button>
                    }.into_any(),
                }
            })}
            <When when=rx(move || s.notices_on())>
                <button class="icon-btn bell" class:on=rx(move || s.dock.get()) title="Team updates"
                    on:click=ev_fn(leptos::ev::click, move |_| if s.dock.get_untracked() { s.close_dock() } else { s.open_dock() })>
                    {icon("bell")}
                    {move || {
                        let n = s.unread_total();
                        (n > 0).then(|| view! { <span class="badge">{if n > 99 { "99+".to_string() } else { n.to_string() }}</span> })
                    }}
                </button>
            </When>
            <button class="icon-btn" title="Toggle theme" on:click=ev_fn(leptos::ev::click, move |_| {
                // quick switch between the light and dark families; Settings has every theme
                let cur = document().document_element().and_then(|e| e.get_attribute("data-theme")).unwrap_or_default();
                let next = if matches!(cur.as_str(), "light" | "paper") { "dark" } else { "light" };
                api::ls_set("af.theme", next);
                theme.set(next.into());
            })>{move || { theme.track(); if document().document_element().and_then(|e| e.get_attribute("data-theme")).is_some_and(|t| t == "light" || t == "paper") { icon("moon").into_any() } else { icon("sun").into_any() } }}</button>
            <button class="icon-btn" title="Settings" on:click=ev_fn(leptos::ev::click, move |_| s.modal.set(Some(Modal::Settings)))>{icon("settings")}</button>
            {api::is_desktop().then(|| view! { <ConnSwitcher /> })}
            <div class="dropdown">
                <button class="avatar" on:click=ev_fn(leptos::ev::click, move |_| user_open.update(|o| *o = !*o)) title=rx(move || s.me.with(|m| m.as_ref().map(|m| m.user.email.clone()).unwrap_or_default()))>
                    {move || s.me.with(|m| m.as_ref().and_then(|m| m.user.name.chars().next()).unwrap_or('?').to_uppercase().to_string())}
                </button>
                <When when=rx(move || user_open.get())>
                    <div class="menu-backdrop" on:click=ev_fn(leptos::ev::click, move |_| user_open.set(false))></div>
                    <div class="dropdown-menu right">
                        <div class="menu-title">{move || s.me.with(|m| m.as_ref().map(|m| format!("{} · {}", m.user.name, m.user.email)).unwrap_or_default())}</div>
                        <button class="menu-item" on:click=ev_fn(leptos::ev::click, move |_| { user_open.set(false); s.modal.set(Some(Modal::Account)) })>"Account (name, password)"</button>
                        <When when=rx(move || s.me.with(|m| m.as_ref().is_some_and(|m| m.user.is_admin)))>
                            <button class="menu-item" on:click=ev_fn(leptos::ev::click, move |_| { user_open.set(false); s.modal.set(Some(Modal::Users)) })>{move || match s.pending_resets.get() { 0 => "Users (admin)".to_string(), n => format!("Users (admin) · {n} waiting") }}</button>
                            {(!api::is_local()).then(|| view! { <button class="menu-item" on:click=ev_fn(leptos::ev::click, move |_| { user_open.set(false); s.modal.set(Some(Modal::Audit)) })>"Audit log (admin)"</button> })}
                        </When>
                        {(!api::is_local()).then(|| view! { <button class="menu-item" on:click=ev_fn(leptos::ev::click, move |_| {
                            user_open.set(false);
                            s.modal.set(Some(Modal::Settings));
                            set_timeout(move || if let Some(e) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.get_element_by_id("ai-connect")) { e.scroll_into_view() }, std::time::Duration::from_millis(60));
                        })>"Connect an AI tool"</button> })}
                        <button class="menu-item" on:click=ev_fn(leptos::ev::click, move |_| { user_open.set(false); s.modal.set(Some(Modal::Settings)) })>"Settings"</button>
                        <button class="menu-item" on:click=ev_fn(leptos::ev::click, move |_| { user_open.set(false); s.modal.set(Some(Modal::Shortcuts)) })>"Keyboard shortcuts"</button>
                        // "This computer" has nothing to sign out of
                        {(!api::is_local()).then(|| view! {
                            <div class="menu-sep"></div>
                            <button class="menu-item danger" on:click=ev_fn(leptos::ev::click, move |_| { user_open.set(false); s.sign_out() })>"Sign out"</button>
                        })}
                    </div>
                </When>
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
                {each(move || s.tabs.get(), |t| t.key, move |t| view! {
                    {
                        let label = move || match t.kind.get_value() {
                            TabKind::Request => {
                                let m = t.draft.with(|d| d.method.clone());
                                view! { <span class=format!("tmethod {}", method_class(&m))>{method_short(&m)}</span> }.into_any()
                            }
                            TabKind::Collection(_) => view! { <span class="tmethod ticon">{icon("collection")}</span> }.into_any(),
                            TabKind::Environment(_) => view! { <span class="tmethod ticon">{icon("env")}</span> }.into_any(),
                            TabKind::Runner(..) => view! { <span class="tmethod">"▶"</span> }.into_any(),
                            TabKind::Folder(_) => view! { <span class="tmethod ticon">{icon("folder")}</span> }.into_any(),
                        };
                        view! {
                            <div class="tab" class:active=rx(move || s.active.get() == Some(t.key)) class:preview=rx(move || t.preview.get())
                                title=rx(move || t.name.get())
                                on:click=ev_fn(leptos::ev::click, move |_| s.active.set(Some(t.key)))
                                on:dblclick=ev_fn(leptos::ev::dblclick, move |_| t.preview.set(false))
                                on:auxclick=ev_fn(leptos::ev::auxclick, move |ev| if ev.button() == 1 { s.close_tab(t.key) })
                                on:contextmenu=ev_fn(leptos::ev::contextmenu, move |ev: leptos::ev::MouseEvent| { ev.prevent_default(); tab_menu(t, ev.client_x() as f64, ev.client_y() as f64) })>
                                {label}
                                <span class="tname">{move || t.name.get()}</span>
                                <span class="tclose" class:dirty=rx(move || t.dirty())
                                    on:click=ev_fn(leptos::ev::click, move |ev| { ev.stop_propagation(); s.close_tab(t.key) })>
                                    <span class="dot-dirty">"●"</span><span class="x">"×"</span>
                                </span>
                            </div>
                        }
                    }
                })}
                <button class="icon-btn newtab" title="New tab" on:click=ev_fn(leptos::ev::click, move |_| s.new_request_tab(RequestData::default(), "Untitled Request"))>"+"</button>
            </div>
            <div class="env-select">
                <select prop:value=rx(move || { s.envs.track(); s.active_env.get().unwrap_or_default() })
                    on:change=ev_fn(leptos::ev::change, move |ev| { let v = event_target_value(&ev); s.set_env(if v.is_empty() { None } else { Some(v) }) })>
                    <option value="">"No environment"</option>
                    {move || s.envs.get().into_iter().map(|e| view! { <option value=e.id.clone()>{e.name.clone()}</option> }).collect_view()}
                </select>
                <button class="icon-btn" title="Environment quick look" disabled=rx(move || s.active_env.get().is_none())
                    on:click=ev_fn(leptos::ev::click, move |_| if let Some(id) = s.active_env.get_untracked() { s.open_env_tab(&id) })>{icon("eye")}</button>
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
                <button class="tile" on:click=ev_fn(leptos::ev::click, move |_| s.new_request_tab(RequestData::default(), "Untitled Request"))>
                    <span class="tile-ico m-get">"GET"</span><span>"New HTTP request"</span></button>
                <button class="tile" disabled=rx(move || !s.can_edit()) on:click=ev_fn(leptos::ev::click, move |_| s.create_collection("New Collection"))>
                    <span class="tile-ico">{icon("collection")}</span><span>"New collection"</span></button>
                <button class="tile" disabled=rx(move || !s.can_edit()) on:click=ev_fn(leptos::ev::click, move |_| s.modal.set(Some(Modal::Import)))>
                    <span class="tile-ico">{icon("import")}</span><span>"Import Postman, Insomnia, Hoppscotch, OpenAPI"</span></button>
                <button class="tile" disabled=rx(move || !s.can_edit()) on:click=ev_fn(leptos::ev::click, move |_| s.create_env())>
                    <span class="tile-ico">{icon("env")}</span><span>"New environment"</span></button>
            </div>
            <p class="muted small">{if api::is_local() {
                "Tip: Ctrl+Enter sends, Ctrl+S saves. Everything is kept on this computer; add a team server from the menu at the top to share."
            } else {
                "Tip: Ctrl+Enter sends, Ctrl+S saves. Everything you save syncs to your team instantly."
            }}</p>
        </div>
    }
}

/// Footer chip: AI tools using this user's tokens. Hover for the list, click for the tokens.
#[component]
fn AiChip() -> impl IntoView {
    let s = store();
    let pairs = move || crate::util::ai_pairs(&s.tokens.get());
    view! {
        <When when=rx(move || !pairs().is_empty())>
            <span class="ai-chip-wrap">
                <button class="link small ai-chip" class:on=rx(move || pairs().iter().any(|p| p.2 < 300)) on:click=ev_fn(leptos::ev::click, move |_| s.modal.set(Some(Modal::Settings)))>
                    <span class="ai-dots">{move || pairs().iter().take(4).map(|p| view! { <i class=if p.2 < 300 { "dot green" } else { "dot idle" }></i> }).collect_view()}</span>
                    {move || { let p = pairs(); format!("AI {}/{}", p.iter().filter(|x| x.2 < 300).count(), p.len()) }}
                </button>
                <div class="ai-card">
                    <b>"Your AI tools"</b>
                    <div class="muted small">{move || { let p = pairs(); format!("{} active · {} total", p.iter().filter(|x| x.2 < 300).count(), p.len()) }}</div>
                    {move || pairs().into_iter().map(|p| view! {
                        <div class="ai-row"><i class=if p.2 < 300 { "dot green" } else { "dot idle" }></i><span>{format!("{} · token {}", p.0, p.1)}</span><span class="muted">{crate::util::age_short(p.2)}</span></div>
                    }).collect_view()}
                </div>
            </span>
        </When>
    }
}

#[component]
fn StatusBar() -> impl IntoView {
    let s = store();
    view! {
        <When when=rx(move || s.console_open.get())><ConsolePanel /></When>
        <When when=rx(move || s.palette.get())><Palette /></When>
        <footer class="statusbar">
            <span class=rx(move || if s.online.get() { "sync on" } else { "sync off" })>
                {move || if s.online.get() { "● Synced" } else { "● Offline — reconnecting…" }}
            </span>
            <span class="muted">{move || {
                let r = s.role();
                if r.can_edit() { String::new() } else { "View only".to_string() }
            }}</span>
            <AiChip />
            <span class="spacer"></span>
            <span class="muted">{move || if api::is_desktop() { "Requests sent from this PC" } else { "Requests sent via server" }}</span>
            {load_ms().map(|ms| view! { <span class="muted load-ms" title="Time from opening to a running app. Rust compiled to WebAssembly.">{format!("ready in {ms} ms")}</span> })}
            <button class="link small" class:active=rx(move || s.console_open.get()) title="Console (Alt+Ctrl+C): requests sent and what scripts logged"
                on:click=ev_fn(leptos::ev::click, move |_| s.console_open.update(|o| *o = !*o))>
                {move || {
                    let errors = s.console.with(|c| c.iter().filter(|l| l.level == "error").count());
                    if errors > 0 { format!("Console ({errors} ⚠)") } else { "Console".to_string() }
                }}
            </button>
            <button class="link small" title="Manage Cookies" on:click=ev_fn(leptos::ev::click, move |_| s.modal.set(Some(Modal::Cookies)))>"Cookies"</button>
            <button class="link small" title="Global variables (pm.globals)" on:click=ev_fn(leptos::ev::click, move |_| s.modal.set(Some(Modal::Globals)))>"Globals"</button>
            <button class="link small" title="Your secrets, kept in this browser (pm.vault)" on:click=ev_fn(leptos::ev::click, move |_| s.modal.set(Some(Modal::Vault)))>"Vault"</button>
            <button class="link small" on:click=ev_fn(leptos::ev::click, move |_| s.modal.set(Some(Modal::Shortcuts)))>"Shortcuts"</button>
            <button class="icon-btn layout-btn" title="Layout" on:click=ev_fn(leptos::ev::click, move |ev: leptos::ev::MouseEvent| layout_menu(ev.client_x() as f64, ev.client_y() as f64))>{icon("layout")}</button>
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

/// The Console, as in Postman: every request sent (method, URL, status, time, size) and
/// what scripts printed. Kept in memory only, at most 500 lines.
#[component]
fn ConsolePanel() -> impl IntoView {
    let s = store();
    let filter = RwSignal::new(String::new());
    // Postman's "All Logs" menu
    let level = RwSignal::new("all".to_string());
    let open = RwSignal::new(std::collections::HashSet::<u64>::new());
    let raw = RwSignal::new(false);
    let list = NodeRef::<leptos::html::Div>::new();
    Effect::new(move |_| {
        s.console.track();
        if let Some(el) = list.get() {
            el.set_scroll_top(el.scroll_height());
        }
    });
    let copy_all = move |_| {
        let text = s.console.with_untracked(|c| c.iter().map(|l| format!("{} {}", crate::util::clock(l.at), l.text)).collect::<Vec<_>>().join("\n"));
        leptos::task::spawn_local(async move {
            if crate::api::copy_text(text).await {
                s.toast("Console copied");
            }
        });
    };
    view! {
        <div class="console-panel">
            <div class="console-head">
                <span class="console-tab active">"Console"</span>
                <input class="console-filter" placeholder="Search messages" prop:value=rx(move || filter.get()) on:input=ev_fn(leptos::ev::input, move |ev| filter.set(event_target_value(&ev))) />
                <span class="spacer"></span>
                <select class="sel console-level" prop:value=rx(move || level.get()) on:change=ev_fn(leptos::ev::change, move |ev| level.set(event_target_value(&ev)))>
                    <option value="all">"All Logs"</option>
                    <option value="request">"Network"</option>
                    <option value="log">"Log"</option>
                    <option value="info">"Info"</option>
                    <option value="warn">"Warning"</option>
                    <option value="error">"Error"</option>
                </select>
                <button class="btn small" on:click=ev_fn(leptos::ev::click, move |_| { s.console.set(vec![]); open.set(Default::default()) })>"Clear"</button>
                <button class="icon-btn" title="Copy all" on:click=ev_fn(leptos::ev::click, copy_all)>{icon("copy")}</button>
                <button class="icon-btn" title="Close (Alt+Ctrl+C)" on:click=ev_fn(leptos::ev::click, move |_| s.console_open.set(false))>"×"</button>
            </div>
            // newest at the bottom, as in Postman; stays scrolled to the end while new lines come in
            <div class="console-lines" node_ref=list>
                {move || {
                    let f = filter.get().to_lowercase();
                    let lv = level.get();
                    let lines = s.console.with(|c| c.iter().filter(|l| (lv == "all" || l.level == lv) && (f.is_empty() || l.text.to_lowercase().contains(&f))).cloned().collect::<Vec<_>>());
                    if lines.is_empty() {
                        return view! { <p class="muted small console-empty">"Send a request: it shows here, with anything scripts log (console.log)."</p> }.into_any();
                    }
                    lines.into_iter().map(|l| {
                        let id = l.id;
                        match l.detail.clone() {
                            Some(d) => {
                                let is_open = move || open.with(|o| o.contains(&id));
                                let bad = l.status == 0 || l.status >= 400;
                                view! {
                                    <div class="cline req-line" class:bad=bad>
                                        <div class="cline-head" on:click=ev_fn(leptos::ev::click, move |_| open.update(|o| if !o.remove(&id) { o.insert(id); }))>
                                            <span class="caret">{move || if is_open() { "▾" } else { "▸" }}</span>
                                            <span class="cmethod">{d.method.clone()}</span>
                                            <span class="curl">{d.url.clone()}</span>
                                            <span class="spacer"></span>
                                            <span class="cstatus" class:bad=bad>{if l.status == 0 { "Error".to_string() } else { l.status.to_string() }}</span>
                                            <span class="ctime">{format!("{} ms", d.time_ms)}</span>
                                        </div>
                                        <When when=rx(is_open)>
                                            <ReqLogView d=d.clone() raw=raw />
                                        </When>
                                    </div>
                                }.into_any()
                            }
                            None => {
                                let cls = match l.level.as_str() { "error" => "cline line error", "warn" => "cline line warn", "info" => "cline line info", _ => "cline line" };
                                view! { <div class=cls><span class="time">{crate::util::clock(l.at)}</span><pre>{l.text}</pre></div> }.into_any()
                            }
                        }
                    }).collect_view().into_any()
                }}
            </div>
        </div>
    }
}

/// An expanded request in the Console: Network, Request Headers / Body, Response Headers / Body.
#[component]
fn ReqLogView(d: std::sync::Arc<crate::store::ReqLog>, raw: RwSignal<bool>) -> impl IntoView {
    let section = |title: &'static str, rows: Vec<(String, String)>| {
        let open = RwSignal::new(true);
        view! {
            <div class="csec">
                <div class="csec-title" on:click=ev_fn(leptos::ev::click, move |_| open.update(|o| *o = !*o))>{move || if open.get() { "▾ " } else { "▸ " }}{title}</div>
                <When when=rx(move || open.get())>
                    {rows.iter().map(|(k, v)| view! { <div class="ckv"><span class="ck">{format!("{k}:")}</span><span class="cv">{v.clone()}</span></div> }).collect_view()}
                </When>
            </div>
        }
    };
    let body = |title: &'static str, text: String| (!text.is_empty()).then(|| {
        let open = RwSignal::new(true);
        view! {
            <div class="csec">
                <div class="csec-title" on:click=ev_fn(leptos::ev::click, move |_| open.update(|o| *o = !*o))>{move || if open.get() { "▾ " } else { "▸ " }}{title}</div>
                <When when=rx(move || open.get())><pre class="cbody">{text.clone()}</pre></When>
            </div>
        }
    });
    let raw_text = {
        let d = d.clone();
        move || {
            let mut t = format!("{} {}\n", d.method, d.url);
            for (k, v) in &d.req_headers { t += &format!("{k}: {v}\n"); }
            if !d.req_body.is_empty() { t += &format!("\n{}\n", d.req_body); }
            t += "\n";
            for (k, v) in &d.resp_headers { t += &format!("{k}: {v}\n"); }
            if !d.resp_body.is_empty() { t += &format!("\n{}", d.resp_body); }
            t
        }
    };
    let network = vec![
        ("Time".to_string(), format!("{} ms", d.time_ms)),
        ("Size".to_string(), crate::util::fmt_size(d.size)),
    ];
    view! {
        <div class="cdetail">
            <button class="link small craw" on:click=ev_fn(leptos::ev::click, move |_| raw.update(|r| *r = !*r))>{move || if raw.get() { "Show pretty log" } else { "Show raw log" }}</button>
            {move || if raw.get() {
                view! { <pre class="cbody">{raw_text()}</pre> }.into_any()
            } else {
                view! {
                    {d.error.clone().map(|e| view! { <div class="cerr">{e}</div> })}
                    {section("Network", network.clone())}
                    {section("Request Headers", d.req_headers.clone())}
                    {body("Request Body", d.req_body.clone())}
                    {(!d.resp_headers.is_empty()).then(|| section("Response Headers", d.resp_headers.clone()))}
                    {body("Response Body", d.resp_body.clone())}
                }.into_any()
            }}
        </div>
    }
}

/// Search everything, like Postman's search bar (Ctrl+K): requests (by name or URL), folders,
/// collections, environments, and a few commands. ↑ ↓ Enter, Esc.
#[component]
fn Palette() -> impl IntoView {
    let s = store();
    let q = RwSignal::new(String::new());
    let sel = RwSignal::new(0usize);
    let input = NodeRef::<leptos::html::Input>::new();
    Effect::new(move |_| if let Some(i) = input.get() { let _ = i.focus(); });
    #[derive(Clone, PartialEq)]
    enum Hit { Item(String), Col(String), Env(String), Cmd(&'static str) }
    // (kind label, title, detail, method, hit)
    let results = Memo::new(move |_| {
        let t = q.get().trim().to_lowercase();
        let mut out: Vec<(i32, &'static str, String, String, String, Hit)> = vec![];
        let score = |name: &str| -> Option<i32> {
            let n = name.to_lowercase();
            if t.is_empty() { Some(0) } else if n.starts_with(&t) { Some(3) } else if n.split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(&t)) { Some(2) } else if n.contains(&t) { Some(1) } else { None }
        };
        let cols = s.collections.get();
        let col_name = |id: &str| cols.iter().find(|c| c.id == id).map(|c| c.name.clone()).unwrap_or_default();
        for it in s.items.get().iter() {
            match &it.data {
                ItemData::Request(d) => {
                    let sc = score(&it.name).or_else(|| (!t.is_empty() && d.url.to_lowercase().contains(&t)).then_some(1));
                    if let Some(sc) = sc { out.push((sc, "Request", it.name.clone(), format!("{} · {}", col_name(&it.collection_id), d.url), d.method.clone(), Hit::Item(it.id.clone()))) }
                }
                ItemData::Folder(_) => if let (Some(sc), false) = (score(&it.name), t.is_empty()) { out.push((sc, "Folder", it.name.clone(), col_name(&it.collection_id), String::new(), Hit::Item(it.id.clone()))) },
            }
        }
        for c in cols.iter() {
            if let Some(sc) = score(&c.name) { out.push((sc, "Collection", c.name.clone(), String::new(), String::new(), Hit::Col(c.id.clone()))) }
        }
        for e in s.envs.get().iter() {
            if let Some(sc) = score(&e.name) { out.push((sc, "Environment", e.name.clone(), String::new(), String::new(), Hit::Env(e.id.clone()))) }
        }
        for (cmd, label) in [("new", "New Request"), ("import", "Import"), ("console", "Open Console"), ("cookies", "Manage Cookies"), ("settings", "Settings"), ("shortcuts", "Keyboard shortcuts")] {
            if let Some(sc) = score(label) { out.push((sc - 1, "Command", label.to_string(), String::new(), String::new(), Hit::Cmd(cmd))) }
        }
        sort_with(&mut out, |a, b| b.0.cmp(&a.0));
        out.truncate(40);
        out.into_iter().map(|(_, k, t, d, m, h)| (k, t, d, m, h)).collect::<Vec<_>>()
    });
    let pick = move |h: Hit| {
        s.palette.set(false);
        match h {
            Hit::Item(id) => {
                match s.item(&id) {
                    Some(it) if it.data.is_folder() => {
                        s.expand_to(&it);
                        s.expanded.update(|e| { e.insert(id.clone()); });
                        s.selected.set(Some(id));
                        s.panel.set(Panel::Collections);
                    }
                    Some(_) => s.open_item(&id, false),
                    None => {}
                }
            }
            Hit::Col(id) => s.open_collection_tab(&id),
            Hit::Env(id) => s.open_env_tab(&id),
            Hit::Cmd(c) => match c {
                "new" => s.new_request_tab(RequestData::default(), "Untitled Request"),
                "import" => s.modal.set(Some(Modal::Import)),
                "console" => s.console_open.set(true),
                "cookies" => s.modal.set(Some(Modal::Cookies)),
                "settings" => s.modal.set(Some(Modal::Settings)),
                _ => s.modal.set(Some(Modal::Shortcuts)),
            },
        }
    };
    let list = NodeRef::<leptos::html::Ul>::new();
    Effect::new(move |_| {
        let i = sel.get();
        if let Some(ul) = list.get() {
            if let Some(el) = ul.children().item(i as u32) {
                el.scroll_into_view_with_bool(false);
            }
        }
    });
    view! {
        <div class="palette-backdrop" on:mousedown=ev_fn(leptos::ev::mousedown, move |_| s.palette.set(false))></div>
        <div class="palette" role="dialog" aria-label="Search">
            <input node_ref=input placeholder="Search requests, collections, environments…" prop:value=rx(move || q.get())
                on:input=ev_fn(leptos::ev::input, move |ev| { q.set(event_target_value(&ev)); sel.set(0) })
                on:keydown=ev_fn(leptos::ev::keydown, move |ev: leptos::ev::KeyboardEvent| {
                    let n = results.with_untracked(|r| r.len());
                    match ev.key().as_str() {
                        "ArrowDown" if n > 0 => { ev.prevent_default(); sel.update(|x| *x = (*x + 1) % n) }
                        "ArrowUp" if n > 0 => { ev.prevent_default(); sel.update(|x| *x = (*x + n - 1) % n) }
                        "Enter" => {
                            ev.prevent_default();
                            if let Some(h) = results.with_untracked(|r| r.get(sel.get_untracked()).map(|x| x.4.clone())) { pick(h) }
                        }
                        _ => {}
                    }
                }) />
            <ul class="palette-list" node_ref=list>
                {move || {
                    let r = results.get();
                    if r.is_empty() {
                        return view! { <li class="muted small empty-hit">"No matches"</li> }.into_any();
                    }
                    r.into_iter().enumerate().map(|(i, (kind, title, detail, method, hit))| view! {
                        <li class:active=rx(move || sel.get() == i) on:mousemove=ev_fn(leptos::ev::mousemove, move |_| if sel.get_untracked() != i { sel.set(i) })
                            on:mousedown=ev_fn(leptos::ev::mousedown, move |ev| { ev.prevent_default(); pick(hit.clone()) })>
                            {if method.is_empty() {
                                view! { <span class="kind">{kind}</span> }.into_any()
                            } else {
                                view! { <span class=format!("mbadge {}", method_class(&method))>{method_short(&method)}</span> }.into_any()
                            }}
                            <span class="title">{title}</span>
                            <span class="detail muted">{detail}</span>
                        </li>
                    }).collect_view().into_any()
                }}
            </ul>
        </div>
    }
}

/// Right-click on a tab, as in Postman.
fn tab_menu(t: Tab, x: f64, y: f64) {
    let s = store();
    let menu = expect_context::<RwSignal<Option<Menu>>>();
    let cb = |f: Box<dyn Fn() + Send + Sync>| Callback::new(move |_| f());
    // close the given tabs; ones with unsaved edits stay (nothing is lost by accident)
    let close = move |keys: Vec<u64>| {
        let mut kept = 0;
        for k in keys {
            match s.tab_untracked(k) {
                Some(t) if t.dirty() && !s.can_autosave(t) => kept += 1,
                Some(_) => s.close_tab(k),
                None => {}
            }
        }
        if kept > 0 {
            s.toast(format!("{kept} tab{} with unsaved changes stayed open", if kept == 1 { "" } else { "s" }));
        }
    };
    let is_req = t.kind.with_value(|k| *k == TabKind::Request);
    let mut entries: Vec<(&'static str, Callback<()>, bool)> = vec![
        ("New Request", cb(Box::new(move || s.new_request_tab(RequestData::default(), "Untitled Request"))), false),
    ];
    if is_req {
        entries.push(("Duplicate Tab", cb(Box::new(move || s.new_request_tab(t.draft.get_untracked(), &format!("{} Copy", t.name.get_untracked())))), false));
    }
    if let Some(id) = t.item_id.get_untracked() {
        entries.push(("Reveal in Sidebar", cb(Box::new(move || if let Some(it) = s.item(&id) {
            s.panel.set(Panel::Collections);
            s.expand_to(&it);
            s.selected.set(Some(it.id));
        })), false));
    }
    entries.push(("-", cb(Box::new(|| {})), false));
    entries.push(("Close Tab", cb(Box::new(move || s.close_tab(t.key))), false));
    entries.push(("Force Close Tab", cb(Box::new(move || s.close_tab_now(t.key))), true));
    entries.push(("Close Other Tabs", cb(Box::new(move || close(s.tabs.with_untracked(|ts| ts.iter().filter(|x| x.key != t.key).map(|x| x.key).collect())))), false));
    entries.push(("Close Tabs to the Right", cb(Box::new(move || close(s.tabs.with_untracked(|ts| ts.iter().skip_while(|x| x.key != t.key).skip(1).map(|x| x.key).collect())))), false));
    entries.push(("Close All Tabs", cb(Box::new(move || close(s.tabs.with_untracked(|ts| ts.iter().map(|x| x.key).collect())))), false));
    // closes without saving, as in Postman
    entries.push(("Force Close All Tabs", cb(Box::new(move || for k in s.tabs.with_untracked(|ts| ts.iter().map(|x| x.key).collect::<Vec<_>>()) { s.close_tab_now(k) })), true));
    menu.set(Some(Menu { x, y, entries }));
}

/// The footer's layout menu, as in Postman.
fn layout_menu(x: f64, y: f64) {
    let s = store();
    let menu = expect_context::<RwSignal<Option<Menu>>>();
    let tick = |on: bool, a: &'static str, b: &'static str| if on { a } else { b };
    let entries: Vec<(&'static str, Callback<()>, bool)> = vec![
        (tick(s.two_pane.get_untracked(), "✓ Two-pane view   Ctrl+Alt+V", "Two-pane view   Ctrl+Alt+V"), Callback::new(move |_| s.toggle_two_pane()), false),
        (tick(!s.sidebar_hidden.get_untracked(), "✓ Left sidebar   Ctrl+\\", "Left sidebar   Ctrl+\\"), Callback::new(move |_| s.toggle_sidebar()), false),
        (tick(s.console_open.get_untracked(), "✓ Console   Ctrl+Alt+C", "Console   Ctrl+Alt+C"), Callback::new(move |_| s.console_open.update(|o| *o = !*o)), false),
        ("-", Callback::new(|_| {}), false),
        ("Reset layout", Callback::new(move |_| {
            if s.two_pane.get_untracked() { s.toggle_two_pane() }
            if s.sidebar_hidden.get_untracked() { s.toggle_sidebar() }
            s.console_open.set(false);
            s.split.set(0.5);
            crate::api::ls_set("af.split", "0.5");
        }), false),
    ];
    // open upwards from the footer
    menu.set(Some(Menu { x: x - 230.0, y: y - 170.0, entries }));
}

/// Desktop: which place the app works in, as in Postman's workspace switcher: "This computer"
/// (no server) or one of any number of team servers. Switching restarts the app on it.
#[component]
fn ConnSwitcher() -> impl IntoView {
    let open = RwSignal::new(false);
    let list = RwSignal::new(api::conns());
    let cur = api::active_conn();
    let is_local = cur == api::LOCAL;
    let label = if is_local {
        "This computer".to_string()
    } else {
        format!("{}", list.with_untracked(|l| l.iter().find(|c| c.id == cur).map(|c| c.name.clone())).unwrap_or_else(|| "Team server".into()))
    };
    let cur2 = cur.clone();
    view! {
        <div class="dropdown conn-switch">
            <button class="btn ghost conn-btn" title="Where your work is kept: this computer, or a team server" on:click=ev_fn(leptos::ev::click, move |_| open.update(|o| *o = !*o))>{if is_local { icon("laptop").into_any() } else { icon("globe").into_any() }}" "{label}" ▾"</button>
            <When when=rx(move || open.get())>
                <div class="menu-backdrop" on:click=ev_fn(leptos::ev::click, move |_| open.set(false))></div>
                <div class="dropdown-menu right conn-menu">
                    <div class="menu-title">"Work on"</div>
                    <button class="menu-item" on:click=ev_fn(leptos::ev::click, move |_| { open.set(false); if api::active_conn() != api::LOCAL { api::switch_conn(api::LOCAL) } })>
                        <span class="check">{if cur2 == api::LOCAL { "✓" } else { "" }}</span>{icon("laptop")}" This computer"<span class="muted small">" · no server"</span>
                    </button>
                    {move || list.get().into_iter().map(|c| {
                        let id = c.id.clone();
                        let id2 = c.id.clone();
                        let on = api::active_conn() == c.id;
                        view! {
                            <div class="conn-row">
                                <button class="menu-item" title=c.url.clone() on:click=ev_fn(leptos::ev::click, move |_| { open.set(false); if !on { api::switch_conn(&id) } })>
                                    <span class="check">{if on { "✓" } else { "" }}</span>{icon("globe")}" "{c.name.clone()}
                                </button>
                                <button class="icon-btn small" title="Remove this server from the app (your data on it stays)"
                                    on:click=ev_fn(leptos::ev::click, move |_| { api::remove_server(&id2); list.set(api::conns()) })>"×"</button>
                            </div>
                        }
                    }).collect_view()}
                    <div class="menu-sep"></div>
                    <button class="menu-item" on:click=ev_fn(leptos::ev::click, move |_| { open.set(false); api::add_server() })>{icon("plus")}" Add a team server…"</button>
                </div>
            </When>
        </div>
    }
}
