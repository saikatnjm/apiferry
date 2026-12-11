//! Reusable editors: key/value table, auth editor, body editor, code area.
use crate::util::{each, ev_fn, rx, When};
use apiferry_core::*;
use leptos::prelude::*;
use wasm_bindgen::JsCast;

/// Postman-style table: checkbox, Key, Value, Description, always one empty row at the end.
#[component]
pub fn KvTable(
    #[prop(into)] rows: Signal<Vec<KV>>,
    on_change: Callback<Vec<KV>>,
    #[prop(optional)] readonly: bool,
    #[prop(default = "Key")] key_label: &'static str,
    #[prop(default = "Value")] value_label: &'static str,
    #[prop(default = true)] description: bool,
) -> impl IntoView {
    let count = Memo::new(move |_| rows.with(|r| r.len()) + if readonly { 0 } else { 1 });
    let edit = move |i: usize, f: &dyn Fn(&mut KV)| {
        let mut r = rows.get_untracked();
        while r.len() <= i {
            r.push(KV { enabled: true, ..Default::default() });
        }
        f(&mut r[i]);
        on_change.run(r);
    };
    view! {
        <table class="kv">
            <thead>
                <tr>
                    <th class="chk"></th>
                    <th>{key_label}</th>
                    <th>{value_label}</th>
                    {description.then(|| view! { <th>"Description"</th> })}
                    <th class="x"></th>
                </tr>
            </thead>
            <tbody>
                {each(move || 0..count.get(), |i| *i, move |i| view! {
                    {
                        let get = move |f: fn(&KV) -> String| rows.with(|r| r.get(i).map(f).unwrap_or_default());
                        let is_new = move || rows.with(|r| i >= r.len());
                        let enabled = move || rows.with(|r| r.get(i).map(|k| k.enabled).unwrap_or(true));
                        view! {
                            <tr class:off=rx(move || !enabled()) class:new=is_new>
                                <td class="chk">
                                    <When when=rx(move || !is_new())>
                                        <input type="checkbox" disabled=readonly
                                            prop:checked=enabled
                                            on:change=ev_fn(leptos::ev::change, move |ev| { let c = event_target_checked(&ev); edit(i, &|k| k.enabled = c) }) />
                                    </When>
                                </td>
                                <td><input class="cell" placeholder=key_label readonly=readonly spellcheck="false"
                                    prop:value=rx(move || get(|k| k.key.clone()))
                                    on:input=ev_fn(leptos::ev::input, move |ev| { let v = event_target_value(&ev); edit(i, &|k| k.key = v.clone()) }) /></td>
                                <td><input class="cell" placeholder=value_label readonly=readonly spellcheck="false"
                                    prop:value=rx(move || get(|k| k.value.clone()))
                                    on:input=ev_fn(leptos::ev::input, move |ev| { let v = event_target_value(&ev); edit(i, &|k| k.value = v.clone()) }) /></td>
                                {description.then(|| view! {
                                    <td><input class="cell" placeholder="Description" readonly=readonly
                                        prop:value=rx(move || get(|k| k.description.clone()))
                                        on:input=ev_fn(leptos::ev::input, move |ev| { let v = event_target_value(&ev); edit(i, &|k| k.description = v.clone()) }) /></td>
                                })}
                                <td class="x">
                                    <When when=rx(move || !is_new() && !readonly)>
                                        <button class="icon-btn del" title="Delete"
                                            on:click=ev_fn(leptos::ev::click, move |_| { let mut r = rows.get_untracked(); if i < r.len() { r.remove(i); } on_change.run(r) })>"×"</button>
                                    </When>
                                </td>
                            </tr>
                        }
                    }
                })}
            </tbody>
        </table>
    }
}

/// Auth editor. `allow_inherit` is false for collections (top of the chain).
#[component]
pub fn AuthEditor(
    #[prop(into)] auth: Signal<Auth>,
    on_change: Callback<Auth>,
    #[prop(default = true)] allow_inherit: bool,
    #[prop(into, optional)] inherited: Signal<String>,
) -> impl IntoView {
    let kind_m = Memo::new(move |_| auth.with(|a| match a {
        Auth::Inherit => "inherit",
        Auth::None => "none",
        Auth::Bearer { .. } => "bearer",
        Auth::Basic { .. } => "basic",
        Auth::ApiKey { .. } => "apikey",
        Auth::OAuth2 { .. } => "oauth2",
        Auth::Digest { .. } => "digest",
        Auth::AwsV4 { .. } => "awsv4",
        Auth::Other { .. } => "other",
    }));
    let kind = move || kind_m.get();
    let set_kind = move |k: String| {
        let cur = auth.get_untracked();
        let next = match k.as_str() {
            "inherit" => Auth::Inherit,
            "none" => Auth::None,
            "bearer" => Auth::Bearer { token: String::new() },
            "basic" => Auth::Basic { username: String::new(), password: String::new() },
            "apikey" => Auth::ApiKey { key: String::new(), value: String::new(), location: ApiKeyIn::Header },
            "oauth2" => Auth::OAuth2 {
                grant: "client_credentials".into(),
                token_url: String::new(),
                client_id: String::new(),
                client_secret: String::new(),
                scope: String::new(),
                username: String::new(),
                password: String::new(),
                client_auth: "header".into(),
                header_prefix: String::new(),
                access_token: String::new(),
            },
            "digest" => Auth::Digest { username: String::new(), password: String::new() },
            "awsv4" => Auth::AwsV4 { access_key: String::new(), secret_key: String::new(), session_token: String::new(), region: String::new(), service: String::new() },
            _ => cur.clone(),
        };
        if std::mem::discriminant(&next) != std::mem::discriminant(&cur) {
            on_change.run(next);
        }
    };
    let field = move |label: &'static str, get: fn(&Auth) -> String, set: fn(&mut Auth, String), secret: bool| {
        view! {
            <label class="field">
                <span>{label}</span>
                <input type=if secret { "password" } else { "text" } spellcheck="false" placeholder=label
                    prop:value=rx(move || auth.with(get))
                    on:input=ev_fn(leptos::ev::input, move |ev| { let mut a = auth.get_untracked(); set(&mut a, event_target_value(&ev)); on_change.run(a) }) />
            </label>
        }
    };
    view! {
        <div class="auth-editor">
            <div class="auth-type">
                <label class="field">
                    <span>"Auth Type"</span>
                    <select prop:value=kind on:change=ev_fn(leptos::ev::change, move |ev| set_kind(event_target_value(&ev)))>
                        {allow_inherit.then(|| view! { <option value="inherit">"Inherit auth from parent"</option> })}
                        <option value="none">"No Auth"</option>
                        <option value="bearer">"Bearer Token"</option>
                        <option value="basic">"Basic Auth"</option>
                        <option value="apikey">"API Key"</option>
                        <option value="oauth2">"OAuth 2.0"</option>
                        <option value="digest">"Digest Auth"</option>
                        <option value="awsv4">"AWS Signature"</option>
                        <When when=rx(move || kind() == "other")><option value="other">"Unsupported (kept from import)"</option></When>
                    </select>
                </label>
                <p class="hint">"The authorization header is generated when you send the request. Use {{variables}} to keep secrets in an environment."</p>
            </div>
            <div class="auth-fields">
                {move || match kind() {
                    "inherit" => view! { <p class="muted">"This request uses the auth of its parent: " <b>{move || inherited.get()}</b></p> }.into_any(),
                    "none" => view! { <p class="muted">"This request does not use any authorization."</p> }.into_any(),
                    "bearer" => field("Token", |a| if let Auth::Bearer { token } = a { token.clone() } else { String::new() },
                        |a, v| if let Auth::Bearer { token } = a { *token = v }, false).into_any(),
                    "basic" => view! {
                        {field("Username", |a| if let Auth::Basic { username, .. } = a { username.clone() } else { String::new() },
                            |a, v| if let Auth::Basic { username, .. } = a { *username = v }, false)}
                        {field("Password", |a| if let Auth::Basic { password, .. } = a { password.clone() } else { String::new() },
                            |a, v| if let Auth::Basic { password, .. } = a { *password = v }, true)}
                    }.into_any(),
                    "apikey" => view! {
                        {field("Key", |a| if let Auth::ApiKey { key, .. } = a { key.clone() } else { String::new() },
                            |a, v| if let Auth::ApiKey { key, .. } = a { *key = v }, false)}
                        {field("Value", |a| if let Auth::ApiKey { value, .. } = a { value.clone() } else { String::new() },
                            |a, v| if let Auth::ApiKey { value, .. } = a { *value = v }, false)}
                        <label class="field">
                            <span>"Add to"</span>
                            <select
                                prop:value=rx(move || if matches!(auth.get(), Auth::ApiKey { location: ApiKeyIn::Query, .. }) { "query" } else { "header" })
                                on:change=ev_fn(leptos::ev::change, move |ev| {
                                    let mut a = auth.get_untracked();
                                    if let Auth::ApiKey { location, .. } = &mut a {
                                        *location = if event_target_value(&ev) == "query" { ApiKeyIn::Query } else { ApiKeyIn::Header };
                                    }
                                    on_change.run(a)
                                })>
                                <option value="header">"Header"</option>
                                <option value="query">"Query Params"</option>
                            </select>
                        </label>
                    }.into_any(),
                    "oauth2" => view! { <OAuth2Editor auth=auth on_change=on_change /> }.into_any(),
                    "digest" => view! {
                        {field("Username", |a| if let Auth::Digest { username, .. } = a { username.clone() } else { String::new() },
                            |a, v| if let Auth::Digest { username, .. } = a { *username = v }, false)}
                        {field("Password", |a| if let Auth::Digest { password, .. } = a { password.clone() } else { String::new() },
                            |a, v| if let Auth::Digest { password, .. } = a { *password = v }, true)}
                        <p class="muted small">"Sent after the server's 401 challenge (MD5 or SHA-256, qop auth)."</p>
                    }.into_any(),
                    "awsv4" => view! {
                        {field("AccessKey", |a| if let Auth::AwsV4 { access_key, .. } = a { access_key.clone() } else { String::new() },
                            |a, v| if let Auth::AwsV4 { access_key, .. } = a { *access_key = v }, false)}
                        {field("SecretKey", |a| if let Auth::AwsV4 { secret_key, .. } = a { secret_key.clone() } else { String::new() },
                            |a, v| if let Auth::AwsV4 { secret_key, .. } = a { *secret_key = v }, true)}
                        {field("AWS Region", |a| if let Auth::AwsV4 { region, .. } = a { region.clone() } else { String::new() },
                            |a, v| if let Auth::AwsV4 { region, .. } = a { *region = v }, false)}
                        {field("Service Name", |a| if let Auth::AwsV4 { service, .. } = a { service.clone() } else { String::new() },
                            |a, v| if let Auth::AwsV4 { service, .. } = a { *service = v }, false)}
                        {field("Session Token", |a| if let Auth::AwsV4 { session_token, .. } = a { session_token.clone() } else { String::new() },
                            |a, v| if let Auth::AwsV4 { session_token, .. } = a { *session_token = v }, true)}
                        <p class="muted small">"Signed when sent. Empty region: us-east-1; empty service: execute-api."</p>
                    }.into_any(),
                    _ => view! { <p class="muted">{move || if let Auth::Other { kind, .. } = auth.get() { format!("\"{kind}\" auth was imported and is kept, but this version can't send it yet.") } else { String::new() }}</p> }.into_any(),
                }}
            </div>
        </div>
    }
}

/// Monospace text area: Tab inserts two spaces, no spellcheck.
#[component]
pub fn CodeArea(
    #[prop(into)] value: Signal<String>,
    on_change: Callback<String>,
    #[prop(optional)] placeholder: &'static str,
    #[prop(optional)] readonly: bool,
) -> impl IntoView {
    let on_key = move |ev: leptos::ev::KeyboardEvent| {
        if !readonly {
            tab_indent(&ev, on_change)
        }
    };
    view! {
        <textarea class="code" spellcheck="false" placeholder=placeholder readonly=readonly
            prop:value=rx(move || value.get())
            on:input=ev_fn(leptos::ev::input, move |ev| on_change.run(event_target_value(&ev)))
            on:keydown=ev_fn(leptos::ev::keydown, on_key)></textarea>
    }
}

/// Tab in a code box types two spaces instead of leaving the box.
pub fn tab_indent(ev: &leptos::ev::KeyboardEvent, on_change: Callback<String>) {
    if ev.key() != "Tab" || ev.ctrl_key() || ev.meta_key() {
        return;
    }
    ev.prevent_default();
    let Some(ta) = ev.target().and_then(|t| t.dyn_into::<web_sys::HtmlTextAreaElement>().ok()) else { return };
    let v = ta.value();
    let start = ta.selection_start().ok().flatten().unwrap_or(0) as usize;
    let end = ta.selection_end().ok().flatten().unwrap_or(0) as usize;
    // selection offsets are UTF-16 units
    let units: Vec<u16> = v.encode_utf16().collect();
    let (start, end) = (start.min(units.len()), end.min(units.len()));
    let mut out: Vec<u16> = units[..start].to_vec();
    out.extend("  ".encode_utf16());
    out.extend_from_slice(&units[end..]);
    let next = String::from_utf16_lossy(&out);
    ta.set_value(&next);
    let caret = (start + 2) as u32;
    let _ = ta.set_selection_range(caret, caret);
    on_change.run(next);
}

#[component]
pub fn BodyEditor(#[prop(into)] body: Signal<Body>, on_change: Callback<Body>, #[prop(optional)] readonly: bool, tab: crate::store::Tab) -> impl IntoView {
    // A memo, so typing inside a field does not rebuild (and unfocus) the mode's editor.
    let mode_m = Memo::new(move |_| body.with(|b| b.mode()));
    let mode = move || mode_m.get();
    // What each mode held, so a misclick on "none" doesn't wipe a body.
    let cache = StoredValue::new(std::collections::HashMap::<&'static str, Body>::new());
    let set_mode = move |m: &str| {
        let cur = body.get_untracked();
        if cur.mode() == m {
            return;
        }
        cache.update_value(|c| { c.insert(cur.mode(), cur.clone()); });
        if let Some(prev) = cache.with_value(|c| c.get(m).cloned()) {
            on_change.run(prev);
            return;
        }
        // keep text when switching between raw and graphql
        let text = match &cur {
            Body::Raw { text, .. } => text.clone(),
            Body::GraphQl { query, .. } => query.clone(),
            _ => String::new(),
        };
        on_change.run(match m {
            "none" => Body::None,
            "raw" => Body::Raw { text, lang: "json".into() },
            "urlencoded" => Body::UrlEncoded { fields: vec![] },
            "formdata" => Body::FormData { fields: vec![] },
            "binary" => Body::Binary { file_name: String::new(), data: String::new() },
            _ => Body::GraphQl { query: text, variables: String::new() },
        });
    };
    let radio = move |m: &'static str, label: &'static str| {
        view! {
            <label class="radio">
                <input type="radio" name="bodymode" disabled=readonly prop:checked=rx(move || mode_m.get() == m) on:change=ev_fn(leptos::ev::change, move |_| set_mode(m)) />
                {label}
            </label>
        }
    };
    let beautify = move |_| {
        if let Body::Raw { text, lang } = body.get_untracked() {
            if let Some(p) = crate::util::pretty_json(&text) {
                on_change.run(Body::Raw { text: p, lang });
            }
        }
    };
    view! {
        <div class="body-editor">
            <div class="body-modes">
                {radio("none", "none")}
                {radio("formdata", "form-data")}
                {radio("urlencoded", "x-www-form-urlencoded")}
                {radio("raw", "raw")}
                {radio("binary", "binary")}
                {radio("graphql", "GraphQL")}
                <When when=rx(move || mode_m.get() == "raw")>
                    <select class="lang" disabled=readonly
                        prop:value=rx(move || if let Body::Raw { lang, .. } = body.get() { lang } else { String::new() })
                        on:change=ev_fn(leptos::ev::change, move |ev| if let Body::Raw { text, .. } = body.get_untracked() { on_change.run(Body::Raw { text, lang: event_target_value(&ev) }) })>
                        <option value="text">"Text"</option>
                        <option value="javascript">"JavaScript"</option>
                        <option value="json">"JSON"</option>
                        <option value="html">"HTML"</option>
                        <option value="xml">"XML"</option>
                    </select>
                    <span class="spacer"></span>
                    <button class="link" on:click=ev_fn(leptos::ev::click, beautify)>"Beautify"</button>
                </When>
            </div>
            {move || match mode() {
                "none" => view! { <div class="empty-body">"This request does not have a body"</div> }.into_any(),
                "raw" => view! {
                    <CodeArea readonly=readonly
                        value=Signal::derive(move || if let Body::Raw { text, .. } = body.get() { text } else { String::new() })
                        on_change=Callback::new(move |t: String| if let Body::Raw { lang, .. } = body.get_untracked() { on_change.run(Body::Raw { text: t, lang }) }) />
                }.into_any(),
                "urlencoded" => view! {
                    <KvTable readonly=readonly
                        rows=Signal::derive(move || if let Body::UrlEncoded { fields } = body.get() { fields } else { vec![] })
                        on_change=Callback::new(move |f: Vec<KV>| on_change.run(Body::UrlEncoded { fields: f })) />
                }.into_any(),
                "formdata" => view! {
                    <FormDataTable readonly=readonly
                        rows=Signal::derive(move || if let Body::FormData { fields } = body.get() { fields } else { vec![] })
                        on_change=Callback::new(move |f: Vec<FormField>| on_change.run(Body::FormData { fields: f })) />
                }.into_any(),
                "binary" => view! {
                    <div class="binary-body">
                        <FilePick readonly=readonly
                            name=Signal::derive(move || if let Body::Binary { file_name, .. } = body.get() { file_name } else { String::new() })
                            has_data=Signal::derive(move || matches!(body.get(), Body::Binary { data, .. } if !data.is_empty()))
                            on_pick=Callback::new(move |(n, d): (String, String)| on_change.run(Body::Binary { file_name: n, data: d })) />
                        <p class="hint">"The file is sent as the whole request body. Its Content-Type is set from the file name unless you set one in Headers."</p>
                    </div>
                }.into_any(),
                _ => view! {
                    <div class="graphql">
                        <div class="gq-col">
                            <crate::graphql::GqlQuery tab=tab readonly=readonly
                                value=Signal::derive(move || if let Body::GraphQl { query, .. } = body.get() { query } else { String::new() })
                                on_change=Callback::new(move |q: String| if let Body::GraphQl { variables, .. } = body.get_untracked() { on_change.run(Body::GraphQl { query: q, variables }) }) />
                        </div>
                        <div class="gq-col">
                            <div class="sub-label">"GRAPHQL VARIABLES"</div>
                            <CodeArea readonly=readonly
                                value=Signal::derive(move || if let Body::GraphQl { variables, .. } = body.get() { variables } else { String::new() })
                                on_change=Callback::new(move |v: String| if let Body::GraphQl { query, .. } = body.get_untracked() { on_change.run(Body::GraphQl { query, variables: v }) }) />
                        </div>
                    </div>
                }.into_any(),
            }}
        </div>
    }
}

/// OAuth 2.0, as in Postman: the token in use, and "Configure New Token" with
/// Get New Access Token (client credentials or password grant).
#[component]
fn OAuth2Editor(#[prop(into)] auth: Signal<Auth>, on_change: Callback<Auth>) -> impl IntoView {
    type Get = fn(&Auth) -> String;
    type Set = fn(&mut Auth, String);
    macro_rules! f {
        ($name:ident) => {
            (
                (|a: &Auth| if let Auth::OAuth2 { $name, .. } = a { $name.clone() } else { String::new() }) as Get,
                (|a: &mut Auth, v: String| if let Auth::OAuth2 { $name, .. } = a { *$name = v }) as Set,
            )
        };
    }
    let busy = RwSignal::new(false);
    let note = RwSignal::new(String::new());
    let field = move |label: &'static str, (get, set): (Get, Set), secret: bool, ph: &'static str| {
        view! {
            <label class="field">
                <span>{label}</span>
                <input type=if secret { "password" } else { "text" } spellcheck="false" autocomplete="off" placeholder=ph
                    prop:value=rx(move || auth.with(get))
                    on:input=ev_fn(leptos::ev::input, move |ev| { let mut a = auth.get_untracked(); set(&mut a, event_target_value(&ev)); on_change.run(a) }) />
            </label>
        }
    };
    let grant = move || auth.with(f!(grant).0);
    let get_token = move |_| {
        let Auth::OAuth2 { grant, token_url, client_id, client_secret, scope, username, password, client_auth, .. } = auth.get_untracked() else { return };
        let s = crate::store::store();
        let vars = s.active_tab_untracked().map(|t| untrack(|| s.vars_for(&t))).unwrap_or_else(|| apiferry_core::resolve::Vars::new(None, &[]));
        let v = |x: &str| vars.apply(x);
        let url = v(&token_url);
        if url.trim().is_empty() {
            note.set("Enter the Access Token URL first.".into());
            return;
        }
        let mut form: Vec<(String, String)> = vec![("grant_type".into(), if grant == "password" { "password".into() } else { "client_credentials".into() })];
        if !scope.trim().is_empty() {
            form.push(("scope".into(), v(&scope)));
        }
        if grant == "password" {
            form.push(("username".into(), v(&username)));
            form.push(("password".into(), v(&password)));
        }
        let mut headers = vec![("Accept".to_string(), "application/json".to_string())];
        if client_auth == "body" {
            form.push(("client_id".into(), v(&client_id)));
            if !client_secret.is_empty() {
                form.push(("client_secret".into(), v(&client_secret)));
            }
        } else {
            use base64::Engine;
            let raw = format!("{}:{}", v(&client_id), v(&client_secret));
            headers.push(("Authorization".into(), format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(raw))));
        }
        let req = SendRequest { method: "POST".into(), url, headers, body: SendBody::Form(form), insecure: false, timeout_ms: 30_000, follow_redirects: true, files: vec![], net: Default::default(), sign: None };
        let mut req = req;
        let st = s.settings.get_untracked();
        req.insecure = st.insecure;
        req.net = st.net_for(&req.url);
        busy.set(true);
        note.set(String::new());
        leptos::task::spawn_local(async move {
            let res = crate::api::send(req).await;
            busy.set(false);
            match res {
                Ok(r) => {
                    let j: serde_json::Value = serde_json::from_str(&r.body).unwrap_or_default();
                    match j.get("access_token").and_then(|t| t.as_str()) {
                        Some(t) if (200..300).contains(&r.status) => {
                            let mut a = auth.get_untracked();
                            if let Auth::OAuth2 { access_token, .. } = &mut a {
                                *access_token = t.to_string();
                            }
                            on_change.run(a);
                            let exp = j.get("expires_in").and_then(|e| e.as_u64()).map(|e| format!(", expires in {e} s")).unwrap_or_default();
                            note.set(format!("Got a new access token{exp}. It's used from the next send; Save to keep it."));
                        }
                        _ => {
                            let e = j.get("error_description").or_else(|| j.get("error")).and_then(|e| e.as_str()).map(String::from)
                                .unwrap_or_else(|| r.body.chars().take(200).collect());
                            note.set(format!("The server answered {} {}: {e}", r.status, r.status_text));
                        }
                    }
                }
                Err(e) => note.set(format!("Could not reach the token URL: {e}")),
            }
        });
    };
    view! {
        <div class="oauth2">
            <div class="sub-label">"Current Token"</div>
            {field("Access Token", f!(access_token), true, "Get a token below, or paste one")}
            {field("Header Prefix", f!(header_prefix), false, "Bearer")}
            <div class="sub-label">"Configure New Token"</div>
            <label class="field">
                <span>"Grant Type"</span>
                <select prop:value=grant on:change=ev_fn(leptos::ev::change, move |ev| { let mut a = auth.get_untracked(); (f!(grant).1)(&mut a, event_target_value(&ev)); on_change.run(a) })>
                    <option value="client_credentials">"Client Credentials"</option>
                    <option value="password">"Password Credentials"</option>
                    <option value="authorization_code">"Authorization Code (paste the token above)"</option>
                </select>
            </label>
            {field("Access Token URL", f!(token_url), false, "https://auth.example.com/oauth/token")}
            {field("Client ID", f!(client_id), false, "")}
            {field("Client Secret", f!(client_secret), true, "")}
            <When when=rx(move || grant() == "password")>
                {field("Username", f!(username), false, "")}
                {field("Password", f!(password), true, "")}
            </When>
            {field("Scope", f!(scope), false, "e.g. read:org")}
            <label class="field">
                <span>"Client Authentication"</span>
                <select prop:value=rx(move || auth.with(f!(client_auth).0)) on:change=ev_fn(leptos::ev::change, move |ev| { let mut a = auth.get_untracked(); (f!(client_auth).1)(&mut a, event_target_value(&ev)); on_change.run(a) })>
                    <option value="header">"Send as Basic Auth header"</option>
                    <option value="body">"Send client credentials in body"</option>
                </select>
            </label>
            <div class="oauth-actions">
                <button class="btn primary" disabled=rx(move || busy.get() || grant() == "authorization_code") on:click=ev_fn(leptos::ev::click, get_token)>
                    {move || if busy.get() { "Getting token…" } else { "Get New Access Token" }}
                </button>
                <span class="muted small">{move || note.get()}</span>
            </div>
        </div>
    }
}

/// Largest file kept with a request: it's stored and synced with the request for the team.
const MAX_FILE: f64 = 10.0 * 1024.0 * 1024.0;

/// Reads a picked file as (name, base64).
async fn read_file_b64(f: web_sys::File) -> Result<(String, String), String> {
    use base64::Engine;
    if f.size() > MAX_FILE {
        return Err(format!("{} is {:.1} MB; files up to 10 MB can be attached.", f.name(), f.size() / 1048576.0));
    }
    let buf = wasm_bindgen_futures::JsFuture::from(f.array_buffer()).await.map_err(|_| "Could not read the file.".to_string())?;
    let bytes = js_sys::Uint8Array::new(&buf).to_vec();
    Ok((f.name(), base64::engine::general_purpose::STANDARD.encode(bytes)))
}

/// "Select File" button, as in Postman's binary body and form-data file rows.
#[component]
fn FilePick(#[prop(into)] name: Signal<String>, #[prop(into)] has_data: Signal<bool>, on_pick: Callback<(String, String)>, #[prop(optional)] readonly: bool) -> impl IntoView {
    let input = NodeRef::<leptos::html::Input>::new();
    let on_file = move |ev: leptos::ev::Event| {
        let el: web_sys::HtmlInputElement = event_target(&ev);
        let Some(f) = el.files().and_then(|l| l.get(0)) else { return };
        el.set_value("");
        leptos::task::spawn_local(async move {
            match read_file_b64(f).await {
                Ok(x) => on_pick.run(x),
                Err(e) => crate::store::store().error(e),
            }
        });
    };
    view! {
        <span class="file-pick">
            <input type="file" node_ref=input style="display:none" on:change=ev_fn(leptos::ev::change, on_file) />
            <button class="btn small" disabled=readonly on:click=ev_fn(leptos::ev::click, move |_| if let Some(i) = input.get() { i.click() })>
                {move || if name.with(|n| n.is_empty()) { "Select File" } else { "Change" }}
            </button>
            <span class="file-name" class:missing=rx(move || !name.with(|n| n.is_empty()) && !has_data.get())
                title=rx(move || if !name.with(|n| n.is_empty()) && !has_data.get() { "Imported without the file itself: select it again to send it" } else { "" })>
                {move || name.get()}
            </span>
        </span>
    }
}

/// Postman's form-data table: each key is Text or File.
#[component]
fn FormDataTable(#[prop(into)] rows: Signal<Vec<FormField>>, on_change: Callback<Vec<FormField>>, #[prop(optional)] readonly: bool) -> impl IntoView {
    let count = Memo::new(move |_| rows.with(|r| r.len()) + if readonly { 0 } else { 1 });
    let edit = move |i: usize, f: &dyn Fn(&mut FormField)| {
        let mut r = rows.get_untracked();
        while r.len() <= i {
            r.push(FormField { enabled: true, kind: "text".into(), ..Default::default() });
        }
        f(&mut r[i]);
        on_change.run(r);
    };
    view! {
        <table class="kv form-data">
            <thead><tr><th class="chk"></th><th>"Key"</th><th class="type-col"></th><th>"Value"</th><th class="x"></th></tr></thead>
            <tbody>
                {each(move || 0..count.get(), |i| *i, move |i| view! {
                    {
                        let get = move |f: fn(&FormField) -> String| rows.with(|r| r.get(i).map(f).unwrap_or_default());
                        let is_new = move || rows.with(|r| i >= r.len());
                        let is_file = move || rows.with(|r| r.get(i).is_some_and(|f| f.kind == "file"));
                        let enabled = move || rows.with(|r| r.get(i).map(|k| k.enabled).unwrap_or(true));
                        view! {
                            <tr class:off=rx(move || !enabled()) class:new=is_new>
                                <td class="chk"><When when=rx(move || !is_new())>
                                    <input type="checkbox" disabled=readonly prop:checked=enabled
                                        on:change=ev_fn(leptos::ev::change, move |ev| { let c = event_target_checked(&ev); edit(i, &|k| k.enabled = c) }) />
                                </When></td>
                                <td><input class="cell" placeholder="Key" readonly=readonly spellcheck="false"
                                    prop:value=rx(move || get(|k| k.key.clone()))
                                    on:input=ev_fn(leptos::ev::input, move |ev| { let v = event_target_value(&ev); edit(i, &|k| k.key = v.clone()) }) /></td>
                                <td class="type-col">
                                    <select class="cell sel" disabled=readonly prop:value=rx(move || if is_file() { "file" } else { "text" })
                                        on:change=ev_fn(leptos::ev::change, move |ev| { let f = event_target_value(&ev) == "file"; edit(i, &|k| { k.kind = if f { "file".into() } else { "text".into() }; k.value.clear(); k.data.clear(); }) })>
                                        <option value="text">"Text"</option>
                                        <option value="file">"File"</option>
                                    </select>
                                </td>
                                <td>{move || if is_file() {
                                    view! {
                                        <FilePick readonly=readonly name=Signal::derive(move || get(|k| k.value.clone()))
                                            has_data=Signal::derive(move || rows.with(|r| r.get(i).is_some_and(|f| !f.data.is_empty())))
                                            on_pick=Callback::new(move |(n, d): (String, String)| edit(i, &|k| { k.value = n.clone(); k.data = d.clone(); })) />
                                    }.into_any()
                                } else {
                                    view! {
                                        <input class="cell" placeholder="Value" readonly=readonly spellcheck="false"
                                            prop:value=rx(move || get(|k| k.value.clone()))
                                            on:input=ev_fn(leptos::ev::input, move |ev| { let v = event_target_value(&ev); edit(i, &|k| k.value = v.clone()) }) />
                                    }.into_any()
                                }}</td>
                                <td class="x"><When when=rx(move || !is_new() && !readonly)>
                                    <button class="icon-btn del" title="Delete"
                                        on:click=ev_fn(leptos::ev::click, move |_| { let mut r = rows.get_untracked(); if i < r.len() { r.remove(i); } on_change.run(r) })>"×"</button>
                                </When></td>
                            </tr>
                        }
                    }
                })}
            </tbody>
        </table>
    }
}
