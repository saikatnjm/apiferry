//! Reusable editors: key/value table, auth editor, body editor, code area.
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
                <For each=move || 0..count.get() key=|i| *i let:i>
                    {
                        let get = move |f: fn(&KV) -> String| rows.with(|r| r.get(i).map(f).unwrap_or_default());
                        let is_new = move || rows.with(|r| i >= r.len());
                        let enabled = move || rows.with(|r| r.get(i).map(|k| k.enabled).unwrap_or(true));
                        view! {
                            <tr class:off=move || !enabled() class:new=is_new>
                                <td class="chk">
                                    <Show when=move || !is_new()>
                                        <input type="checkbox" disabled=readonly
                                            prop:checked=enabled
                                            on:change=move |ev| { let c = event_target_checked(&ev); edit(i, &|k| k.enabled = c) } />
                                    </Show>
                                </td>
                                <td><input class="cell" placeholder=key_label readonly=readonly spellcheck="false"
                                    prop:value=move || get(|k| k.key.clone())
                                    on:input=move |ev| { let v = event_target_value(&ev); edit(i, &|k| k.key = v.clone()) } /></td>
                                <td><input class="cell" placeholder=value_label readonly=readonly spellcheck="false"
                                    prop:value=move || get(|k| k.value.clone())
                                    on:input=move |ev| { let v = event_target_value(&ev); edit(i, &|k| k.value = v.clone()) } /></td>
                                {description.then(|| view! {
                                    <td><input class="cell" placeholder="Description" readonly=readonly
                                        prop:value=move || get(|k| k.description.clone())
                                        on:input=move |ev| { let v = event_target_value(&ev); edit(i, &|k| k.description = v.clone()) } /></td>
                                })}
                                <td class="x">
                                    <Show when=move || !is_new() && !readonly>
                                        <button class="icon-btn del" title="Delete"
                                            on:click=move |_| { let mut r = rows.get_untracked(); if i < r.len() { r.remove(i); } on_change.run(r) }>"×"</button>
                                    </Show>
                                </td>
                            </tr>
                        }
                    }
                </For>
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
                    prop:value=move || auth.with(get)
                    on:input=move |ev| { let mut a = auth.get_untracked(); set(&mut a, event_target_value(&ev)); on_change.run(a) } />
            </label>
        }
    };
    view! {
        <div class="auth-editor">
            <div class="auth-type">
                <label class="field">
                    <span>"Auth Type"</span>
                    <select prop:value=kind on:change=move |ev| set_kind(event_target_value(&ev))>
                        {allow_inherit.then(|| view! { <option value="inherit">"Inherit auth from parent"</option> })}
                        <option value="none">"No Auth"</option>
                        <option value="bearer">"Bearer Token"</option>
                        <option value="basic">"Basic Auth"</option>
                        <option value="apikey">"API Key"</option>
                        <Show when=move || kind() == "other"><option value="other">"Unsupported (kept from import)"</option></Show>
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
                                prop:value=move || if matches!(auth.get(), Auth::ApiKey { location: ApiKeyIn::Query, .. }) { "query" } else { "header" }
                                on:change=move |ev| {
                                    let mut a = auth.get_untracked();
                                    if let Auth::ApiKey { location, .. } = &mut a {
                                        *location = if event_target_value(&ev) == "query" { ApiKeyIn::Query } else { ApiKeyIn::Header };
                                    }
                                    on_change.run(a)
                                }>
                                <option value="header">"Header"</option>
                                <option value="query">"Query Params"</option>
                            </select>
                        </label>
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
        if ev.key() != "Tab" || readonly || ev.ctrl_key() || ev.meta_key() {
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
    };
    view! {
        <textarea class="code" spellcheck="false" placeholder=placeholder readonly=readonly
            prop:value=move || value.get()
            on:input=move |ev| on_change.run(event_target_value(&ev))
            on:keydown=on_key></textarea>
    }
}

#[component]
pub fn BodyEditor(#[prop(into)] body: Signal<Body>, on_change: Callback<Body>, #[prop(optional)] readonly: bool) -> impl IntoView {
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
            _ => Body::GraphQl { query: text, variables: String::new() },
        });
    };
    let radio = move |m: &'static str, label: &'static str| {
        view! {
            <label class="radio">
                <input type="radio" name="bodymode" disabled=readonly prop:checked=move || mode_m.get() == m on:change=move |_| set_mode(m) />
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
                {radio("graphql", "GraphQL")}
                <Show when=move || mode_m.get() == "raw">
                    <select class="lang" disabled=readonly
                        prop:value=move || if let Body::Raw { lang, .. } = body.get() { lang } else { String::new() }
                        on:change=move |ev| if let Body::Raw { text, .. } = body.get_untracked() { on_change.run(Body::Raw { text, lang: event_target_value(&ev) }) }>
                        <option value="text">"Text"</option>
                        <option value="javascript">"JavaScript"</option>
                        <option value="json">"JSON"</option>
                        <option value="html">"HTML"</option>
                        <option value="xml">"XML"</option>
                    </select>
                    <span class="spacer"></span>
                    <button class="link" on:click=beautify>"Beautify"</button>
                </Show>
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
                    <p class="hint">"Text fields are sent as multipart/form-data. File fields are kept from imports but not sent yet."</p>
                    <KvTable readonly=readonly description=false
                        rows=Signal::derive(move || if let Body::FormData { fields } = body.get() {
                            fields.into_iter().map(|f| KV { key: f.key, value: if f.kind == "file" { format!("[file] {}", f.value) } else { f.value }, enabled: f.enabled, description: String::new() }).collect()
                        } else { vec![] })
                        on_change=Callback::new(move |rows: Vec<KV>| {
                            let old = if let Body::FormData { fields } = body.get_untracked() { fields } else { vec![] };
                            let fields = rows.into_iter().enumerate().map(|(i, r)| {
                                let _ = i;
                                let was_file = r.value.starts_with("[file] ") && old.iter().any(|o| o.kind == "file" && o.key == r.key);
                                FormField {
                                    key: r.key,
                                    value: if was_file { r.value.trim_start_matches("[file] ").to_string() } else { r.value },
                                    enabled: r.enabled,
                                    kind: if was_file { "file".into() } else { "text".into() },
                                }
                            }).collect();
                            on_change.run(Body::FormData { fields })
                        }) />
                }.into_any(),
                _ => view! {
                    <div class="graphql">
                        <div class="gq-col">
                            <div class="sub-label">"QUERY"</div>
                            <CodeArea readonly=readonly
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
