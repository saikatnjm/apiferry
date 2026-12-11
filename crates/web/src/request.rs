//! The main editor area: request builder + response viewer, collection and environment tabs.
use crate::editors::*;
use crate::store::*;
use crate::util::*;
use apiferry_core::resolve::{params_from_url, url_with_params};
use apiferry_core::*;
use leptos::prelude::*;
use leptos::task::spawn_local;

#[component]
pub fn TabBody(tab: Tab) -> impl IntoView {
    match tab.kind.get_value() {
        TabKind::Request => view! { <RequestView tab=tab /> }.into_any(),
        TabKind::Collection(id) => view! { <CollectionView id=id /> }.into_any(),
        TabKind::Environment(id) => view! { <EnvView id=id /> }.into_any(),
    }
}

fn sub_tab(cur: RwSignal<&'static str>, id: &'static str, label: impl Fn() -> AnyView + Send + Sync + 'static) -> impl IntoView {
    view! {
        <button class="subtab" class:active=move || cur.get() == id on:click=move |_| cur.set(id)>{label}</button>
    }
}

fn count_badge(n: usize) -> AnyView {
    if n > 0 {
        view! { <sup class="count">{n}</sup> }.into_any()
    } else {
        ().into_any()
    }
}

#[component]
fn RequestView(tab: Tab) -> impl IntoView {
    let s = store();
    let draft = tab.draft;
    // A memo: team changes (e.g. someone added) must not rebuild editors while typing.
    let editable = Memo::new(move |_| s.can_edit());
    let readonly = move || !editable.get();

    let set_url = move |url: String| {
        // Postman habit: paste a cURL command into the URL bar to fill the whole request.
        if url.trim_start().starts_with("curl ") {
            if let Some(req) = apiferry_core::import::curl::first_request(&url) {
                draft.update(|d| {
                    let (desc, scripts) = (d.description.clone(), (d.pre_request_script.clone(), d.test_script.clone(), d.captures.clone()));
                    *d = req;
                    if d.description.is_empty() { d.description = desc; }
                    (d.pre_request_script, d.test_script, d.captures) = scripts;
                });
                store().toast("Imported the cURL command into this request");
                return;
            }
        }
        draft.update(|d| {
            d.params = params_from_url(&url, &d.params);
            d.url = url;
        });
    };
    let set_params = Callback::new(move |params: Vec<KV>| {
        draft.update(|d| {
            d.url = url_with_params(&d.url, &params);
            d.params = params;
        })
    });

    // breadcrumb: Collection / Folder / Request
    let crumbs = move || match tab.item_id.get() {
        Some(id) => {
            let mut p = s.path_of(&id);
            p.retain(|x| !x.is_empty());
            p
        }
        None => vec![],
    };

    // inherited auth description
    let inherited = Signal::derive(move || {
        let Some(it) = tab.item_id.get().and_then(|id| s.item(&id)) else { return "No Auth (save the request in a collection to inherit)".to_string() };
        let Some(col) = s.collection(&it.collection_id) else { return String::new() };
        let items = s.items.get();
        let chain = apiferry_core::resolve::auth_chain(&Auth::Inherit, it.parent_id.as_deref(), &items, &col);
        let a = apiferry_core::resolve::effective_auth(chain);
        format!("{} (from parent)", a.label())
    });

    // unresolved variables in the URL, shown under the bar like Postman's red highlight
    let unresolved = move || {
        let vars = s.vars_for(&tab);
        draft.with(|d| {
            let mut names: Vec<String> = apiferry_core::resolve::var_names(&d.url);
            for h in d.headers.iter().filter(|h| h.enabled) {
                names.extend(apiferry_core::resolve::var_names(&h.value));
            }
            names.sort();
            names.dedup();
            names.into_iter().filter(|n| !vars.has(n)).collect::<Vec<_>>()
        })
    };

    let on_url_key = move |ev: leptos::ev::KeyboardEvent| {
        // Ctrl/Cmd+Enter is handled by the global shortcut; skip IME composition.
        if ev.key() == "Enter" && !ev.shift_key() && !ev.ctrl_key() && !ev.meta_key() && !ev.is_composing() {
            ev.prevent_default();
            if !tab.sending.get_untracked() {
                s.send(tab);
            }
        }
    };

    let has_scripts = move || draft.with(|d| !d.pre_request_script.is_empty() || !d.test_script.is_empty());

    view! {
        <div class="request">
            <div class="req-head">
                <div class="crumbs">
                    {move || {
                        let c = crumbs();
                        let n = c.len();
                        c.into_iter().enumerate().map(|(i, x)| view! {
                            <span class="crumb">{x}</span>
                            {(i + 1 < n).then(|| view! { <span class="sep">"/"</span> })}
                        }).collect_view()
                    }}
                    {move || (!crumbs().is_empty()).then(|| view! { <span class="sep">"/"</span> })}
                    <span class="crumb current">{move || tab.name.get()}</span>
                </div>
                <div class="head-actions">
                    <Show when=move || editable.get() && s.settings.with(|x| x.autosave) && tab.item_id.with(|i| i.is_some())>
                        <span class="muted small autosave-tag" title="Autosave is on. Switch it off, or change its delay, in Settings.">
                            {move || autosave_tag(tab.saving.get(), tab.dirty(), tab.conflict.with(|c| c.is_some()), s.online.get())}
                        </span>
                    </Show>
                    <Show when=move || s.notices_on() && tab.item_id.with(|i| i.is_some()) && s.workspace().is_some_and(|w| !w.personal())>
                        <button class="btn" title="Tell the team this request changed: they get a notification and open it with one click"
                            on:click=move |_| if let Some(id) = tab.item_id.get_untracked() { s.notify_about(id) }>
                            <span class="ico">"🔔"</span>"Notify team"
                        </button>
                    </Show>
                    <button class="btn" title="Code snippet" on:click=move |_| s.modal.set(Some(Modal::Code { tab: tab.key }))>
                        <span class="mono">"</>"</span>
                    </button>
                    <button class="btn save" disabled=readonly on:click=move |_| s.save(tab, false)>
                        <span class="ico">"💾"</span>"Save"
                    </button>
                </div>
            </div>

            <Show when=move || tab.conflict.get().is_some()>
                <div class="banner warn">
                    <span>{move || format!("{} saved a newer version of this request while you were editing.", tab.conflict.get().unwrap_or_default())}</span>
                    <button class="btn small" on:click=move |_| s.take_theirs(tab)>"Use theirs"</button>
                    <button class="btn small primary" on:click=move |_| s.save(tab, true)>"Keep mine (overwrite)"</button>
                </div>
            </Show>
            <Show when=move || tab.item_id.get().is_none() && tab.saved.with(|r| r.url.starts_with('\u{0}'))>
                <div class="banner warn"><span>"This request was deleted by a teammate. Save it to keep your copy."</span></div>
            </Show>

            <div class="url-bar">
                <select class=move || format!("method {}", method_class(&draft.with(|d| d.method.clone())))
                    disabled=readonly
                    prop:value=move || draft.with(|d| d.method.clone())
                    on:change=move |ev| { let m = event_target_value(&ev); draft.update(|d| d.method = m) }>
                    {METHODS.iter().map(|m| view! { <option value=*m class=method_class(m)>{*m}</option> }).collect_view()}
                </select>
                <input class="url" spellcheck="false" placeholder="Enter URL or paste text"
                    prop:value=move || draft.with(|d| d.url.clone())
                    on:input=move |ev| set_url(event_target_value(&ev))
                    on:keydown=on_url_key />
                <RandomVars />
                <button class="btn send" disabled=move || tab.sending.get() on:click=move |_| s.send(tab)>
                    {move || if tab.sending.get() { "Sending" } else { "Send" }}
                </button>
            </div>
            <Show when=move || !unresolved().is_empty()>
                <div class="unresolved">
                    "Unresolved: "
                    {move || unresolved().into_iter().map(|n| view! { <code class="var bad">{format!("{{{{{n}}}}}")}</code> }).collect_view()}
                    <span class="muted">" — select an environment or add these to the collection's variables."</span>
                </div>
            </Show>

            <div class="split" style:grid-template-rows=move || format!("{}fr 6px {}fr", s.split.get(), 1.0 - s.split.get())>
                <div class="req-pane">
                    <div class="subtabs">
                        {sub_tab(tab.section, "params", move || view! { "Params" {count_badge(draft.with(|d| d.params.iter().filter(|p| p.enabled && !p.key.is_empty()).count()))} }.into_any())}
                        {sub_tab(tab.section, "auth", move || view! { "Authorization" }.into_any())}
                        {sub_tab(tab.section, "headers", move || view! { "Headers" {count_badge(draft.with(|d| d.headers.iter().filter(|p| p.enabled && !p.key.is_empty()).count()))} }.into_any())}
                        {sub_tab(tab.section, "body", move || view! { "Body" {move || draft.with(|d| d.body != Body::None).then(|| view! { <span class="dot green"></span> })} }.into_any())}
                        {sub_tab(tab.section, "capture", move || view! { "Capture" {count_badge(draft.with(|d| d.captures.iter().filter(|c| c.enabled && !c.var.is_empty()).count()))} }.into_any())}
                        {sub_tab(tab.section, "scripts", move || view! { "Scripts" {move || has_scripts().then(|| view! { <span class="dot green"></span> })} }.into_any())}
                        {sub_tab(tab.section, "docs", move || view! { "Docs" }.into_any())}
                    </div>
                    <div class="section">
                        {move || match tab.section.get() {
                            "params" => view! {
                                <div class="sub-label">"Query Params"</div>
                                <KvTable rows=Signal::derive(move || draft.with(|d| d.params.clone())) on_change=set_params readonly=readonly() />
                            }.into_any(),
                            "auth" => view! {
                                <AuthEditor auth=Signal::derive(move || draft.with(|d| d.auth.clone()))
                                    on_change=Callback::new(move |a| draft.update(|d| d.auth = a))
                                    inherited=inherited />
                            }.into_any(),
                            "headers" => view! {
                                <div class="sub-label">"Headers" <span class="muted">" — User-Agent, Accept, Content-Type and auth headers are added automatically unless you set them here."</span></div>
                                <KvTable rows=Signal::derive(move || draft.with(|d| d.headers.clone()))
                                    on_change=Callback::new(move |h| draft.update(|d| d.headers = h)) readonly=readonly() />
                            }.into_any(),
                            "body" => view! {
                                <BodyEditor body=Signal::derive(move || draft.with(|d| d.body.clone()))
                                    on_change=Callback::new(move |b| draft.update(|d| d.body = b)) readonly=readonly() />
                            }.into_any(),
                            "capture" => view! {
                                <p class="hint">"After each send, save parts of the response into variables (active environment, or the collection when none is selected). Tip: click any value in the JSON response to add one. Paths: "<code>"body.data.token"</code>", "<code>"body.items[0].id"</code>", "<code>"header.Location"</code>", "<code>"status"</code>"."</p>
                                <KvTable key_label="Variable" value_label="From response" description=false
                                    rows=Signal::derive(move || draft.with(|d| d.captures.iter().map(|c| KV { key: c.var.clone(), value: c.from.clone(), enabled: c.enabled, ..Default::default() }).collect::<Vec<_>>()))
                                    on_change=Callback::new(move |rows: Vec<KV>| draft.update(|d| d.captures = rows.into_iter().map(|k| Capture { var: k.key, from: k.value, enabled: k.enabled }).collect()))
                                    readonly=readonly() />
                            }.into_any(),
                            "scripts" => view! {
                                <p class="hint">"JavaScript with Postman's pm API: pm.environment.set(…), pm.test(…), pm.expect(…), pm.response.json(), console.log(…). Pre-request runs before the request is sent, Post-response after it. Results: Test Results tab; logs: Console (bottom bar)."</p>
                                <div class="graphql">
                                    <div class="gq-col"><div class="sub-label">"PRE-REQUEST"</div>
                                        <CodeArea value=Signal::derive(move || draft.with(|d| d.pre_request_script.clone()))
                                            on_change=Callback::new(move |v| draft.update(|d| d.pre_request_script = v)) readonly=readonly() /></div>
                                    <div class="gq-col"><div class="sub-label">"POST-RESPONSE"</div>
                                        <CodeArea value=Signal::derive(move || draft.with(|d| d.test_script.clone()))
                                            on_change=Callback::new(move |v| draft.update(|d| d.test_script = v)) readonly=readonly() /></div>
                                </div>
                            }.into_any(),
                            _ => view! {
                                <div class="sub-label">"Documentation"</div>
                                <CodeArea value=Signal::derive(move || draft.with(|d| d.description.clone()))
                                    on_change=Callback::new(move |v| draft.update(|d| d.description = v))
                                    placeholder="Describe what this request does, its parameters and responses." readonly=readonly() />
                            }.into_any(),
                        }}
                    </div>
                </div>
                <Splitter />
                <ResponseView tab=tab />
            </div>
        </div>
    }
    .into_any()
}

/// Drag handle between request and response. Pointer capture keeps the drag alive over
/// the HTML preview iframe and needs no window listeners.
#[component]
fn Splitter() -> impl IntoView {
    let s = store();
    let dragging = RwSignal::new(false);
    let start = move |ev: leptos::ev::PointerEvent| {
        ev.prevent_default();
        capture(&ev);
        dragging.set(true);
    };
    let moved = move |ev: leptos::ev::PointerEvent| {
        if !dragging.get_untracked() {
            return;
        }
        if let Some(el) = document().query_selector(".split").ok().flatten() {
            let r = el.get_bounding_client_rect();
            let f = ((ev.client_y() as f64 - r.top()) / r.height()).clamp(0.12, 0.88);
            s.split.set(f);
        }
    };
    let end = move |_| {
        if dragging.get_untracked() {
            dragging.set(false);
            crate::api::ls_set("af.split", &s.split.get_untracked().to_string());
        }
    };
    view! { <div class="hsplit" class:active=move || dragging.get() on:pointerdown=start on:pointermove=moved on:pointerup=end on:pointercancel=end></div> }
}

/// Route all pointer events to the element under the pointer at pointerdown.
pub fn capture(ev: &leptos::ev::PointerEvent) {
    use wasm_bindgen::JsCast;
    if let Some(el) = ev.current_target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) {
        let _ = el.set_pointer_capture(ev.pointer_id());
    }
}

#[component]
fn ResponseView(tab: Tab) -> impl IntoView {
    let resp = tab.response;
    let view_mode = RwSignal::new("pretty");
    let body_text = Memo::new(move |_| {
        resp.with(|r| match r {
            Some(RespState::Done(r)) if r.body_is_base64 => format!("[binary response, {}]", fmt_size(r.size)),
            Some(RespState::Done(r)) => r.body.clone(),
            _ => String::new(),
        })
    });
    let content_type = Memo::new(move |_| {
        resp.with(|r| match r {
            Some(RespState::Done(r)) => r.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("content-type")).map(|(_, v)| v.to_ascii_lowercase()).unwrap_or_default(),
            _ => String::new(),
        })
    });
    let is_html = Memo::new(move |_| content_type.with(|c| c.contains("html")));
    // Syntax highlighting makes a <span> per token: past ~512 KB it costs more than it helps.
    const HIGHLIGHT_MAX: usize = 512 * 1024;
    let pretty = Memo::new(move |_| {
        body_text.with(|t| {
            if t.len() > 8 * 1024 * 1024 {
                return (crate::util::escape(t), None);
            }
            let tt = t.trim_start();
            if !(tt.starts_with('{') || tt.starts_with('[')) {
                return (crate::util::escape(t), None);
            }
            match serde_json::from_str::<serde_json::Value>(t) {
                // values carry their path: click one to make it a variable
                Ok(v) if t.len() <= HIGHLIGHT_MAX => {
                    let (html, text) = crate::util::render_json(&v);
                    (html, Some(text))
                }
                Ok(v) => {
                    let p = serde_json::to_string_pretty(&v).unwrap_or_default();
                    (crate::util::escape(&p), Some(p))
                }
                Err(_) => (crate::util::escape(t), None),
            }
        })
    });
    let lines = Memo::new(move |_| pretty.with(|p| match &p.1 { Some(t) => line_numbers(t), None => body_text.with(|t| line_numbers(t)) }));
    // "Preview" only applies to HTML; another response in the same tab falls back to Pretty.
    let mode = move || {
        let m = view_mode.get();
        if m == "preview" && !is_html.get() { "pretty" } else { m }
    };
    let shown_text = move || if mode() == "raw" { body_text.get() } else { pretty.with(|p| p.1.clone()).unwrap_or_else(|| body_text.get()) };
    let picker = RwSignal::new(None::<Picked>);
    let var_input = NodeRef::<leptos::html::Input>::new();
    Effect::new(move |_| {
        if let Some(i) = var_input.get() {
            let _ = i.focus();
            i.select();
        }
    });
    let keep = RwSignal::new(true);
    let s = store();
    let save_var = move || {
        let Some(p) = picker.get_untracked() else { return };
        let var = p.var.trim().trim_matches(|c| c == '{' || c == '}').to_string();
        if var.is_empty() {
            return;
        }
        picker.set(None);
        s.set_variables(tab.item_id.get_untracked(), vec![(var.clone(), p.value.clone())]);
        if keep.get_untracked() {
            // also update it on every send of this request
            let was_clean = !tab.dirty();
            tab.draft.update(|d| {
                d.captures.retain(|c| c.var != var);
                d.captures.push(Capture { var: var.clone(), from: p.path.clone(), enabled: true });
            });
            tab.section.set("capture");
            if was_clean && tab.item_id.get_untracked().is_some() {
                s.save(tab, false);
            }
        }
    };
    let copy = move |_| {
        let text = shown_text();
        spawn_local(async move {
            if crate::api::copy_text(text).await {
                store().toast("Copied to clipboard");
            } else {
                store().error("Could not copy: the browser blocked clipboard access.");
            }
        });
    };
    let save_file = move |_| {
        let ct = content_type.get_untracked();
        let ext = if ct.contains("json") { "json" } else if ct.contains("html") { "html" } else if ct.contains("xml") { "xml" } else { "txt" };
        let mime = if ct.is_empty() { "text/plain".to_string() } else { ct };
        crate::api::download_typed(&format!("response.{ext}"), &shown_text(), &mime);
    };
    view! {
        <div class="resp-pane">
            {move || resp.with(|r| match r {
                None => view! {
                    <div class="resp-empty">
                        <div class="resp-title">"Response"</div>
                        <div class="empty-art">"⇅"</div>
                        <p>{move || if tab.sending.get() { "Sending request…" } else { "Enter the URL and click Send to get a response" }}</p>
                    </div>
                }.into_any(),
                Some(RespState::Failed(e)) => view! {
                    <div class="resp-empty error">
                        <div class="resp-title">"Response"</div>
                        <div class="empty-art">"⚠"</div>
                        <p><b>"Could not send request"</b></p>
                        <p class="err-msg">{e.clone()}</p>
                        <p class="muted small">{if crate::api::is_desktop() { "Check the URL and that the server is reachable from this PC." } else { "Requests from the web app are sent by your Apiferry server. Check the URL is reachable from the server, or use the desktop app to send from your own PC." }}</p>
                    </div>
                }.into_any(),
                Some(RespState::Done(r)) => {
                    let header_count = r.headers.len();
                    let headers = r.headers.clone();
                    view! {
                        <div class="resp-bar">
                            <div class="subtabs">
                                {sub_tab(tab.resp_section, "body", move || view! { "Body" }.into_any())}
                                {sub_tab(tab.resp_section, "headers", move || view! { "Headers" {count_badge(header_count)} }.into_any())}
                                {move || tab.tests.with(|t| t.as_ref().map(|t| {
                                    let (pass, all) = (t.iter().filter(|x| x.passed && !x.skipped).count(), t.iter().filter(|x| !x.skipped).count());
                                    let label = format!("Test Results ({pass}/{all})");
                                    let cls = if pass == all { "ok" } else { "bad" };
                                    sub_tab(tab.resp_section, "tests", move || view! { <span class=format!("tests-tab {cls}")>{label.clone()}</span> }.into_any())
                                }))}
                            </div>
                            <div class="resp-meta">
                                <span class=format!("status {}", status_class(r.status))>{format!("{} {}", r.status, r.status_text)}</span>
                                <span class="meta">{fmt_ms(r.time_ms)}</span>
                                <span class="meta">{fmt_size(r.size)}</span>
                            </div>
                        </div>
                        {move || if tab.resp_section.get() == "tests" {
                            view! { <TestResults tab=tab /> }.into_any()
                        } else if tab.resp_section.get() == "headers" {
                            let headers = headers.clone();
                            view! {
                                <div class="section">
                                    <table class="kv readonly">
                                        <thead><tr><th>"Key"</th><th>"Value"</th></tr></thead>
                                        <tbody>{headers.into_iter().map(|(k, v)| view! { <tr><td>{k}</td><td>{v}</td></tr> }).collect_view()}</tbody>
                                    </table>
                                </div>
                            }.into_any()
                        } else {
                            view! {
                                <div class="body-tools">
                                    <div class="seg">
                                        <button class:active=move || mode() == "pretty" on:click=move |_| view_mode.set("pretty")>"Pretty"</button>
                                        <button class:active=move || mode() == "raw" on:click=move |_| view_mode.set("raw")>"Raw"</button>
                                        <Show when=move || is_html.get()>
                                            <button class:active=move || mode() == "preview" on:click=move |_| view_mode.set("preview")>"Preview"</button>
                                        </Show>
                                    </div>
                                    <span class="spacer"></span>
                                    <button class="icon-btn" title="Copy" on:click=copy>"⧉"</button>
                                    <button class="icon-btn" title="Save response to file" on:click=save_file>"⤓"</button>
                                </div>
                                {move || match mode() {
                                    "preview" => view! { <iframe class="preview" sandbox="" srcdoc=move || body_text.get()></iframe> }.into_any(),
                                    "raw" => view! { <pre class="resp-body raw">{move || body_text.get()}</pre> }.into_any(),
                                    _ => view! {
                                        <div class="code-view">
                                            <pre class="gutter">{move || lines.get()}</pre>
                                            <pre class="resp-body" title="Click a value to save it as a variable" inner_html=move || pretty.with(|p| p.0.clone())
                                                on:click=move |ev: leptos::ev::MouseEvent| {
                                                    use wasm_bindgen::JsCast;
                                                    let Some(el) = ev.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else { return };
                                                    let Some(path) = el.get_attribute("data-p") else { return };
                                                    // only on a plain click, not when selecting text
                                                    if window().get_selection().ok().flatten().is_some_and(|s| !s.is_collapsed()) { return }
                                                    let raw = el.text_content().unwrap_or_default();
                                                    let value = serde_json::from_str::<serde_json::Value>(&raw).ok().map(|v| match v { serde_json::Value::String(s) => s, other => other.to_string() }).unwrap_or(raw);
                                                    let key = path.rsplit(['.', '[']).next().unwrap_or("").trim_end_matches(']').trim_matches('"').to_string();
                                                    let key = if key.chars().all(|c| c.is_ascii_digit()) || key.is_empty() { "value".to_string() } else { key };
                                                    picker.set(Some(Picked { path: format!("body.{path}").replace("body.[", "body["), value, var: key, x: ev.client_x(), y: ev.client_y() }));
                                                }></pre>
                                        </div>
                                    }.into_any(),
                                }}
                            }.into_any()
                        }}
                    }.into_any()
                }
            })}
            {move || picker.get().map(|p| {
                // keep the popover inside the window
                let (w, h) = (window().inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(1e4), window().inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(1e4));
                let x = (p.x as f64).min(w - 330.0).max(8.0);
                let y = if p.y as f64 + 200.0 > h { p.y as f64 - 190.0 } else { p.y as f64 + 12.0 };
                view! {
                    <div class="menu-backdrop" on:click=move |_| picker.set(None)></div>
                    <form class="var-pop" style=format!("left:{x}px;top:{y}px") on:submit=move |ev| { ev.prevent_default(); save_var() }>
                        <div class="var-pop-title">"Save as variable"</div>
                        <div class="muted small mono ellipsis" title=p.value.clone()>{format!("{} = {}", p.path, p.value.chars().take(60).collect::<String>())}</div>
                        <div class="inline">
                            <span class="muted">"{{"</span>
                            <input node_ref=var_input required prop:value=p.var.clone() on:input=move |ev| { let v = event_target_value(&ev); picker.update(|pp| if let Some(pp) = pp { pp.var = v }) } />
                            <span class="muted">"}}"</span>
                        </div>
                        <label class="radio"><input type="checkbox" prop:checked=move || keep.get() on:change=move |ev| keep.set(event_target_checked(&ev)) />" Update on every send"</label>
                        <div class="inline">
                            <span class="muted small">{move || if s.active_env.get().is_some() { "Saved in the active environment" } else if tab.item_id.get().is_some() { "Saved in the collection (no environment selected)" } else { "Select an environment (top right) to store it" }}</span>
                            <span class="spacer"></span>
                            <button class="btn primary" type="submit">"Save"</button>
                        </div>
                    </form>
                }
            })}
            <Show when=move || tab.sending.get() && resp.with(|r| r.is_some())>
                <div class="sending-overlay">"Sending request…"</div>
            </Show>
        </div>
    }
    .into_any()
}

/// A response value the user clicked.
#[derive(Clone)]
struct Picked {
    path: String,
    value: String,
    var: String,
    x: i32,
    y: i32,
}

// ---------------- saving collection and environment settings ----------------

/// The few words next to Save while autosave is on.
fn autosave_tag(saving: bool, dirty: bool, conflict: bool, online: bool) -> &'static str {
    match (saving, dirty) {
        (true, _) => "Saving…",
        (_, false) => "Autosave on",
        _ if conflict => "Autosave paused",
        _ if !online => "Offline: saves when connected",
        _ => "Saving soon…",
    }
}

/// Unsaved collection / environment edits of tabs that are not on screen.
#[derive(Clone, PartialEq)]
enum Draft {
    Collection { desc: String, auth: Auth, vars: Vec<KV> },
    Env { vars: Vec<KV> },
}

/// What this browser knows about saving one collection's or environment's settings. Kept by
/// key ("c:<id>" / "e:<id>") and not in the view, which is rebuilt whenever its tab is shown.
#[derive(Default)]
struct DocState {
    /// The revision the edits are based on: a save says so, and the server refuses it when a
    /// teammate saved in between.
    base: i64,
    /// A teammate's version is in the way. Only the person's own Save may overwrite it.
    conflict: bool,
    /// What the last autosave sent. The same thing is never sent twice by itself, so a save
    /// that failed (or that the server stores differently) can't repeat forever.
    tried: Option<String>,
}

thread_local! {
    static DRAFTS: std::cell::RefCell<std::collections::HashMap<String, Draft>> = Default::default();
    static DOCS: std::cell::RefCell<std::collections::HashMap<String, DocState>> = Default::default();
}

/// Signed out: the next person at this browser starts clean.
pub fn forget_docs() {
    DRAFTS.with(|m| m.borrow_mut().clear());
    DOCS.with(|m| m.borrow_mut().clear());
}

fn doc<R>(key: &str, f: impl FnOnce(&mut DocState) -> R) -> R {
    DOCS.with(|m| f(m.borrow_mut().entry(key.to_string()).or_default()))
}

/// Variables compare without their empty rows: the server never stores those.
fn same_vars(a: &[KV], b: &[KV]) -> bool {
    a.iter().filter(|v| !v.is_blank()).eq(b.iter().filter(|v| !v.is_blank()))
}

fn set_if_new<T: PartialEq + Clone + Send + Sync + 'static>(sig: RwSignal<T>, v: &T) {
    if sig.with_untracked(|cur| cur != v) {
        sig.set(v.clone());
    }
}

trait Doc: serde::de::DeserializeOwned + 'static {
    const KIND: char;
    const WHAT: &'static str;
    const PATH: &'static str;
    fn rev(&self) -> i64;
    fn by(&self) -> &str;
    fn event(self) -> Event;
}

impl Doc for Collection {
    const KIND: char = 'c';
    const WHAT: &'static str = "collection";
    const PATH: &'static str = "collections";
    fn rev(&self) -> i64 {
        self.rev
    }
    fn by(&self) -> &str {
        &self.updated_by
    }
    fn event(self) -> Event {
        Event::CollectionUpserted { workspace_id: String::new(), collection: self }
    }
}

impl Doc for Environment {
    const KIND: char = 'e';
    const WHAT: &'static str = "environment";
    const PATH: &'static str = "environments";
    fn rev(&self) -> i64 {
        self.rev
    }
    fn by(&self) -> &str {
        &self.updated_by
    }
    fn event(self) -> Event {
        Event::EnvironmentUpserted { workspace_id: String::new(), environment: self }
    }
}

/// Save a collection's or an environment's settings. `auto`: nobody pressed Save. Returns
/// false when nothing was sent (a save of the same thing is still on its way).
/// `done(true)` once the server has it.
fn save_doc<T: Doc>(id: &str, mut body: serde_json::Value, auto: bool, done: impl FnOnce(bool) + 'static) -> bool {
    let s = store();
    let key = format!("{}:{id}", T::KIND);
    if s.doc_saves.with_untracked(|d| d.contains(&key)) {
        return false;
    }
    let sent = body.to_string();
    body["base_rev"] = doc(&key, |d| {
        if auto {
            d.tried = Some(sent);
        } else {
            // the person's own decision, made looking at the editor
            d.conflict = false;
            d.tried = None;
        }
        d.base
    })
    .into();
    s.doc_saves.update(|d| d.push(key.clone()));
    let path = format!("/{}/{id}", T::PATH);
    spawn_local(async move {
        let ok = match crate::api::put::<T>(&path, &body).await {
            Ok(saved) => {
                doc(&key, |d| (d.base, d.conflict) = (saved.rev(), false));
                s.apply(saved.event());
                if !auto {
                    s.toast(format!("{}{} saved", T::WHAT[..1].to_uppercase(), &T::WHAT[1..]));
                }
                true
            }
            Err(e) if e.status == 409 => {
                let cur = e.body.get("current").and_then(|c| serde_json::from_value::<T>(c.clone()).ok());
                let by = cur.as_ref().map(|c| c.by().to_string()).filter(|b| !b.is_empty()).unwrap_or_else(|| "Someone".into());
                // their version is known now: the next Save is a choice to overwrite it
                doc(&key, |d| (d.base, d.conflict) = (cur.as_ref().map(|c| c.rev()).unwrap_or(d.base), true));
                if let Some(cur) = cur {
                    s.apply(cur.event());
                }
                s.error(format!("{by} changed this {} while you were editing. Your edits are kept: review them and press Save to overwrite.", T::WHAT));
                false
            }
            Err(e) => {
                s.error(if auto { format!("Couldn't autosave this {}: {}", T::WHAT, e.msg) } else { e.msg });
                false
            }
        };
        // last: the editor plans its next autosave from the state set above
        s.doc_saves.update(|d| d.retain(|k| *k != key));
        done(ok);
    });
    true
}

/// Autosave may run for this workspace right now (asked outside the reactive system).
fn may_autosave(s: Store) -> bool {
    s.settings.with_untracked(|x| x.autosave) && s.online.get_untracked() && s.workspace_untracked().is_some_and(|w| w.role.can_edit())
}

/// Autosave for a collection's or an environment's editor: `save` runs once the draft has
/// been still for the delay chosen in Settings. `body` is what would be sent (and it reads
/// the draft, so every edit starts the wait again). Returns the timer, to stop on unmount.
fn autosave_doc(
    key: StoredValue<String>,
    saving: Memo<bool>,
    editable: Memo<bool>,
    dirty: impl Fn() -> bool + 'static,
    body: impl Fn() -> serde_json::Value + 'static,
    save: impl Fn() + Copy + 'static,
) -> StoredValue<Option<TimeoutHandle>> {
    let s = store();
    let timer = StoredValue::new(None::<TimeoutHandle>);
    Effect::new(move |_| {
        let (on, ms) = s.settings.with(|x| (x.autosave, x.autosave_ms));
        let online = s.online.get();
        let key = key.get_value();
        if !online {
            // back online later: what failed for lack of a connection may be tried again
            doc(&key, |d| d.tried = None);
        }
        let ready = on && online && !saving.get() && editable.get() && dirty();
        if let Some(h) = timer.get_value() {
            h.clear();
            timer.set_value(None);
        }
        if !ready {
            return;
        }
        let now = body().to_string();
        if doc(&key, |d| d.conflict || d.tried.as_deref() == Some(now.as_str())) {
            return;
        }
        let wait = std::time::Duration::from_millis(ms.clamp(AUTOSAVE_MIN_MS, AUTOSAVE_MAX_MS));
        timer.set_value(set_timeout_with_handle(move || save(), wait).ok());
    });
    timer
}

/// "Unsaved changes" / "Saving…" next to Save in the collection and environment editors.
fn doc_tag(saving: bool) -> &'static str {
    if saving {
        "Saving…"
    } else if store().settings.with(|x| x.autosave) {
        "Unsaved changes · autosave on"
    } else {
        "Unsaved changes"
    }
}

// ---------------- collection settings tab ----------------

#[component]
fn CollectionView(id: String) -> impl IntoView {
    let s = store();
    let id2 = id.clone();
    let col = Memo::new(move |_| s.collection(&id2));
    let section = RwSignal::new("overview");
    let desc = RwSignal::new(String::new());
    let auth = RwSignal::new(Auth::None);
    let vars = RwSignal::new(Vec::<KV>::new());
    let key = StoredValue::new(format!("c:{id}"));
    // Unsaved edits survive switching tabs (the view is rebuilt per active tab).
    let loaded = StoredValue::new(false);
    if let Some(Draft::Collection { desc: d0, auth: a0, vars: v0 }) = DRAFTS.with(|m| m.borrow_mut().remove(&key.get_value())) {
        desc.set(d0);
        auth.set(a0);
        vars.set(v0);
        loaded.set_value(true);
    }
    let dirty = move || col.with(|c| c.as_ref().is_some_and(|c| c.description != desc.get() || c.auth != auth.get() || !vars.with(|v| same_vars(&c.variables, v))));
    // load (and reload when someone else saves, if we have no local edits)
    Effect::new(move |_| {
        if let Some(c) = col.get() {
            if !loaded.get_value() || !untrack(dirty) {
                set_if_new(desc, &c.description);
                set_if_new(auth, &c.auth);
                if !vars.with_untracked(|v| same_vars(&c.variables, v)) {
                    vars.set(c.variables.clone());
                }
                doc(&key.get_value(), |d| *d = DocState { base: c.rev, ..Default::default() });
                loaded.set_value(true);
            }
        }
    });
    let body = move || serde_json::json!({ "description": desc.get(), "auth": auth.get(), "variables": vars.get() });
    let send = move |auto: bool| {
        let Some(c) = col.get_untracked() else { return };
        if s.workspace_untracked().is_some_and(|w| w.role.can_edit()) {
            save_doc::<Collection>(&c.id, untrack(body), auto, |_| {});
        }
    };
    let first = s.save_signal.get_untracked();
    Effect::new(move |_| {
        if s.save_signal.get() != first {
            send(false);
        }
    });
    // A memo: team changes (e.g. someone added) must not rebuild editors while typing.
    let editable = Memo::new(move |_| s.can_edit());
    let readonly = move || !editable.get();
    let saving = Memo::new(move |_| s.doc_saves.with(|d| d.contains(&key.get_value())));
    let timer = autosave_doc(key, saving, editable, dirty, body, move || send(true));
    on_cleanup(move || {
        if let Some(h) = timer.get_value() {
            h.clear();
        }
        if !untrack(dirty) {
            return;
        }
        let d = Draft::Collection { desc: desc.get_untracked(), auth: auth.get_untracked(), vars: vars.get_untracked() };
        let key = key.get_value();
        DRAFTS.with(|m| m.borrow_mut().insert(key.clone(), d.clone()));
        // Autosave doesn't wait for this tab to be shown again: an edited variable is used
        // by the request you switch to.
        let Some(c) = col.get_untracked() else { return };
        if may_autosave(s) && !doc(&key, |x| x.conflict) {
            save_doc::<Collection>(&c.id, untrack(body), true, move |ok| {
                if ok {
                    // unless the tab came back and was edited again meanwhile
                    DRAFTS.with(|m| {
                        let mut m = m.borrow_mut();
                        if m.get(&key) == Some(&d) {
                            m.remove(&key);
                        }
                    });
                }
            });
        }
    });
    view! {
        <div class="request settings-view">
            <div class="req-head">
                <div class="crumbs"><span class="crumb current">"📁 " {move || col.with(|c| c.as_ref().map(|c| c.name.clone()).unwrap_or_default())}</span></div>
                <div class="head-actions">
                    <Show when=dirty><span class="muted small">{move || doc_tag(saving.get())}</span></Show>
                    <button class="btn save" disabled=readonly on:click=move |_| send(false)>"💾 Save"</button>
                </div>
            </div>
            <div class="subtabs">
                {sub_tab(section, "overview", || view! { "Overview" }.into_any())}
                {sub_tab(section, "auth", || view! { "Authorization" }.into_any())}
                {sub_tab(section, "vars", move || view! { "Variables" {count_badge(vars.with(|v| v.len()))} }.into_any())}
            </div>
            <div class="section">
                {move || match section.get() {
                    "auth" => view! {
                        <p class="hint">"Requests and folders set to \"Inherit auth from parent\" use this."</p>
                        <AuthEditor allow_inherit=false auth=Signal::derive(move || auth.get()) on_change=Callback::new(move |a| auth.set(a)) />
                    }.into_any(),
                    "vars" => view! {
                        <p class="hint">"Collection variables are shared with everyone in this workspace. Environment variables with the same name take priority."</p>
                        <KvTable rows=Signal::derive(move || vars.get()) on_change=Callback::new(move |v| vars.set(v)) key_label="Variable" readonly=readonly() />
                    }.into_any(),
                    _ => view! {
                        <div class="sub-label">"Description"</div>
                        <CodeArea value=Signal::derive(move || desc.get()) on_change=Callback::new(move |v| desc.set(v)) placeholder="Describe this collection" readonly=readonly() />
                        <p class="muted small">{move || col.with(|c| c.as_ref().map(|c| format!("Last saved by {} · revision {}", if c.updated_by.is_empty() { "—" } else { &c.updated_by }, c.rev)).unwrap_or_default())}</p>
                    }.into_any(),
                }}
            </div>
        </div>
    }
}

// ---------------- environment tab ----------------

#[component]
fn EnvView(id: String) -> impl IntoView {
    let s = store();
    let id2 = id.clone();
    let env = Memo::new(move |_| s.envs.with(|es| es.iter().find(|e| e.id == id2).cloned()));
    let vars = RwSignal::new(Vec::<KV>::new());
    let key = StoredValue::new(format!("e:{id}"));
    let loaded = StoredValue::new(false);
    if let Some(Draft::Env { vars: v0 }) = DRAFTS.with(|m| m.borrow_mut().remove(&key.get_value())) {
        vars.set(v0);
        loaded.set_value(true);
    }
    let dirty = move || env.with(|e| e.as_ref().is_some_and(|e| !vars.with(|v| same_vars(&e.variables, v))));
    Effect::new(move |_| {
        if let Some(e) = env.get() {
            if !loaded.get_value() || !untrack(dirty) {
                if !vars.with_untracked(|v| same_vars(&e.variables, v)) {
                    vars.set(e.variables.clone());
                }
                doc(&key.get_value(), |d| *d = DocState { base: e.rev, ..Default::default() });
                loaded.set_value(true);
            }
        }
    });
    let body = move || serde_json::json!({ "variables": vars.get() });
    let send = move |auto: bool| {
        let Some(e) = env.get_untracked() else { return };
        if s.workspace_untracked().is_some_and(|w| w.role.can_edit()) {
            save_doc::<Environment>(&e.id, untrack(body), auto, |_| {});
        }
    };
    let first = s.save_signal.get_untracked();
    Effect::new(move |_| {
        if s.save_signal.get() != first {
            send(false);
        }
    });
    let id3 = StoredValue::new(id.clone());
    let is_active = move || s.active_env.get() == Some(id3.get_value());
    // A memo: team changes (e.g. someone added) must not rebuild editors while typing.
    let editable = Memo::new(move |_| s.can_edit());
    let readonly = move || !editable.get();
    let saving = Memo::new(move |_| s.doc_saves.with(|d| d.contains(&key.get_value())));
    let timer = autosave_doc(key, saving, editable, dirty, body, move || send(true));
    on_cleanup(move || {
        if let Some(h) = timer.get_value() {
            h.clear();
        }
        if !untrack(dirty) {
            return;
        }
        let d = Draft::Env { vars: vars.get_untracked() };
        let key = key.get_value();
        DRAFTS.with(|m| m.borrow_mut().insert(key.clone(), d.clone()));
        // Autosave doesn't wait for this tab to be shown again: the variable you just
        // changed is used by the request you switch to.
        let Some(e) = env.get_untracked() else { return };
        if may_autosave(s) && !doc(&key, |x| x.conflict) {
            save_doc::<Environment>(&e.id, untrack(body), true, move |ok| {
                if ok {
                    DRAFTS.with(|m| {
                        let mut m = m.borrow_mut();
                        if m.get(&key) == Some(&d) {
                            m.remove(&key);
                        }
                    });
                }
            });
        }
    });
    view! {
        <div class="request settings-view">
            <div class="req-head">
                <div class="crumbs"><span class="crumb current">"🌐 " {move || env.with(|e| e.as_ref().map(|e| e.name.clone()).unwrap_or_default())}</span></div>
                <div class="head-actions">
                    <Show when=dirty><span class="muted small">{move || doc_tag(saving.get())}</span></Show>
                    <button class="btn" on:click=move |_| s.set_env(if is_active() { None } else { Some(id3.get_value()) })>
                        {move || if is_active() { "✓ Active" } else { "Set active" }}
                    </button>
                    <button class="btn save" disabled=readonly on:click=move |_| send(false)>"💾 Save"</button>
                </div>
            </div>
            <div class="section">
                <KvTable rows=Signal::derive(move || vars.get()) on_change=Callback::new(move |v| vars.set(v)) key_label="Variable" readonly=readonly() />
                <p class="hint">"Use variables as {{name}} in URLs, headers, bodies and auth. Values are shared with everyone in this workspace."</p>
            </div>
        </div>
    }
}

/// Picker for the built-in random-data variables ({{$randomFirstName}} and friends).
/// Click one to copy it, then paste it anywhere a variable works.
#[component]
fn RandomVars() -> impl IntoView {
    let open = RwSignal::new(false);
    let filter = RwSignal::new(String::new());
    let s = store();
    let input = NodeRef::<leptos::html::Input>::new();
    Effect::new(move |_| {
        if let Some(i) = input.get() {
            let _ = i.focus();
        }
    });
    view! {
        <button class="icon-btn rand-btn" title="Random test data: {{$randomFirstName}}, {{$guid}}…" on:click=move |_| open.update(|o| *o = !*o)>"{$}"</button>
        <Show when=move || open.get()>
            <div class="menu-backdrop" on:click=move |_| open.set(false)></div>
            <div class="menu rand-menu">
                <input node_ref=input placeholder="Filter (name, email, uuid…)" prop:value=move || filter.get() on:input=move |ev| filter.set(event_target_value(&ev)) />
                <div class="muted small" style="padding:4px 6px">"Click to copy. A fresh value is made on every send."</div>
                {move || {
                    let f = filter.get().to_lowercase();
                    apiferry_core::fake::VARIABLES.iter()
                        .filter(|(n, d)| f.is_empty() || n.to_lowercase().contains(&f) || d.to_lowercase().contains(&f))
                        .map(|(n, d)| {
                            let token = format!("{{{{{n}}}}}");
                            let t2 = token.clone();
                            view! {
                                <div class="menu-item" on:click=move |_| {
                                    let t = t2.clone();
                                    open.set(false);
                                    spawn_local(async move { crate::api::copy_text(t).await; });
                                    s.toast(format!("Copied {}", t2));
                                }>
                                    <code class="var">{token}</code><span class="muted small">{*d}</span>
                                </div>
                            }
                        }).collect_view()
                }}
            </div>
        </Show>
    }
}

/// Test Results, like Postman's: All / Passed / Failed, one line per pm.test.
#[component]
fn TestResults(tab: Tab) -> impl IntoView {
    let filter = RwSignal::new("all");
    let list = move || {
        tab.tests.with(|t| {
            t.clone().unwrap_or_default().into_iter().filter(|x| match filter.get() {
                "passed" => x.passed && !x.skipped,
                "failed" => !x.passed,
                _ => true,
            }).collect::<Vec<_>>()
        })
    };
    view! {
        <div class="section tests">
            <div class="seg">
                <button class:active=move || filter.get() == "all" on:click=move |_| filter.set("all")>"All"</button>
                <button class:active=move || filter.get() == "passed" on:click=move |_| filter.set("passed")>"Passed"</button>
                <button class:active=move || filter.get() == "failed" on:click=move |_| filter.set("failed")>"Failed"</button>
            </div>
            <ul class="test-list">
                {move || {
                    let l = list();
                    if l.is_empty() {
                        return view! { <li class="muted small">"No tests here. Write pm.test(…) in Scripts → Post-response."</li> }.into_any();
                    }
                    l.into_iter().map(|t| {
                        let (cls, tag) = if t.skipped { ("skip", "SKIPPED") } else if t.passed { ("pass", "PASS") } else { ("fail", "FAIL") };
                        view! {
                            <li class=format!("test {cls}")>
                                <span class="tag">{tag}</span>
                                <span class="name">{t.name}</span>
                                {t.error.map(|e| view! { <span class="err">{format!("| {e}")}</span> })}
                            </li>
                        }
                    }).collect_view().into_any()
                }}
            </ul>
        </div>
    }
}
