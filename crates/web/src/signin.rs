//! Sign-in extras: the single sign-on button and its return, two-step sign-in in Account,
//! and the admin's "Sign-in methods" (single sign-on, company directory).
use crate::api;
use crate::store::*;
use crate::util::{ev_fn, rx, When};
use leptos::prelude::*;
use leptos::task::spawn_local;
use apiferry_core::Me;
use serde_json::{json, Value};

/// Back from the provider: `#sso=<one-time code>` becomes a session, `#sso_error=` a message.
pub fn pick_up(err: RwSignal<String>) {
    let Some(w) = web_sys::window() else { return };
    let hash = w.location().hash().unwrap_or_default();
    let clear = || {
        if let Ok(h) = w.history() {
            let _ = h.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&w.location().pathname().unwrap_or_else(|_| "/".into())));
        }
    };
    if let Some(e) = hash.strip_prefix("#sso_error=") {
        err.set(js_sys::decode_uri_component(e).map(String::from).unwrap_or_else(|_| e.to_string()));
        clear();
    } else if let Some(code) = hash.strip_prefix("#sso=") {
        let code = code.to_string();
        clear();
        spawn_local(async move {
            match api::post::<Value>("/sso/exchange", &json!({ "code": code })).await {
                Ok(v) => {
                    if let Some(t) = v.get("token").and_then(|t| t.as_str()) {
                        api::set_token(t);
                        match api::get::<Me>("/me").await {
                            Ok(me) => store().signed_in(me),
                            Err(e) => err.set(e.msg),
                        }
                    }
                }
                Err(e) => err.set(e.msg),
            }
        });
    }
}

/// Where the provider sends the browser to start: the desktop app asks to come back to itself.
pub fn start_url() -> String {
    let back = if api::is_desktop() {
        web_sys::window().and_then(|w| w.location().origin().ok()).map(|o| format!("?return={}", String::from(js_sys::encode_uri_component(&o)))).unwrap_or_default()
    } else {
        String::new()
    };
    format!("{}/api/sso/start{back}", api::base())
}

/// Account → Two-step sign-in.
#[component]
pub fn TwoStep() -> impl IntoView {
    let s = store();
    let on = RwSignal::new(None::<bool>);
    let setup = RwSignal::new(None::<(String, String)>);
    let code = RwSignal::new(String::new());
    spawn_local(async move {
        if let Ok(v) = api::get::<Value>("/me/2fa").await {
            on.set(v["enabled"].as_bool());
        }
    });
    let act = move |path: &'static str| {
        let body = json!({ "code": code.get_untracked() });
        spawn_local(async move {
            match api::post::<Value>(path, &body).await {
                Ok(v) if path.ends_with("setup") => setup.set(Some((v["secret"].as_str().unwrap_or("").to_string(), v["uri"].as_str().unwrap_or("").to_string()))),
                Ok(v) => {
                    let e = v["enabled"].as_bool().unwrap_or(false);
                    on.set(Some(e));
                    setup.set(None);
                    code.set(String::new());
                    s.toast(if e { "Two-step sign-in is on" } else { "Two-step sign-in is off" });
                }
                Err(e) => s.error(e.msg),
            }
        });
    };
    let code_box = move || view! {
        <input class="num otp" inputmode="numeric" autocomplete="one-time-code" maxlength="7" placeholder="6-digit code"
            prop:value=rx(move || code.get()) on:input=ev_fn(leptos::ev::input, move |ev| code.set(event_target_value(&ev))) />
    };
    view! {
        <div class="sub-label">"Two-step sign-in"</div>
        <When when=rx(move || on.get() == Some(true))>
            <p class="muted small">"On: signing in with your password also asks for a code from your authenticator app."</p>
            <div class="inline">{code_box()}<button class="btn" on:click=ev_fn(leptos::ev::click, move |_| act("/me/2fa/disable"))>"Turn off"</button></div>
        </When>
        <When when=rx(move || on.get() == Some(false) && setup.with(|x| x.is_none()))>
            <p class="muted small">"Ask for a code from an authenticator app (Google Authenticator, Microsoft Authenticator, 1Password...) when you sign in with your password."</p>
            <button class="btn" on:click=ev_fn(leptos::ev::click, move |_| act("/me/2fa/setup"))>"Set up"</button>
        </When>
        <When when=rx(move || setup.with(|x| x.is_some()))>
            <p class="muted small">"In your authenticator app, add an account and enter this setup key (or open the link on a phone that has the app). Then type the code it shows."</p>
            <p><code class="otp-key">{move || setup.with(|x| x.as_ref().map(|x| x.0.clone()).unwrap_or_default())}</code>
                " "<a class="small" href=rx(move || setup.with(|x| x.as_ref().map(|x| x.1.clone()).unwrap_or_default()))>"Open in app"</a></p>
            <div class="inline">{code_box()}<button class="btn primary" on:click=ev_fn(leptos::ev::click, move |_| act("/me/2fa/enable"))>"Turn on"</button></div>
        </When>
    }
}

fn field(label: &'static str, hint: &'static str, v: RwSignal<Value>, key: &'static str, kind: &'static str) -> impl IntoView {
    let (sec, k) = key.split_once('.').unwrap_or(("", key));
    view! {
        <label class="setting">
            <span><b>{label}</b><br /><span class="muted small">{hint}</span></span>
            {if kind == "check" {
                view! { <input type="checkbox" prop:checked=rx(move || v.with(|v| v[sec][k].as_bool().unwrap_or(false)))
                    on:change=ev_fn(leptos::ev::change, move |ev| { let c = event_target_checked(&ev); v.update(|v| v[sec][k] = json!(c)) }) /> }.into_any()
            } else {
                view! { <input class="wide-in" type=kind spellcheck="false" prop:value=rx(move || v.with(|v| v[sec][k].as_str().unwrap_or("").to_string()))
                    on:input=ev_fn(leptos::ev::input, move |ev| { let t = event_target_value(&ev); v.update(|v| v[sec][k] = json!(t)) }) /> }.into_any()
            }}
        </label>
    }
}

/// Settings → Sign-in methods (admins).
#[component]
pub fn SigninAdmin() -> impl IntoView {
    let s = store();
    let v = RwSignal::new(Value::Null);
    let open = RwSignal::new(false);
    let load = move || spawn_local(async move {
        match api::get::<Value>("/admin/signin").await {
            Ok(x) => v.set(x),
            Err(e) => s.error(e.msg),
        }
    });
    let save = move |sec: &'static str| {
        let body = json!({ sec: v.with_untracked(|v| v[sec].clone()) });
        spawn_local(async move {
            match api::put::<Value>("/admin/signin", &body).await {
                Ok(_) => s.toast("Saved"),
                Err(e) => s.error(e.msg),
            }
        });
    };
    view! {
        <div class="sub-label">"SIGN-IN METHODS"</div>
        <When when=rx(move || !open.get())>
            <p class="muted"><button class="link" on:click=ev_fn(leptos::ev::click, move |_| { open.set(true); load() })>"Single sign-on and company directory"</button></p>
        </When>
        <When when=rx(move || open.get() && !v.with(|v| v.is_null()))>
            <p class="muted small">"Single sign-on works with any OpenID Connect provider: Google Workspace, Microsoft Entra ID, Okta, Keycloak, Authentik. Register Apiferry there as a web application with this redirect URI: "
                <code>{move || v.with(|v| v["redirect_uri"].as_str().unwrap_or("").to_string())}</code></p>
            {field("Single sign-on", "Show a \"Sign in with...\" button.", v, "sso.enabled", "check")}
            {field("Button name", "e.g. Google, Microsoft, Okta", v, "sso.name", "text")}
            {field("Issuer URL", "https://accounts.google.com, https://login.microsoftonline.com/<tenant>/v2.0", v, "sso.issuer", "url")}
            {field("Client ID", "From the provider's app registration.", v, "sso.client_id", "text")}
            {field("Client secret", "Kept on the server; never shown again.", v, "sso.client_secret", "password")}
            {field("Allowed email domains", "Comma separated, e.g. company.com. Empty: any.", v, "sso.domains", "text")}
            {field("Make accounts on first sign-in", "Off: only people an admin added can sign in.", v, "sso.auto_create", "check")}
            {field("Passwords too", "Off: everyone uses single sign-on (admins can still use their password).", v, "sso.allow_password", "check")}
            {field("Public address", "How people open Apiferry, e.g. https://api.company.com. Empty: from the browser's address.", v, "sso.public_url", "url")}
            <p><button class="btn primary" on:click=ev_fn(leptos::ev::click, move |_| save("sso"))>"Save single sign-on"</button></p>
            <p class="muted small">"Company directory (LDAP or Active Directory): people sign in with their directory email or username and password."</p>
            {field("Directory sign-in", "Check passwords against the directory.", v, "ldap.enabled", "check")}
            {field("Directory address", "ldaps://dc.company.local or ldap://dc.company.local:389", v, "ldap.url", "text")}
            {field("Bind name", "{user}@company.local (Active Directory) or uid={user},ou=people,dc=company,dc=local", v, "ldap.bind_dn", "text")}
            {field("Email domain", "For people who type only a username, e.g. company.com", v, "ldap.domain", "text")}
            {field("Make accounts on first sign-in", "Off: only people an admin added can sign in.", v, "ldap.auto_create", "check")}
            {field("Accept a self-signed certificate", "For an internal directory server.", v, "ldap.insecure", "check")}
            <p><button class="btn primary" on:click=ev_fn(leptos::ev::click, move |_| save("ldap"))>"Save directory"</button></p>
        </When>
    }
}

/// Sign-in screen: "Forgot password?", for people who can't get an email. An admin approves and
/// tells them a short code; the code sets a new password.
#[component]
pub fn Forgot(email: RwSignal<String>, password: RwSignal<String>) -> impl IntoView {
    let s = store();
    let open = RwSignal::new(false);
    let have_code = RwSignal::new(false);
    let (code, new_pw) = (RwSignal::new(String::new()), RwSignal::new(String::new()));
    let (busy, msg) = (RwSignal::new(false), RwSignal::new(String::new()));
    let ask = move |_| {
        let em = email.get_untracked();
        if em.trim().is_empty() {
            msg.set("Type your email in the box above first.".into());
            return;
        }
        busy.set(true);
        msg.set(String::new());
        spawn_local(async move {
            match api::post::<Value>("/auth/forgot", &json!({ "email": em })).await {
                Ok(v) => {
                    have_code.set(true);
                    let m = v["minutes"].as_i64().unwrap_or(30);
                    s.toast(format!("Asked. When an admin tells you the code, type it below (it works for {m} minutes after they approve)."));
                }
                Err(e) => msg.set(e.msg),
            }
            busy.set(false);
        });
    };
    let reset = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let (em, pw) = (email.get_untracked(), new_pw.get_untracked());
        busy.set(true);
        msg.set(String::new());
        spawn_local(async move {
            match api::post::<Value>("/auth/reset", &json!({ "email": em, "code": code.get_untracked(), "password": pw })).await {
                Ok(_) => {
                    password.set(pw.clone());
                    match api::post::<Value>("/auth/login", &json!({ "email": em, "password": pw, "code": "" })).await {
                        Ok(v) => {
                            if let Some(t) = v.get("token").and_then(|t| t.as_str()) {
                                api::set_token(t);
                                match api::get::<Me>("/me").await {
                                    Ok(me) => s.signed_in(me),
                                    Err(e) => msg.set(e.msg),
                                }
                            }
                        }
                        Err(e) => {
                            open.set(false);
                            s.toast("Password set. Sign in with it.");
                            if e.body.get("need_code").and_then(|x| x.as_bool()) == Some(true) {
                                msg.set(e.msg);
                            }
                        }
                    }
                }
                Err(e) => msg.set(e.msg),
            }
            busy.set(false);
        });
    };
    let cmd = "apiferry-server --reset-password you@example.com";
    view! {
        <When when=rx(move || !open.get())>
            <button type="button" class="link small" on:click=ev_fn(leptos::ev::click, move |_| open.set(true))>"Forgot password?"</button>
        </When>
        <When when=rx(move || open.get())>
            <div class="auth-form">
                <p class="hint">"Type your email above, then ask your admins. One of them approves and tells you a short code."</p>
                <div class="inline">
                    <button type="button" class="btn" disabled=rx(move || busy.get()) on:click=ev_fn(leptos::ev::click, ask)>"Ask my admins"</button>
                    <button type="button" class="btn" on:click=ev_fn(leptos::ev::click, move |_| have_code.set(true))>"I have a code"</button>
                </div>
                <When when=rx(move || have_code.get())>
                    <form on:submit=ev_fn(leptos::ev::submit, reset)>
                        <label class="field"><span>"Code from your admin, e.g. K7M-P2X"</span>
                            <input required class="code-font" autocomplete="off" spellcheck="false" autocapitalize="characters" placeholder="K7M-P2X"
                                prop:value=rx(move || code.get()) on:input=ev_fn(leptos::ev::input, move |ev| code.set(event_target_value(&ev))) /></label>
                        <label class="field"><span>"New password (8 characters or more)"</span>
                            <input type="password" required minlength="8" autocomplete="new-password"
                                prop:value=rx(move || new_pw.get()) on:input=ev_fn(leptos::ev::input, move |ev| new_pw.set(event_target_value(&ev))) /></label>
                        <button class="btn primary wide" type="submit" disabled=rx(move || busy.get())>"Set password and sign in"</button>
                    </form>
                </When>
                <When when=rx(move || !msg.get().is_empty())><div class="form-error">{move || msg.get()}</div></When>
                <details>
                    <summary class="muted small">"You are the only admin?"</summary>
                    <p class="hint">"On the server PC, run this with your email:"</p>
                    <div class="inline">
                        <code class="code-font">{cmd}</code>
                        <button type="button" class="btn small" on:click=ev_fn(leptos::ev::click, move |_| spawn_local(async move { if api::copy_text(cmd.to_string()).await { store().toast("Copied") } }))>"Copy"</button>
                    </div>
                </details>
                <button type="button" class="link small" on:click=ev_fn(leptos::ev::click, move |_| { open.set(false); have_code.set(false); msg.set(String::new()) })>"Back to sign in"</button>
            </div>
        </When>
    }
}

/// Settings → Back up to Git (admins): every team workspace as readable files in a Git folder on the server.
#[component]
pub fn GitBackupAdmin() -> impl IntoView {
    let s = store();
    let v = RwSignal::new(Value::Null);
    let load = move || spawn_local(async move {
        match api::get::<Value>("/admin/git-backup").await {
            Ok(x) => v.set(x),
            Err(e) => s.error(e.msg),
        }
    });
    load();
    let set = move |k: &'static str, x: Value| v.update(|v| v["config"][k] = x);
    let text = move |k: &'static str| v.with(|v| v["config"][k].as_str().unwrap_or("").to_string());
    let flag = move |k: &'static str| v.with(|v| v["config"][k].as_bool().unwrap_or(false));
    let save = move |_| {
        let body = v.with_untracked(|v| v["config"].clone());
        let on = body["on"].as_bool().unwrap_or(false);
        spawn_local(async move {
            match api::put::<Value>("/admin/git-backup", &body).await {
                Ok(_) => {
                    s.toast(if on { "Team backup saved. It runs now and after changes." } else { "Team backup is off" });
                    load();
                }
                Err(e) => s.error(e.msg),
            }
        });
    };
    view! {
        <div class="sub-label">"Back up to Git"</div>
        <p class="muted small">"Every team workspace as readable files in a Git folder on the server machine, committed a few seconds after changes. Personal workspaces are not included. Off by default."</p>
        <When when=rx(move || v.with(|v| v["git"].as_bool() == Some(false)))>
            <p class="muted small">"Git isn't installed on the server machine, so this is off."</p>
        </When>
        <When when=rx(move || v.with(|v| v["git"].as_bool() == Some(true)))>
            <label class="setting">
                <span><b>"Back up team workspaces"</b></span>
                <input type="checkbox" prop:checked=rx(move || flag("on")) on:change=ev_fn(leptos::ev::change, move |ev| set("on", json!(event_target_checked(&ev)))) />
            </label>
            <label class="field"><span>"Folder on the server"</span>
                <input class="wide-in" spellcheck="false" placeholder="~/apiferry-team-backup" prop:value=rx(move || text("folder"))
                    on:input=ev_fn(leptos::ev::input, move |ev| set("folder", json!(event_target_value(&ev)))) />
            </label>
            <label class="field"><span>"Push to"</span>
                <input class="wide-in" spellcheck="false" placeholder="optional: git@github.com:company/api-backup.git" prop:value=rx(move || text("remote"))
                    on:input=ev_fn(leptos::ev::input, move |ev| set("remote", json!(event_target_value(&ev)))) />
            </label>
            <p class="muted small">"Use a private repository. Pushing uses the Git sign-in set up for the account that runs the server."</p>
            <label class="setting">
                <span><b>"Include tokens, passwords and secret variables"</b></span>
                <input type="checkbox" prop:checked=rx(move || flag("secrets")) on:change=ev_fn(leptos::ev::change, move |ev| set("secrets", json!(event_target_checked(&ev)))) />
            </label>
            <When when=rx(move || flag("secrets"))>
                <p class="small" style="color:var(--danger, #e5534b)">"Anyone who can read the folder or the repository can use them."</p>
            </When>
            <p><button class="btn primary" disabled=rx(move || flag("on") && text("folder").trim().is_empty()) on:click=ev_fn(leptos::ev::click, save)>"Save"</button></p>
            {move || v.with(|v| v["last"].as_object().map(|l| view! {
                <p class="muted small">{format!("Last backup: {} · {}", l.get("msg").and_then(|m| m.as_str()).unwrap_or(""), crate::util::ago(l.get("at").and_then(|a| a.as_i64()).unwrap_or(0)))}</p>
            }))}
        </When>
    }
}
