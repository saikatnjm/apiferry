//! The main editor area: request builder + response viewer, collection and environment tabs.
use crate::icons::icon;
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
        TabKind::Request if tab.draft.with_untracked(|d| crate::wsreq::is_socket(&d.method)) => view! { <crate::wsreq::WsView tab=tab /> }.into_any(),
        TabKind::Request if tab.draft.with_untracked(|d| d.method == crate::grpcreq::METHOD) => view! { <crate::grpcreq::GrpcView tab=tab /> }.into_any(),
        TabKind::Request => view! { <RequestView tab=tab /> }.into_any(),
        TabKind::Collection(id) => view! { <CollectionView id=id /> }.into_any(),
        TabKind::Environment(id) => view! { <EnvView id=id /> }.into_any(),
        TabKind::Runner(..) => view! { <crate::runner::RunnerView tab=tab /> }.into_any(),
        TabKind::Folder(id) => view! { <FolderView id=id /> }.into_any(),
    }
}

fn sub_tab(cur: RwSignal<&'static str>, id: &'static str, label: impl Fn() -> AnyView + Send + Sync + 'static) -> impl IntoView {
    view! {
        <button class="subtab" class:active=rx(move || cur.get() == id) on:click=ev_fn(leptos::ev::click, move |_| cur.set(id))>{label}</button>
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
    let editable = Memo::new(move |_| s.can_edit_item(tab.item_id.get().as_deref()));
    let readonly = move || !editable.get();

    let set_url = move |url: String| {
        // Postman habit: paste a cURL command into the URL bar to fill the whole request.
        if url.trim_start().starts_with("curl ") {
            if let Some(req) = apiferry_core::import::curl::first_request(&url) {
                draft.update(|d| {
                    let (desc, scripts) = (d.description.clone(), (d.pre_request_script.clone(), d.test_script.clone(), d.captures.clone(), d.examples.clone()));
                    *d = req;
                    if d.description.is_empty() { d.description = desc; }
                    (d.pre_request_script, d.test_script, d.captures, d.examples) = scripts;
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
            sort_with(&mut names, |a, b| a.cmp(b));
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

    let send_menu = RwSignal::new(false);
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
                    <When when=rx(move || editable.get() && s.settings.with(|x| x.autosave) && tab.item_id.with(|i| i.is_some()))>
                        <span class="muted small autosave-tag" title="Autosave is on. Switch it off, or change its delay, in Settings.">
                            {move || autosave_tag(tab.saving.get(), tab.dirty(), tab.conflict.with(|c| c.is_some()), s.online.get())}
                        </span>
                    </When>
                    <When when=rx(move || s.notices_on() && tab.item_id.with(|i| i.is_some()) && s.workspace().is_some_and(|w| !w.personal()))>
                        <button class="btn" title="Tell the team this request changed: they get a notification and open it with one click"
                            on:click=ev_fn(leptos::ev::click, move |_| if let Some(id) = tab.item_id.get_untracked() { s.notify_about(id) })>
                            <span class="ico">{icon("bell")}</span>"Notify team"
                        </button>
                    </When>
                    <ExamplesMenu tab=tab />
                    {crate::collab::comments_button(s, move || tab.item_id.get())}
                    {crate::collab::changelog_button(s, move || tab.item_id.get())}
                    // one click between top / bottom and side by side (Ctrl+Alt+V)
                    <button class="btn pane-switch" on:click=ev_fn(leptos::ev::click, move |_| s.toggle_two_pane())
                        title=rx(move || if s.two_pane.get() { "Show the response below the request (Ctrl+Alt+V)" } else { "Show the response beside the request (Ctrl+Alt+V)" })>
                        {move || if s.two_pane.get() { icon("pane-bottom").into_any() } else { icon("pane-right").into_any() }}
                    </button>
                    <button class="btn" title="Code snippet" on:click=ev_fn(leptos::ev::click, move |_| s.modal.set(Some(Modal::Code { tab: tab.key })))>
                        <span class="mono">"</>"</span>
                    </button>
                    <button class="btn save" disabled=readonly on:click=ev_fn(leptos::ev::click, move |_| s.save(tab, false))>
                        <span class="ico">{icon("save")}</span>"Save"
                    </button>
                </div>
            </div>

            <When when=rx(move || tab.conflict.get().is_some())>
                <div class="banner warn">
                    <span>{move || format!("{} saved a newer version of this request while you were editing.", tab.conflict.get().unwrap_or_default())}</span>
                    <button class="btn small" on:click=ev_fn(leptos::ev::click, move |_| s.take_theirs(tab))>"Use theirs"</button>
                    <button class="btn small primary" on:click=ev_fn(leptos::ev::click, move |_| s.save(tab, true))>"Keep mine (overwrite)"</button>
                </div>
            </When>
            <When when=rx(move || tab.item_id.get().is_none() && tab.saved.with(|r| r.url.starts_with('\u{0}')))>
                <div class="banner warn"><span>"This request was deleted by a teammate. Save it to keep your copy."</span></div>
            </When>

            <div class="url-bar">
                <select class=rx(move || format!("method {}", method_class(&draft.with(|d| d.method.clone()))))
                    disabled=readonly
                    prop:value=rx(move || draft.with(|d| d.method.clone()))
                    on:change=ev_fn(leptos::ev::change, move |ev| { let m = event_target_value(&ev); draft.update(|d| d.method = m) })>
                    {METHODS.iter().map(|m| view! { <option value=*m class=method_class(m)>{*m}</option> }).collect_view()}
                </select>
                <UrlInput tab=tab set_url=Callback::new(set_url) on_key=Callback::new(on_url_key) />
                <RandomVars />
                <div class="send-group">
                    // while sending, the button cancels (as in Postman): the reply is dropped
                    <button class="btn send" class:cancel=rx(move || tab.sending.get())
                        on:click=ev_fn(leptos::ev::click, move |_| if tab.sending.get_untracked() {
                            tab.send_id.update(|n| *n += 1);
                            tab.sending.set(false);
                            crate::graphql::stop(tab.key);
                            s.log("info", "Request cancelled", 0);
                        } else { s.send(tab) })>
                        {move || if tab.sending.get() { "Cancel" } else { "Send" }}
                    </button>
                    <button class="btn send send-more" title="More send options" disabled=rx(move || tab.sending.get()) on:click=ev_fn(leptos::ev::click, move |_| send_menu.update(|o| *o = !*o))>"▾"</button>
                    <When when=rx(move || send_menu.get())>
                        <div class="menu-backdrop" on:click=ev_fn(leptos::ev::click, move |_| send_menu.set(false))></div>
                        <div class="dropdown-menu send-menu">
                            <button class="menu-item" on:click=ev_fn(leptos::ev::click, move |_| { send_menu.set(false); tab.download.set(true); s.send(tab) })>"Send and Download"</button>
                        </div>
                    </When>
                </div>
            </div>
            <When when=rx(move || !unresolved().is_empty())>
                <div class="unresolved">
                    "Unresolved: "
                    {move || unresolved().into_iter().map(|n| view! { <code class="var bad">{format!("{{{{{n}}}}}")}</code> }).collect_view()}
                    <span class="muted">" — select an environment or add these to the collection's variables."</span>
                </div>
            </When>

            <div class="split" class:two-pane=rx(move || s.two_pane.get())
                style:grid-template-rows=rx(move || (!s.two_pane.get()).then(|| format!("{}fr 6px {}fr", s.split.get(), 1.0 - s.split.get())))
                style:grid-template-columns=rx(move || s.two_pane.get().then(|| format!("{}fr 6px {}fr", s.split.get(), 1.0 - s.split.get())))>
                <div class="req-pane">
                    <div class="subtabs">
                        {sub_tab(tab.section, "docs", move || view! { "Docs" }.into_any())}
                        {sub_tab(tab.section, "params", move || view! { "Params" {count_badge(draft.with(|d| d.params.iter().filter(|p| p.enabled && !p.key.is_empty()).count()))} }.into_any())}
                        {sub_tab(tab.section, "auth", move || view! { "Authorization" }.into_any())}
                        {sub_tab(tab.section, "headers", move || view! { "Headers" {count_badge(draft.with(|d| d.headers.iter().filter(|p| p.enabled && !p.key.is_empty()).count()))} }.into_any())}
                        {sub_tab(tab.section, "body", move || view! { "Body" {move || draft.with(|d| d.body != Body::None).then(|| view! { <span class="dot green"></span> })} }.into_any())}
                        {sub_tab(tab.section, "scripts", move || view! { "Scripts" {move || has_scripts().then(|| view! { <span class="dot green"></span> })} }.into_any())}
                        {sub_tab(tab.section, "capture", move || view! { "Capture" {count_badge(draft.with(|d| d.captures.iter().filter(|c| c.enabled && !c.var.is_empty()).count()))} }.into_any())}
                        {sub_tab(tab.section, "settings", move || view! { "Settings" {move || draft.with(|d| !d.settings.is_default()).then(|| view! { <span class="dot green"></span> })} }.into_any())}
                        <span class="spacer"></span>
                        <button class="link small cookies-link" on:click=ev_fn(leptos::ev::click, move |_| s.modal.set(Some(Modal::Cookies)))>"Cookies"</button>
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
                                    on_change=Callback::new(move |b| draft.update(|d| d.body = b)) readonly=readonly() tab=tab />
                            }.into_any(),
                            "settings" => view! { <RequestSettings draft=draft readonly=readonly() /> }.into_any(),
                            "capture" => view! {
                                <p class="hint">"After each send, save parts of the response into variables (active environment, or the collection when none is selected). Tip: click any value in the JSON response to add one. Paths: "<code>"body.data.token"</code>", "<code>"body.items[0].id"</code>", "<code>"header.Location"</code>", "<code>"status"</code>"."</p>
                                <KvTable key_label="Variable" value_label="From response" description=false
                                    rows=Signal::derive(move || draft.with(|d| d.captures.iter().map(|c| KV { key: c.var.clone(), value: c.from.clone(), enabled: c.enabled, ..Default::default() }).collect::<Vec<_>>()))
                                    on_change=Callback::new(move |rows: Vec<KV>| draft.update(|d| d.captures = rows.into_iter().map(|k| Capture { var: k.key, from: k.value, enabled: k.enabled }).collect()))
                                    readonly=readonly() />
                            }.into_any(),
                            "scripts" => view! {
                                <ScriptEditors
                                    pre=Signal::derive(move || draft.with(|d| d.pre_request_script.clone()))
                                    set_pre=Callback::new(move |v| draft.update(|d| d.pre_request_script = v))
                                    test=Signal::derive(move || draft.with(|d| d.test_script.clone()))
                                    set_test=Callback::new(move |v| draft.update(|d| d.test_script = v))
                                    readonly=readonly() />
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
            let f = if s.two_pane.get_untracked() {
                ((ev.client_x() as f64 - r.left()) / r.width()).clamp(0.2, 0.8)
            } else {
                ((ev.client_y() as f64 - r.top()) / r.height()).clamp(0.12, 0.88)
            };
            s.split.set(f);
        }
    };
    let end = move |_| {
        if dragging.get_untracked() {
            dragging.set(false);
            crate::api::ls_set("af.split", &s.split.get_untracked().to_string());
        }
    };
    view! { <div class="hsplit" class:active=rx(move || dragging.get()) on:pointerdown=ev_fn(leptos::ev::pointerdown, start) on:pointermove=ev_fn(leptos::ev::pointermove, moved) on:pointerup=ev_fn(leptos::ev::pointerup, end) on:pointercancel=ev_fn(leptos::ev::pointercancel, end)></div> }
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
    // Postman's response filter (JSONPath) and word wrap
    let jfilter = RwSignal::new(String::new());
    let filter_open = RwSignal::new(false);
    let wrap = RwSignal::new(crate::api::ls_get("af.wrap").as_deref() == Some("1"));
    let is_json = Memo::new(move |_| body_text.with(|t| { let t = t.trim_start(); t.starts_with('{') || t.starts_with('[') }));
    let filter_err = Memo::new(move |_| {
        let f = jfilter.get();
        if f.trim().is_empty() || f.trim() == "$" { return None; }
        body_text.with(|t| serde_json::from_str::<serde_json::Value>(t).ok()).and_then(|v| apiferry_core::jsonpath::filter(&v, &f).err())
    });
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
            let f = jfilter.get();
            let parsed = serde_json::from_str::<serde_json::Value>(t).map(|v| {
                if f.trim().is_empty() { v } else { apiferry_core::jsonpath::filter(&v, &f).unwrap_or(v) }
            });
            match parsed {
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
        if (m == "preview" && !is_html.get()) || (m == "visualize" && tab.visual.with(|v| v.is_none())) { "pretty" } else { m }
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
                        <div class="empty-art">{icon("updown")}</div>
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
                    let cookie_count = r.headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie")).count();
                    let set_cookies: Vec<String> = r.headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie")).map(|(_, v)| v.clone()).collect();
                    let headers = r.headers.clone();
                    view! {
                        <div class="resp-bar">
                            <div class="subtabs">
                                {sub_tab(tab.resp_section, "body", move || view! { "Body" }.into_any())}
                                {(cookie_count > 0).then(|| sub_tab(tab.resp_section, "cookies", move || view! { "Cookies" {count_badge(cookie_count)} }.into_any()))}
                                {sub_tab(tab.resp_section, "headers", move || view! { "Headers" {count_badge(header_count)} }.into_any())}
                                {move || tab.tests.with(|t| t.as_ref().map(|t| {
                                    let (pass, all) = (t.iter().filter(|x| x.passed && !x.skipped).count(), t.iter().filter(|x| !x.skipped).count());
                                    let label = format!("Test Results ({pass}/{all})");
                                    let cls = if pass == all { "ok" } else { "bad" };
                                    sub_tab(tab.resp_section, "tests", move || view! { <span class=format!("tests-tab {cls}")>{label.clone()}</span> }.into_any())
                                }))}
                            </div>
                            <div class="resp-meta">
                                {move || tab.example.get().map(|n| view! { <span class="example-tag" title="A saved example, not a live response">{format!("Example: {n}")}</span> })}
                                <span class=format!("status {}", status_class(r.status)) title=status_hint(r.status)>{format!("{} {}", r.status, r.status_text)}</span>
{time_breakdown(r.time_ms, r.timings.clone())}
                                <span class="meta" title=format!("Body: {}  ·  Headers: {} ({})", fmt_size(r.size), r.headers.len(), fmt_size(r.headers.iter().map(|(k, v)| (k.len() + v.len() + 4) as u64).sum()))>{fmt_size(r.size)}</span>
                                <When when=rx(move || tab.example.with(|e| e.is_none()))>
                                    <button class="btn small" title="Save this response as an example of the request (shared with the team)" on:click=ev_fn(leptos::ev::click, move |_| save_example(tab))>"Save as example"</button>
                                </When>
                            </div>
                        </div>
                        {move || if tab.resp_section.get() == "tests" {
                            view! { <TestResults tab=tab /> }.into_any()
                        } else if tab.resp_section.get() == "cookies" && cookie_count > 0 {
                            let rows = set_cookies.clone();
                            view! {
                                <div class="section">
                                    <table class="kv readonly">
                                        <thead><tr><th>"Name"</th><th>"Value"</th><th>"Domain"</th><th>"Path"</th><th>"Expires"</th><th>"HttpOnly"</th><th>"Secure"</th></tr></thead>
                                        <tbody>{rows.into_iter().map(|line| {
                                            let mut parts = line.split(';');
                                            let (n, v) = parts.next().and_then(|p| p.split_once('=')).map(|(a, b)| (a.trim().to_string(), b.trim().to_string())).unwrap_or_default();
                                            let (mut dom, mut path, mut exp, mut ho, mut sec) = (String::new(), String::from("/"), String::from("Session"), false, false);
                                            for a in parts {
                                                let (k, val) = a.split_once('=').map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string())).unwrap_or((a.trim().to_ascii_lowercase(), String::new()));
                                                match k.as_str() { "domain" => dom = val, "path" => path = val, "expires" => exp = val, "max-age" => exp = format!("in {val} s"), "httponly" => ho = true, "secure" => sec = true, _ => {} }
                                            }
                                            view! { <tr><td>{n}</td><td>{v}</td><td>{dom}</td><td>{path}</td><td>{exp}</td><td>{if ho { "true" } else { "false" }}</td><td>{if sec { "true" } else { "false" }}</td></tr> }
                                        }).collect_view()}</tbody>
                                    </table>
                                </div>
                            }.into_any()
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
                                        <button class:active=rx(move || mode() == "pretty") on:click=ev_fn(leptos::ev::click, move |_| view_mode.set("pretty"))>"Pretty"</button>
                                        <button class:active=rx(move || mode() == "raw") on:click=ev_fn(leptos::ev::click, move |_| view_mode.set("raw"))>"Raw"</button>
                                        <When when=rx(move || is_html.get())>
                                            <button class:active=rx(move || mode() == "preview") on:click=ev_fn(leptos::ev::click, move |_| view_mode.set("preview"))>"Preview"</button>
                                        </When>
                                        <When when=rx(move || tab.visual.with(|v| v.is_some()))>
                                            <button class:active=rx(move || mode() == "visualize") on:click=ev_fn(leptos::ev::click, move |_| view_mode.set("visualize"))
                                                title="What the post-response script drew with pm.visualizer.set()">"Visualize"</button>
                                        </When>
                                    </div>
                                    <span class="spacer"></span>
                                    <When when=rx(move || filter_open.get() && mode() == "pretty")>
                                        <input class="json-filter" class:bad=rx(move || filter_err.get().is_some()) placeholder="Filter using JSONPath: $.data[*].id"
                                            title=rx(move || filter_err.get().unwrap_or_else(|| "e.g. $.items[0].name, $.items[*].id, $..id".into()))
                                            spellcheck="false" prop:value=rx(move || jfilter.get()) on:input=ev_fn(leptos::ev::input, move |ev| jfilter.set(event_target_value(&ev))) />
                                    </When>
                                    <When when=rx(move || is_json.get() && mode() == "pretty")>
                                        <button class="icon-btn" class:on=rx(move || filter_open.get()) title="Filter response (JSONPath)"
                                            on:click=ev_fn(leptos::ev::click, move |_| { if filter_open.get_untracked() { jfilter.set(String::new()) } filter_open.update(|o| *o = !*o) })>{icon("filter")}</button>
                                    </When>
                                    <When when=rx(move || mode() != "preview" && mode() != "visualize")>
                                        <button class="icon-btn" class:on=rx(move || wrap.get()) title="Wrap lines"
                                            on:click=ev_fn(leptos::ev::click, move |_| { let w = !wrap.get_untracked(); crate::api::ls_set("af.wrap", if w { "1" } else { "0" }); wrap.set(w) })>{icon("wrap")}</button>
                                        <FindBar />
                                    </When>
                                    <button class="icon-btn" title="Copy" on:click=ev_fn(leptos::ev::click, copy)>{icon("copy")}</button>
                                    <button class="icon-btn" title="Save response to file" on:click=ev_fn(leptos::ev::click, save_file)>{icon("download")}</button>
                                </div>
                                {move || match mode() {
                                    "preview" => view! { <iframe class="preview" sandbox="" srcdoc=rx(move || body_text.get())></iframe> }.into_any(),
                                    // its own scripts run, in an opaque origin: no access to the app or its sign-in
                                    "visualize" => view! { <iframe class="preview visual" sandbox="allow-scripts" srcdoc=rx(move || tab.visual.get().unwrap_or_default())></iframe> }.into_any(),
                                    "raw" => view! { <pre class="resp-body raw" class:wrap=rx(move || wrap.get())>{move || body_text.get()}</pre> }.into_any(),
                                    _ => view! {
                                        <div class="code-view" class:wrap=rx(move || wrap.get())>
                                            <pre class="gutter">{move || lines.get()}</pre>
                                            <pre class="resp-body" title="Click a value to save it as a variable" inner_html=rx(move || pretty.with(|p| p.0.clone()))
                                                on:click=ev_fn(leptos::ev::click, move |ev: leptos::ev::MouseEvent| {
                                                    use wasm_bindgen::JsCast;
                                                    let Some(el) = ev.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else { return };
                                                    let Some(path) = el.get_attribute("data-p") else { return };
                                                    // only on a plain click, not when selecting text
                                                    if window().get_selection().ok().flatten().is_some_and(|s| !s.is_collapsed()) { return }
                                                    // paths are relative to the filtered value: Capture can't use them
                                                    if !jfilter.get_untracked().trim().is_empty() { return }
                                                    let raw = el.text_content().unwrap_or_default();
                                                    let value = serde_json::from_str::<serde_json::Value>(&raw).ok().map(|v| match v { serde_json::Value::String(s) => s, other => other.to_string() }).unwrap_or(raw);
                                                    let key = path.rsplit(['.', '[']).next().unwrap_or("").trim_end_matches(']').trim_matches('"').to_string();
                                                    let key = if key.chars().all(|c| c.is_ascii_digit()) || key.is_empty() { "value".to_string() } else { key };
                                                    picker.set(Some(Picked { path: format!("body.{path}").replace("body.[", "body["), value, var: key, x: ev.client_x(), y: ev.client_y() }));
                                                })></pre>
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
                    <div class="menu-backdrop" on:click=ev_fn(leptos::ev::click, move |_| picker.set(None))></div>
                    <form class="var-pop" style=format!("left:{x}px;top:{y}px") on:submit=ev_fn(leptos::ev::submit, move |ev| { ev.prevent_default(); save_var() })>
                        <div class="var-pop-title">"Save as variable"</div>
                        <div class="muted small mono ellipsis" title=p.value.clone()>{format!("{} = {}", p.path, p.value.chars().take(60).collect::<String>())}</div>
                        <div class="inline">
                            <span class="muted">"{{"</span>
                            <input node_ref=var_input required prop:value=p.var.clone() on:input=ev_fn(leptos::ev::input, move |ev| { let v = event_target_value(&ev); picker.update(|pp| if let Some(pp) = pp { pp.var = v }) }) />
                            <span class="muted">"}}"</span>
                        </div>
                        <label class="radio"><input type="checkbox" prop:checked=rx(move || keep.get()) on:change=ev_fn(leptos::ev::change, move |ev| keep.set(event_target_checked(&ev))) />" Update on every send"</label>
                        <div class="inline">
                            <span class="muted small">{move || if s.active_env.get().is_some() { "Saved in the active environment" } else if tab.item_id.get().is_some() { "Saved in the collection (no environment selected)" } else { "Select an environment (top right) to store it" }}</span>
                            <span class="spacer"></span>
                            <button class="btn primary" type="submit">"Save"</button>
                        </div>
                    </form>
                }
            })}
            <When when=rx(move || tab.sending.get() && resp.with(|r| r.is_some()))>
                <div class="sending-overlay">"Sending request…"</div>
            </When>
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
    Collection { desc: String, auth: Auth, vars: Vec<KV>, pre: String, test: String },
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
                let cur = e.body.get("current").and_then(|c| apiferry_core::de::from_value::<T>(c.clone()).ok());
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
    let pre = RwSignal::new(String::new());
    let test = RwSignal::new(String::new());
    let key = StoredValue::new(format!("c:{id}"));
    // Unsaved edits survive switching tabs (the view is rebuilt per active tab).
    let loaded = StoredValue::new(false);
    if let Some(Draft::Collection { desc: d0, auth: a0, vars: v0, pre: p0, test: t0 }) = DRAFTS.with(|m| m.borrow_mut().remove(&key.get_value())) {
        desc.set(d0);
        auth.set(a0);
        vars.set(v0);
        pre.set(p0);
        test.set(t0);
        loaded.set_value(true);
    }
    let dirty = move || col.with(|c| c.as_ref().is_some_and(|c| c.description != desc.get() || c.auth != auth.get() || !vars.with(|v| same_vars(&c.variables, v)) || c.pre_request_script != pre.get() || c.test_script != test.get()));
    // load (and reload when someone else saves, if we have no local edits)
    Effect::new(move |_| {
        if let Some(c) = col.get() {
            if !loaded.get_value() || !untrack(dirty) {
                set_if_new(desc, &c.description);
                set_if_new(auth, &c.auth);
                set_if_new(pre, &c.pre_request_script);
                set_if_new(test, &c.test_script);
                if !vars.with_untracked(|v| same_vars(&c.variables, v)) {
                    vars.set(c.variables.clone());
                }
                doc(&key.get_value(), |d| *d = DocState { base: c.rev, ..Default::default() });
                loaded.set_value(true);
            }
        }
    });
    let body = move || serde_json::json!({ "description": desc.get(), "auth": auth.get(), "variables": vars.get(), "pre_request_script": pre.get(), "test_script": test.get() });
    let send = move |auto: bool| {
        let Some(c) = col.get_untracked() else { return };
        if s.can_edit_col(&c.id) {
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
    let editable = Memo::new(move |_| col.with(|c| c.as_ref().map(|c| c.id.clone())).is_some_and(|id| s.can_edit_col(&id)));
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
        let d = Draft::Collection { desc: desc.get_untracked(), auth: auth.get_untracked(), vars: vars.get_untracked(), pre: pre.get_untracked(), test: test.get_untracked() };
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
                <div class="crumbs"><span class="crumb current">{icon("collection")}" " {move || col.with(|c| c.as_ref().map(|c| c.name.clone()).unwrap_or_default())}</span></div>
                <div class="head-actions">
                    <When when=rx(dirty)><span class="muted small">{move || doc_tag(saving.get())}</span></When>
                    {move || col.with(|c| c.as_ref().map(|c| c.id.clone())).map(|id| view! { <crate::collab::ForkBar id=id /> })}
                    <When when=rx(move || s.role().can_manage())>
                        <button class="btn" title="Give someone Editor or Viewer on this collection only"
                            on:click=ev_fn(leptos::ev::click, move |_| if let Some(c) = col.get_untracked() { s.modal.set(Some(Modal::CollectionRoles { id: c.id })) })>{icon("users")}" Roles"</button>
                    </When>
                    {crate::collab::comments_button(s, move || col.with(|c| c.as_ref().map(|c| c.id.clone())))}
                    {crate::collab::changelog_button(s, move || col.with(|c| c.as_ref().map(|c| c.id.clone())))}
                    <button class="btn" title="Collection Runner" on:click=ev_fn(leptos::ev::click, move |_| if let Some(c) = col.get_untracked() { s.open_runner(&c.id, None) })>"▶ Run"</button>
                    <button class="btn save" disabled=readonly on:click=ev_fn(leptos::ev::click, move |_| send(false))>{icon("save")}" Save"</button>
                </div>
            </div>
            <div class="subtabs">
                {sub_tab(section, "overview", || view! { "Overview" }.into_any())}
                {sub_tab(section, "auth", || view! { "Authorization" }.into_any())}
                {sub_tab(section, "scripts", move || view! { "Scripts" {move || (!pre.with(|p| p.trim().is_empty()) || !test.with(|t| t.trim().is_empty())).then(|| view! { <span class="dot green"></span> })} }.into_any())}
                {sub_tab(section, "vars", move || view! { "Variables" {count_badge(vars.with(|v| v.len()))} }.into_any())}
            </div>
            <div class="section">
                {move || match section.get() {
                    "auth" => view! {
                        <p class="hint">"Requests and folders set to \"Inherit auth from parent\" use this."</p>
                        <AuthEditor allow_inherit=false auth=Signal::derive(move || auth.get()) on_change=Callback::new(move |a| auth.set(a)) />
                    }.into_any(),
                    "scripts" => view! {
                        <p class="hint">"Runs before (Pre-request) or after (Post-response) every request in this collection, ahead of folder and request scripts."</p>
                        <ScriptEditors pre=Signal::derive(move || pre.get()) set_pre=Callback::new(move |v| pre.set(v))
                            test=Signal::derive(move || test.get()) set_test=Callback::new(move |v| test.set(v)) readonly=readonly() />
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
                <div class="crumbs"><span class="crumb current">{icon("env")}" " {move || env.with(|e| e.as_ref().map(|e| e.name.clone()).unwrap_or_default())}</span></div>
                <div class="head-actions">
                    <When when=rx(dirty)><span class="muted small">{move || doc_tag(saving.get())}</span></When>
                    {crate::collab::changelog_button(s, move || Some(id3.get_value()))}
                    <button class="btn" on:click=ev_fn(leptos::ev::click, move |_| s.set_env(if is_active() { None } else { Some(id3.get_value()) }))>
                        {move || if is_active() { "✓ Active" } else { "Set active" }}
                    </button>
                    <button class="btn save" disabled=readonly on:click=ev_fn(leptos::ev::click, move |_| send(false))>{icon("save")}" Save"</button>
                </div>
            </div>
            <div class="section">
                <EnvTable vars=vars env_id=id3.get_value() readonly=readonly() />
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
        <button class="icon-btn rand-btn" title="Random test data: {{$randomFirstName}}, {{$guid}}…" on:click=ev_fn(leptos::ev::click, move |_| open.update(|o| *o = !*o))>"{$}"</button>
        <When when=rx(move || open.get())>
            <div class="menu-backdrop" on:click=ev_fn(leptos::ev::click, move |_| open.set(false))></div>
            <div class="menu rand-menu">
                <input node_ref=input placeholder="Filter (name, email, uuid…)" prop:value=rx(move || filter.get()) on:input=ev_fn(leptos::ev::input, move |ev| filter.set(event_target_value(&ev))) />
                <div class="muted small" style="padding:4px 6px">"Click to copy. A fresh value is made on every send."</div>
                {move || {
                    let f = filter.get().to_lowercase();
                    apiferry_core::fake::VARIABLES.iter()
                        .filter(|(n, d)| f.is_empty() || n.to_lowercase().contains(&f) || d.to_lowercase().contains(&f))
                        .map(|(n, d)| {
                            let token = format!("{{{{{n}}}}}");
                            let t2 = token.clone();
                            view! {
                                <div class="menu-item" on:click=ev_fn(leptos::ev::click, move |_| {
                                    let t = t2.clone();
                                    open.set(false);
                                    spawn_local(async move { crate::api::copy_text(t).await; });
                                    s.toast(format!("Copied {}", t2));
                                })>
                                    <code class="var">{token}</code><span class="muted small">{*d}</span>
                                </div>
                            }
                        }).collect_view()
                }}
            </div>
        </When>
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
                <button class:active=rx(move || filter.get() == "all") on:click=ev_fn(leptos::ev::click, move |_| filter.set("all"))>"All"</button>
                <button class:active=rx(move || filter.get() == "passed") on:click=ev_fn(leptos::ev::click, move |_| filter.set("passed"))>"Passed"</button>
                <button class:active=rx(move || filter.get() == "failed") on:click=ev_fn(leptos::ev::click, move |_| filter.set("failed"))>"Failed"</button>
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

/// The URL box, as in Postman: `{{variables}}` coloured (green: has a value, red: none),
/// the values on hover, and `{{` suggests names as you type (↑ ↓, Enter or Tab, Esc).
#[component]
fn UrlInput(tab: Tab, set_url: Callback<String>, on_key: Callback<leptos::ev::KeyboardEvent>) -> impl IntoView {
    use apiferry_core::resolve::{open_var_at, var_segments};
    let s = store();
    let draft = tab.draft;
    let input = NodeRef::<leptos::html::Input>::new();
    let hl = NodeRef::<leptos::html::Div>::new();
    // (where "{{" starts, what is typed after it)
    let ac = RwSignal::new(None::<(usize, String)>);
    let sel = RwSignal::new(0usize);
    let vars = Memo::new(move |_| s.vars_for(&tab));
    let candidates = Memo::new(move |_| {
        let Some((_, typed)) = ac.get() else { return vec![] };
        let t = typed.to_lowercase();
        let mut out: Vec<(String, String)> = vars.with(|v| v.names().into_iter().map(|n| { let val = v.peek(&n).unwrap_or("").to_string(); (n, val) }).collect());
        out.extend(apiferry_core::fake::VARIABLES.iter().map(|(n, d)| (n.to_string(), d.to_string())));
        let mut out: Vec<_> = out.into_iter().filter(|(n, _)| n.to_lowercase().contains(&t)).collect();
        // names that start with what was typed first
        sort_with(&mut out, |(a, _), (b, _)| (!a.to_lowercase().starts_with(&t)).cmp(&!b.to_lowercase().starts_with(&t)));
        out.truncate(10);
        out
    });
    let sync_scroll = move || {
        if let (Some(i), Some(h)) = (input.get_untracked(), hl.get_untracked()) {
            h.set_scroll_left(i.scroll_left());
        }
    };
    let check_ac = move || {
        let Some(i) = input.get_untracked() else { return };
        let caret = i.selection_start().ok().flatten().unwrap_or(0) as usize;
        // selection offsets count UTF-16 units; turn them into a byte offset
        let text = i.value();
        let byte = text.encode_utf16().take(caret).collect::<Vec<_>>();
        let byte = String::from_utf16_lossy(&byte).len();
        let next = open_var_at(&text, byte);
        if next.as_ref().map(|x| &x.1) != ac.get_untracked().as_ref().map(|x| &x.1) {
            sel.set(0);
        }
        ac.set(next);
    };
    let pick = move |name: String| {
        let (Some(i), Some((start, _))) = (input.get_untracked(), ac.get_untracked()) else { return };
        let text = i.value();
        let caret = i.selection_start().ok().flatten().unwrap_or(0) as usize;
        let caret = String::from_utf16_lossy(&text.encode_utf16().take(caret).collect::<Vec<_>>()).len();
        // the caret moved away from the "{{" since the list opened
        if caret < start + 2 || !text.is_char_boundary(caret) || open_var_at(&text, caret).is_none_or(|(st, _)| st != start) {
            ac.set(None);
            return;
        }
        let after = text[caret..].strip_prefix("}}").unwrap_or(&text[caret..]);
        let head = format!("{}{{{{{name}}}}}", &text[..start]);
        let new = format!("{head}{after}");
        set_url.run(new.clone());
        i.set_value(&new);
        let pos = head.encode_utf16().count() as u32;
        let _ = i.set_selection_range(pos, pos);
        ac.set(None);
    };
    let keydown = move |ev: leptos::ev::KeyboardEvent| {
        let n = candidates.with_untracked(|c| c.len());
        if ac.get_untracked().is_some() && n > 0 {
            match ev.key().as_str() {
                "ArrowDown" => { ev.prevent_default(); sel.update(|x| *x = (*x + 1) % n); return }
                "ArrowUp" => { ev.prevent_default(); sel.update(|x| *x = (*x + n - 1) % n); return }
                "Enter" | "Tab" if !ev.ctrl_key() && !ev.meta_key() => {
                    ev.prevent_default();
                    let name = candidates.with_untracked(|c| c.get(sel.get_untracked()).map(|x| x.0.clone()));
                    if let Some(name) = name { pick(name) }
                    return;
                }
                "Escape" => { ac.set(None); return }
                _ => {}
            }
        }
        on_key.run(ev);
    };
    let hover = move || {
        let lines: Vec<String> = draft.with(|d| var_segments(&d.url)).into_iter().filter_map(|(_, n)| n).map(|n| {
            vars.with(|v| match v.peek(&n) {
                Some(val) => format!("{{{{{n}}}}} = {val}"),
                None if n.starts_with('$') && v.has(&n) => format!("{{{{{n}}}}} = a new random value each send"),
                None => format!("{{{{{n}}}}}: no value. Select an environment or add it to the collection's variables."),
            })
        }).collect();
        lines.join("\n")
    };
    view! {
        <div class="url-wrap">
            <div class="url-hl" node_ref=hl aria-hidden="true">
                {move || draft.with(|d| var_segments(&d.url)).into_iter().map(|(text, name)| match name {
                    Some(n) => {
                        let ok = vars.with(|v| v.has(&n));
                        view! { <span class=if ok { "v ok" } else { "v bad" }>{text}</span> }.into_any()
                    }
                    None => view! { <span>{text}</span> }.into_any(),
                }).collect_view()}
            </div>
            <input class="url" spellcheck="false" placeholder="Enter URL or paste text" node_ref=input
                title=hover
                prop:value=rx(move || draft.with(|d| d.url.clone()))
                on:input=ev_fn(leptos::ev::input, move |ev| { set_url.run(event_target_value(&ev)); check_ac(); sync_scroll() })
                on:keyup=ev_fn(leptos::ev::keyup, move |ev: leptos::ev::KeyboardEvent| {
                    sync_scroll();
                    // caret moves change what is being completed
                    if matches!(ev.key().as_str(), "ArrowLeft" | "ArrowRight" | "Home" | "End") { check_ac() }
                })
                on:click=ev_fn(leptos::ev::click, move |_| { check_ac(); sync_scroll() })
                on:scroll=ev_fn(leptos::ev::scroll, move |_| sync_scroll())
                on:blur=ev_fn(leptos::ev::blur, move |_| set_timeout(move || ac.set(None), std::time::Duration::from_millis(150)))
                on:keydown=ev_fn(leptos::ev::keydown, keydown) />
            <When when=rx(move || ac.with(|a| a.is_some()) && candidates.with(|c| !c.is_empty()))>
                <ul class="var-ac" role="listbox">
                    {move || candidates.get().into_iter().enumerate().map(|(i, (name, hint))| {
                        let n2 = name.clone();
                        view! {
                            <li class:active=rx(move || sel.get() == i) role="option"
                                on:mousedown=ev_fn(leptos::ev::mousedown, move |ev| { ev.prevent_default(); pick(n2.clone()) })>
                                <span class="name">{name}</span><span class="hint">{hint}</span>
                            </li>
                        }
                    }).collect_view()}
                </ul>
            </When>
        </div>
    }
}

#[wasm_bindgen::prelude::wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = window, js_name = afFind)]
    fn af_find(q: &str, step: i32) -> Vec<u32>;
}

/// Find in the response body (Ctrl+F, Enter / Shift+Enter, Esc), like Postman's search.
#[component]
fn FindBar() -> impl IntoView {
    let s = store();
    let q = RwSignal::new(String::new());
    let pos = RwSignal::new((0u32, 0u32));
    let input = NodeRef::<leptos::html::Input>::new();
    let go = move |step: i32| {
        let r = af_find(&q.get_untracked(), step);
        pos.set((r.first().copied().unwrap_or(0), r.get(1).copied().unwrap_or(0)));
    };
    Effect::new(move |_| {
        if s.find_open.get() {
            if let Some(i) = input.get() {
                let _ = i.focus();
                i.select();
            }
        }
    });
    on_cleanup(move || { let _ = af_find("", 0); });
    view! {
        {move || if s.find_open.get() {
            view! {
                <div class="find-bar">
                    <input node_ref=input placeholder="Find in response" prop:value=rx(move || q.get())
                        on:input=ev_fn(leptos::ev::input, move |ev| { q.set(event_target_value(&ev)); go(0) })
                        on:keydown=ev_fn(leptos::ev::keydown, move |ev: leptos::ev::KeyboardEvent| match ev.key().as_str() {
                            "Enter" => { ev.prevent_default(); go(if ev.shift_key() { -1 } else { 1 }) }
                            "Escape" => { ev.stop_propagation(); let _ = af_find("", 0); s.find_open.set(false) }
                            _ => {}
                        }) />
                    <span class="muted small count">{move || { let (c, n) = pos.get(); if q.with(|q| q.is_empty()) { String::new() } else if n == 0 { "No results".into() } else { format!("{c} of {n}") } }}</span>
                    <button class="icon-btn" title="Previous (Shift+Enter)" on:click=ev_fn(leptos::ev::click, move |_| go(-1))>"↑"</button>
                    <button class="icon-btn" title="Next (Enter)" on:click=ev_fn(leptos::ev::click, move |_| go(1))>"↓"</button>
                    <button class="icon-btn" title="Close (Esc)" on:click=ev_fn(leptos::ev::click, move |_| { let _ = af_find("", 0); s.find_open.set(false) })>"×"</button>
                </div>
            }.into_any()
        } else {
            view! { <button class="icon-btn" title="Find in response (Ctrl+F)" on:click=ev_fn(leptos::ev::click, move |_| s.find_open.set(true))>{icon("search")}</button> }.into_any()
        }}
    }
}

const PRE_SNIPPETS: &[(&str, &str)] = &[
    ("Get an environment variable", "pm.environment.get(\"variable_key\");"),
    ("Get a collection variable", "pm.collectionVariables.get(\"variable_key\");"),
    ("Get a global variable", "pm.globals.get(\"variable_key\");"),
    ("Get a variable", "pm.variables.get(\"variable_key\");"),
    ("Set an environment variable", "pm.environment.set(\"variable_key\", \"variable_value\");"),
    ("Set a collection variable", "pm.collectionVariables.set(\"variable_key\", \"variable_value\");"),
    ("Set a global variable", "pm.globals.set(\"variable_key\", \"variable_value\");"),
    ("Clear an environment variable", "pm.environment.unset(\"variable_key\");"),
    ("Add a header", "pm.request.headers.add({ key: \"X-Header\", value: \"value\" });"),
    ("Send a request", "pm.sendRequest(\"https://postman-echo.com/get\", function (err, response) {\n    console.log(response.json());\n});"),
];

const POST_SNIPPETS: &[(&str, &str)] = &[
    ("Status code: Code is 200", "pm.test(\"Status code is 200\", function () {\n    pm.response.to.have.status(200);\n});"),
    ("Status code: Successful POST request", "pm.test(\"Successful POST request\", function () {\n    pm.expect(pm.response.code).to.be.oneOf([201, 202]);\n});"),
    ("Visualize response as a table", "var template = `\n<table>\n    <tr><th>Key</th><th>Value</th></tr>\n    {{#each response}}\n    <tr><td>{{@key}}</td><td>{{this}}</td></tr>\n    {{/each}}\n</table>`;\n\npm.visualizer.set(template, { response: pm.response.json() });"),
    ("Response body: Contains string", "pm.test(\"Body matches string\", function () {\n    pm.expect(pm.response.text()).to.include(\"string_you_want_to_search\");\n});"),
    ("Response body: JSON value check", "pm.test(\"Your test name\", function () {\n    var jsonData = pm.response.json();\n    pm.expect(jsonData.value).to.eql(100);\n});"),
    ("Response body: Is equal to a string", "pm.test(\"Body is correct\", function () {\n    pm.response.to.have.body(\"response_body_string\");\n});"),
    ("Response headers: Content-Type header check", "pm.test(\"Content-Type is present\", function () {\n    pm.response.to.have.header(\"Content-Type\");\n});"),
    ("Response time is less than 200ms", "pm.test(\"Response time is less than 200ms\", function () {\n    pm.expect(pm.response.responseTime).to.be.below(200);\n});"),
    ("Set an environment variable from the response", "pm.environment.set(\"token\", pm.response.json().token);"),
    ("Set a collection variable", "pm.collectionVariables.set(\"variable_key\", \"variable_value\");"),
    ("Get an environment variable", "pm.environment.get(\"variable_key\");"),
    ("Log the response", "console.log(pm.response.json());"),
];

/// Scripts, laid out like Postman's: Pre-request / Post-response on the left, the editor,
/// and Snippets on the right (click one to add it).
#[component]
pub fn ScriptEditors(pre: Signal<String>, set_pre: Callback<String>, test: Signal<String>, set_test: Callback<String>, #[prop(optional)] readonly: bool) -> impl IntoView {
    let which = RwSignal::new(if pre.get_untracked().trim().is_empty() && !test.get_untracked().trim().is_empty() { "post" } else { "pre" });
    let add = move |code: &str| {
        let (cur, set) = if which.get_untracked() == "pre" { (pre.get_untracked(), set_pre) } else { (test.get_untracked(), set_test) };
        let sep = if cur.is_empty() || cur.ends_with('\n') { "" } else { "\n" };
        set.run(format!("{cur}{sep}{code}\n"));
    };
    view! {
        <div class="scripts">
            <div class="script-tabs">
                <button class:active=rx(move || which.get() == "pre") on:click=ev_fn(leptos::ev::click, move |_| which.set("pre"))>
                    "Pre-request" {move || (!pre.with(|p| p.trim().is_empty())).then(|| view! { <span class="dot green"></span> })}
                </button>
                <button class:active=rx(move || which.get() == "post") on:click=ev_fn(leptos::ev::click, move |_| which.set("post"))>
                    "Post-response" {move || (!test.with(|p| p.trim().is_empty())).then(|| view! { <span class="dot green"></span> })}
                </button>
            </div>
            <div class="script-code">
                {move || if which.get() == "pre" {
                    view! { <CodeArea value=pre on_change=set_pre readonly=readonly placeholder="// Runs before the request is sent. Example: pm.environment.set(\"ts\", Date.now());" /> }.into_any()
                } else {
                    view! { <CodeArea value=test on_change=set_test readonly=readonly placeholder="// Runs after the response arrives. Example: pm.test(\"Status code is 200\", () => pm.response.to.have.status(200));" /> }.into_any()
                }}
            </div>
            <div class="snippets">
                <div class="sub-label">"Snippets"</div>
                {move || (if which.get() == "pre" { PRE_SNIPPETS } else { POST_SNIPPETS }).iter().map(|(label, code)| {
                    let code = *code;
                    view! { <button class="snippet-link" disabled=readonly title=code on:click=ev_fn(leptos::ev::click, move |_| add(code))>{*label}</button> }
                }).collect_view()}
            </div>
        </div>
    }
}

/// A folder's settings, as in Postman: Overview, Authorization, Scripts. Saved with Save
/// (Ctrl+S); a teammate's newer version shows when you have no unsaved edits.
#[component]
fn FolderView(id: String) -> impl IntoView {
    let s = store();
    let id_v = StoredValue::new(id.clone());
    let item = Memo::new(move |_| s.items.with(|is| is.iter().find(|i| i.id == id_v.get_value()).cloned()));
    let folder = move || item.with(|i| match i.as_ref().map(|i| &i.data) { Some(ItemData::Folder(f)) => Some(f.clone()), _ => None });
    let section = RwSignal::new("overview");
    let desc = RwSignal::new(String::new());
    let auth = RwSignal::new(Auth::Inherit);
    let pre = RwSignal::new(String::new());
    let test = RwSignal::new(String::new());
    let base = StoredValue::new(0i64);
    let saving = RwSignal::new(false);
    let current = move || FolderData { auth: auth.get(), description: desc.get(), pre_request_script: pre.get(), test_script: test.get() };
    let dirty = move || folder().is_some_and(|f| f != current());
    Effect::new(move |_| {
        if let (Some(f), Some(it)) = (folder(), item.get()) {
            if base.get_value() == 0 || !untrack(dirty) {
                set_if_new(desc, &f.description);
                set_if_new(auth, &f.auth);
                set_if_new(pre, &f.pre_request_script);
                set_if_new(test, &f.test_script);
                base.set_value(it.rev);
            }
        }
    });
    let editable = Memo::new(move |_| item.with(|i| i.as_ref().map(|i| i.collection_id.clone())).map_or_else(|| s.can_edit(), |c| s.can_edit_col(&c)));
    let save = move || {
        if !editable.get_untracked() || saving.get_untracked() {
            return;
        }
        let data = ItemData::Folder(untrack(current));
        let id = id_v.get_value();
        saving.set(true);
        spawn_local(async move {
            let body = serde_json::json!({ "data": data, "base_rev": base.get_value() });
            match crate::api::put::<Item>(&format!("/items/{id}"), &body).await {
                Ok(it) => {
                    base.set_value(it.rev);
                    s.apply(Event::ItemUpserted { workspace_id: String::new(), item: it });
                    s.toast("Folder saved");
                }
                Err(e) if e.status == 409 => s.error("A teammate changed this folder meanwhile. Copy your edits, close the tab and open it again."),
                Err(e) => s.error(e.msg),
            }
            saving.try_set(false);
        });
    };
    let first = s.save_signal.get_untracked();
    Effect::new(move |_| {
        if s.save_signal.get() != first {
            save();
        }
    });
    let readonly = move || !editable.get();
    view! {
        <div class="request settings-view">
            <div class="req-head">
                <div class="crumbs"><span class="crumb current">{icon("folder")}" " {move || item.with(|i| i.as_ref().map(|i| i.name.clone()).unwrap_or_default())}</span></div>
                <div class="head-actions">
                    <When when=rx(dirty)><span class="muted small">{move || if saving.get() { "Saving…" } else { "Unsaved changes" }}</span></When>
                    <button class="btn" title="Run this folder" on:click=ev_fn(leptos::ev::click, move |_| if let Some(it) = item.get_untracked() { s.open_runner(&it.collection_id, Some(it.id)) })>"▶ Run"</button>
                    <button class="btn save" disabled=readonly on:click=ev_fn(leptos::ev::click, move |_| save())>{icon("save")}" Save"</button>
                </div>
            </div>
            <div class="subtabs">
                {sub_tab(section, "overview", || view! { "Overview" }.into_any())}
                {sub_tab(section, "auth", || view! { "Authorization" }.into_any())}
                {sub_tab(section, "scripts", move || view! { "Scripts" {move || (!pre.with(|p| p.trim().is_empty()) || !test.with(|t| t.trim().is_empty())).then(|| view! { <span class="dot green"></span> })} }.into_any())}
            </div>
            <div class="section">
                {move || match section.get() {
                    "auth" => view! {
                        <p class="hint">"Requests in this folder set to \"Inherit auth from parent\" use this."</p>
                        <AuthEditor auth=Signal::derive(move || auth.get()) on_change=Callback::new(move |a| auth.set(a)) />
                    }.into_any(),
                    "scripts" => view! {
                        <p class="hint">"Runs for every request in this folder: after the collection's scripts, before the request's own."</p>
                        <ScriptEditors pre=Signal::derive(move || pre.get()) set_pre=Callback::new(move |v| pre.set(v))
                            test=Signal::derive(move || test.get()) set_test=Callback::new(move |v| test.set(v)) readonly=readonly() />
                    }.into_any(),
                    _ => view! {
                        <div class="sub-label">"Description"</div>
                        <CodeArea value=Signal::derive(move || desc.get()) on_change=Callback::new(move |v| desc.set(v)) placeholder="Describe this folder" readonly=readonly() />
                    }.into_any(),
                }}
            </div>
        </div>
    }
}

/// Short meaning of a status code, for the hover on the status in the response bar.
fn status_hint(code: u16) -> &'static str {
    match code {
        200 => "OK: the request succeeded.",
        201 => "Created: the request succeeded and a new resource was created.",
        202 => "Accepted: received, but not acted on yet.",
        204 => "No Content: succeeded, nothing to send back.",
        301 | 308 => "Moved Permanently: the resource has a new URL.",
        302 | 303 | 307 => "Found: the resource is temporarily at another URL.",
        304 => "Not Modified: use the cached copy.",
        400 => "Bad Request: the server could not understand the request.",
        401 => "Unauthorized: authentication is needed or failed.",
        403 => "Forbidden: you don't have permission.",
        404 => "Not Found: nothing at this URL.",
        405 => "Method Not Allowed for this URL.",
        409 => "Conflict with the current state of the resource.",
        415 => "Unsupported Media Type: check Content-Type.",
        422 => "Unprocessable: the data failed validation.",
        429 => "Too Many Requests: slow down (rate limited).",
        500 => "Internal Server Error.",
        502 => "Bad Gateway: an upstream server failed.",
        503 => "Service Unavailable: overloaded or down for maintenance.",
        504 => "Gateway Timeout: an upstream server took too long.",
        c if c < 300 => "Success",
        c if c < 400 => "Redirection",
        c if c < 500 => "Client error",
        _ => "Server error",
    }
}

/// "Save as example": the response now shown is kept with the request (Postman's examples).
fn save_example(tab: Tab) {
    let s = store();
    let Some(RespState::Done(r)) = tab.response.get_untracked() else { return };
    if r.body_is_base64 {
        return s.error("Binary responses can't be saved as examples.");
    }
    let n = tab.draft.with_untracked(|d| d.examples.len()) + 1;
    let name = format!("{} {}", r.status, if r.status_text.is_empty() { format!("example {n}") } else { r.status_text.clone() });
    tab.draft.update(|d| d.examples.push(Example { name: name.clone(), status: r.status, status_text: r.status_text.clone(), headers: r.headers.clone(), body: r.body.clone() }));
    tab.example.set(Some(name.clone()));
    if tab.item_id.get_untracked().is_some() {
        s.save(tab, false);
    }
    s.toast(format!("Saved as example \"{name}\""));
}

/// The request's saved examples: show one in the response pane, rename or delete it.
#[component]
fn ExamplesMenu(tab: Tab) -> impl IntoView {
    let s = store();
    let open = RwSignal::new(false);
    let count = move || tab.draft.with(|d| d.examples.len());
    let show = move |i: usize| {
        let Some(e) = tab.draft.with_untracked(|d| d.examples.get(i).cloned()) else { return };
        tab.tests.set(None);
        tab.example.set(Some(e.name.clone()));
        tab.response.set(Some(RespState::Done(SendResponse { status: e.status, status_text: e.status_text, size: e.body.len() as u64, headers: e.headers, body: e.body, body_is_base64: false, time_ms: 0, timings: None })));
        open.set(false);
    };
    view! {
        <When when=rx(move || count() != 0)>
            <div class="dropdown">
                <button class="btn" title="Saved examples of this request" on:click=ev_fn(leptos::ev::click, move |_| open.update(|o| *o = !*o))>
                    {move || format!("Examples ({}) ▾", count())}
                </button>
                <When when=rx(move || open.get())>
                    <div class="menu-backdrop" on:click=ev_fn(leptos::ev::click, move |_| open.set(false))></div>
                    <div class="dropdown-menu examples-menu">
                        {move || tab.draft.with(|d| d.examples.clone()).into_iter().enumerate().map(|(i, e)| view! {
                            <div class="example-row">
                                <button class="menu-item" on:click=ev_fn(leptos::ev::click, move |_| show(i))>
                                    <span class=format!("status {}", status_class(e.status))>{e.status}</span>" "{e.name.clone()}
                                </button>
                                <button class="icon-btn" title="Delete example" disabled=rx(move || !s.can_edit()) on:click=ev_fn(leptos::ev::click, move |_| {
                                    tab.draft.update(|d| { if i < d.examples.len() { d.examples.remove(i); } });
                                    if tab.item_id.get_untracked().is_some() { s.save(tab, false) }
                                })>"×"</button>
                            </div>
                        }).collect_view()}
                    </div>
                </When>
            </div>
        </When>
    }
}

/// The request's Settings tab, as in Postman: ON/OFF switches; an unset one follows the app
/// settings ("Default: Settings"), a set one shows "Reset".
#[component]
fn RequestSettings(draft: RwSignal<RequestData>, readonly: bool) -> impl IntoView {
    let s = store();
    let app = move || s.settings.get();
    type Get = fn(&RequestData) -> Option<bool>;
    type Set = fn(&mut RequestData, Option<bool>);
    let row = move |label: &'static str, hint: &'static str, get: Get, set: Set, default_on: fn(&crate::store::Settings) -> bool| {
        let on = move || draft.with(get).unwrap_or_else(|| default_on(&app()));
        view! {
            <div class="set-row">
                <div class="set-text"><div class="set-label">{label}</div><div class="muted small">{hint}</div></div>
                <div class="set-ctl">
                    <button class="switch" class:on=on role="switch" aria-checked=rx(move || on().to_string()) disabled=readonly
                        on:click=ev_fn(leptos::ev::click, move |_| { let v = !on(); draft.update(|d| set(d, Some(v))) })>
                        <span class="knob"></span>
                    </button>
                    <span class="switch-label">{move || if on() { "ON" } else { "OFF" }}</span>
                    {move || if draft.with(get).is_none() {
                        view! { <button class="link small muted" on:click=ev_fn(leptos::ev::click, move |_| s.modal.set(Some(Modal::Settings)))>"Default: Settings"</button> }.into_any()
                    } else {
                        view! { <button class="link small" disabled=readonly on:click=ev_fn(leptos::ev::click, move |_| draft.update(|d| set(d, None)))>"Reset"</button> }.into_any()
                    }}
                </div>
            </div>
        }
    };
    view! {
        <div class="req-settings">
            {row("Enable SSL certificate verification", "Verify SSL certificates when sending a request. Verification failures will result in the request being aborted.",
                |d| d.settings.ssl_verify, |d, v| d.settings.ssl_verify = v, |a| !a.insecure)}
            {row("Automatically follow redirects", "Follow HTTP 3xx responses as redirects.",
                |d| d.settings.follow_redirects, |d, v| d.settings.follow_redirects = v, |_| true)}
            {row("Disable cookie jar", "Prevent cookies used in this request from being stored in the cookie jar. Existing cookies in the cookie jar will not be added as headers for this request.",
                |d| d.settings.no_cookie_jar.then_some(true), |d, v| d.settings.no_cookie_jar = v == Some(true), |_| false)}
            <div class="set-row">
                <div class="set-text"><div class="set-label">"Request timeout"</div><div class="muted small">"How long to wait for a response, in milliseconds. Leave empty to use the app setting."</div></div>
                <div class="set-ctl">
                    <input type="number" min="1000" step="1000" class="num" disabled=readonly
                        placeholder=rx(move || app().timeout_ms.to_string())
                        prop:value=rx(move || draft.with(|d| d.settings.timeout_ms.map(|t| t.to_string()).unwrap_or_default()))
                        on:change=ev_fn(leptos::ev::change, move |ev| { let v = event_target_value(&ev).trim().parse::<u64>().ok().map(|t| t.max(1000)); draft.update(|d| d.settings.timeout_ms = v) }) />
                </div>
            </div>
        </div>
    }
}

/// Postman's environment table: Variable, Type, Initial value (shared with the team) and
/// Current value (this device only; what requests use). Persist All / Reset All.
#[component]
fn EnvTable(vars: RwSignal<Vec<KV>>, env_id: String, readonly: bool) -> impl IntoView {
    let s = store();
    let env_id = StoredValue::new(env_id);
    let cur = Memo::new(move |_| s.current_values(&env_id.get_value()));
    let reveal = RwSignal::new(false);
    // rows: the shared variables, then names that only have a current value here
    let rows = Memo::new(move |_| {
        let v = vars.get();
        let c = cur.get();
        let mut out: Vec<(Option<usize>, String)> = v.iter().enumerate().map(|(i, k)| (Some(i), k.key.clone())).collect();
        for k in c.keys() {
            if !v.iter().any(|x| &x.key == k) {
                out.push((None, k.clone()));
            }
        }
        out
    });
    let set_cur = move |name: &str, val: Option<String>| {
        let mut c = cur.get_untracked();
        match val {
            Some(v) if !v.is_empty() => { c.insert(name.to_string(), v); }
            _ => { c.remove(name); }
        }
        s.set_current_values(&env_id.get_value(), &c);
    };
    let edit = move |i: Option<usize>, name: String, f: &dyn Fn(&mut KV)| {
        let mut v = vars.get_untracked();
        let i = match i {
            Some(i) if i < v.len() => i,
            _ => {
                v.push(KV::new(name, ""));
                v.len() - 1
            }
        };
        f(&mut v[i]);
        vars.set(v);
    };
    let rename = move |i: Option<usize>, old: String, new: String| {
        // the current value follows the variable
        let mut c = cur.get_untracked();
        if let Some(val) = c.remove(&old) {
            c.insert(new.clone(), val);
            s.set_current_values(&env_id.get_value(), &c);
        }
        if i.is_some() {
            edit(i, old, &|k| k.key = new.clone());
        } else if old.is_empty() && !new.trim().is_empty() {
            // the empty last row: a new variable
            edit(None, new.trim().to_string(), &|_| {});
        }
    };
    let persist_all = move |_| {
        let c = cur.get_untracked();
        let mut v = vars.get_untracked();
        for (k, val) in &c {
            match v.iter_mut().find(|x| &x.key == k) {
                Some(x) => x.value = val.clone(),
                None => v.push(KV::new(k.clone(), val.clone())),
            }
        }
        vars.set(v);
        s.set_current_values(&env_id.get_value(), &Default::default());
        s.toast("Current values copied to initial values: Save to share them with the team");
    };
    let reset_all = move |_| {
        s.set_current_values(&env_id.get_value(), &Default::default());
        s.toast("Current values reset to the initial values");
    };
    let input_type = move |secret: bool| if secret && !reveal.get() { "password" } else { "text" };
    view! {
        <div class="env-toolbar">
            <span class="muted small">"Initial values are shared with your team. Current values stay on this device: requests and scripts use them."</span>
            <span class="spacer"></span>
            <label class="small run-check"><input type="checkbox" prop:checked=rx(move || reveal.get()) on:change=ev_fn(leptos::ev::change, move |ev| reveal.set(event_target_checked(&ev))) />" Show secrets"</label>
            <button class="btn small" disabled=readonly title="Copy every current value into the initial value (shared after Save)" on:click=ev_fn(leptos::ev::click, persist_all)>"Persist All"</button>
            <button class="btn small" title="Clear the current values on this device" on:click=ev_fn(leptos::ev::click, reset_all)>"Reset All"</button>
        </div>
        <table class="kv env-table">
            <thead>
                <tr>
                    <th class="chk"></th>
                    <th>"Variable"</th>
                    <th class="type-col">"Type"</th>
                    <th>"Initial value"</th>
                    <th>"Current value"</th>
                    <th class="x"></th>
                </tr>
            </thead>
            <tbody>
                {each(move || 0..rows.with(|r| r.len()) + if readonly { 0 } else { 1 }, |i| *i, move |row| view! {
                    {
                        // (index in the shared list, name) of this row; None past the end
                        let at = move || rows.with(|r| r.get(row).cloned());
                        let is_new = move || at().is_none();
                        let local_only = move || matches!(at(), Some((None, _)));
                        let idx = move || at().and_then(|(i, _)| i);
                        let name = move || at().map(|(_, n)| n).unwrap_or_default();
                        let kv = move || idx().and_then(|i| vars.with(|v| v.get(i).cloned())).unwrap_or_default();
                        let secret = move || kv().secret;
                        view! {
                            <tr class:off=rx(move || !kv().enabled && !local_only() && !is_new()) class:new=is_new class:local-only=local_only>
                                <td class="chk"><When when=rx(move || idx().is_some())>
                                    <input type="checkbox" disabled=readonly prop:checked=rx(move || kv().enabled)
                                        on:change=ev_fn(leptos::ev::change, move |ev| { let c = event_target_checked(&ev); edit(idx(), String::new(), &|k| k.enabled = c) }) />
                                </When></td>
                                <td><input class="cell" placeholder="Add new variable" readonly=rx(move || readonly || local_only()) spellcheck="false" prop:value=name
                                    on:change=ev_fn(leptos::ev::change, move |ev| rename(idx(), name(), event_target_value(&ev))) /></td>
                                <td class="type-col">
                                    <select class="cell sel" disabled=rx(move || readonly || is_new()) prop:value=rx(move || if secret() { "secret" } else { "default" })
                                        on:change=ev_fn(leptos::ev::change, move |ev| { let sec = event_target_value(&ev) == "secret"; edit(idx(), name(), &|k| k.secret = sec) })>
                                        <option value="default">"default"</option>
                                        <option value="secret">"secret"</option>
                                    </select>
                                </td>
                                <td><input class="cell" type=rx(move || input_type(secret())) readonly=rx(move || readonly || is_new()) spellcheck="false" autocomplete="off"
                                    placeholder=rx(move || if local_only() { "(only on this device)" } else { "" })
                                    prop:value=rx(move || kv().value)
                                    on:change=ev_fn(leptos::ev::change, move |ev| { let v = event_target_value(&ev); edit(idx(), name(), &|k| k.value = v.clone()) }) /></td>
                                <td><input class="cell" type=rx(move || input_type(secret())) readonly=is_new spellcheck="false" autocomplete="off"
                                    placeholder=rx(move || if secret() && !reveal.get() { "••••••".to_string() } else { kv().value })
                                    prop:value=rx(move || { let n = name(); cur.with(|c| c.get(&n).cloned()).unwrap_or_default() })
                                    on:change=ev_fn(leptos::ev::change, move |ev| set_cur(&name(), Some(event_target_value(&ev)))) /></td>
                                <td class="x"><When when=rx(move || !is_new() && !readonly)>
                                    <button class="icon-btn del" title="Delete"
                                        on:click=ev_fn(leptos::ev::click, move |_| {
                                            set_cur(&name(), None);
                                            if let Some(i) = idx() { let mut v = vars.get_untracked(); if i < v.len() { v.remove(i); } vars.set(v) }
                                        })>"×"</button>
                                </When></td>
                            </tr>
                        }
                    }
                })}
            </tbody>
        </table>
        <p class="hint">"Use variables as {{name}} in URLs, headers, bodies and auth. pm.environment.set() in scripts and the Capture tab change current values."</p>
    }
}

/// The response time, with Postman's hover breakdown of where it went.
fn time_breakdown(total: u64, t: Option<Timings>) -> impl IntoView {
    let Some(t) = t else {
        return view! { <span class="meta" title="Time from sending the request to the whole response arriving">{fmt_ms(total)}</span> }.into_any();
    };
    let all = (t.dns_ms + total).max(1) as f64;
    let rows = [
        ("DNS Lookup", t.dns_ms, 0u64),
        ("Connect, TLS and server (TTFB)", t.wait_ms, t.dns_ms),
        ("Download", t.download_ms, t.dns_ms + t.wait_ms),
    ];
    // fixed to the window, so the response pane's edge doesn't cut it off
    let pos = RwSignal::new(None::<(f64, f64)>);
    let show = move |ev: leptos::ev::MouseEvent| {
        use wasm_bindgen::JsCast;
        if let Some(el) = ev.current_target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) {
            let r = el.get_bounding_client_rect();
            let w = window().inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(1e4);
            pos.set(Some(((r.right() - 340.0).clamp(8.0, (w - 348.0).max(8.0)), r.bottom() + 6.0)));
        }
    };
    view! {
        <span class="meta time-meta" on:mouseenter=ev_fn(leptos::ev::mouseenter, show) on:mouseleave=ev_fn(leptos::ev::mouseleave, move |_| pos.set(None))>
            {fmt_ms(t.dns_ms + total)}
            <div class="time-pop" style:display=rx(move || if pos.get().is_some() { "block" } else { "none" })
                style:left=rx(move || pos.get().map(|p| format!("{}px", p.0))) style:top=rx(move || pos.get().map(|p| format!("{}px", p.1)))>
                <div class="time-head"><span>"Response Time"</span><b>{fmt_ms(t.dns_ms + total)}</b></div>
                {rows.into_iter().map(|(label, ms, start)| view! {
                    <div class="time-row">
                        <span class="time-label">{label}</span>
                        <span class="time-track"><i style=format!("left:{:.1}%;width:{:.1}%", start as f64 / all * 100.0, (ms as f64 / all * 100.0).max(0.8))></i></span>
                        <span class="time-ms">{fmt_ms(ms)}</span>
                    </div>
                }).collect_view()}
                <div class="muted small time-note">"Connect and TLS happen only on a new connection; a reused one goes straight to waiting."</div>
            </div>
        </span>
    }.into_any()
}
