//! The GraphQL query editor, as in Postman: the schema is fetched from the request's URL
//! (an introspection query sent with the request's own headers, auth and variables) and
//! fields and arguments are suggested as you type. Ctrl+Space shows every suggestion.
use crate::store::*;
use crate::util::{ev_fn, rx, When};
use apiferry_core::graphql::{Schema, Suggestion, INTROSPECTION};
use apiferry_core::*;
use leptos::html::Textarea;
use leptos::prelude::*;
use leptos::task::spawn_local;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

thread_local! {
    /// Schemas fetched this session, by the request URL as written.
    static SCHEMAS: RefCell<HashMap<String, Arc<Schema>>> = RefCell::new(HashMap::new());
}

/// Send the introspection query like the request itself (its own scripts don't run).
async fn fetch(tab: Tab) -> Result<Arc<Schema>, String> {
    let mut draft = tab.draft.get_untracked();
    let key = draft.url.clone();
    draft.method = "POST".into();
    draft.body = Body::GraphQl { query: INTROSPECTION.into(), variables: String::new() };
    draft.pre_request_script.clear();
    draft.test_script.clear();
    draft.captures.clear();
    let x = Exec { item_id: tab.item_id.get_untracked(), name: "GraphQL schema".into(), draft, data: Default::default(), iteration: 0, iterations: 1, quiet: true };
    let r = match store().execute(x).await.response {
        Some(Ok(r)) => r,
        Some(Err(e)) => return Err(e),
        None => return Err("A script skipped the request".into()),
    };
    let v: serde_json::Value = serde_json::from_str(&r.body).map_err(|_| format!("The server answered {} {} without JSON", r.status, r.status_text))?;
    let schema = Arc::new(Schema::from_introspection(&v)?);
    SCHEMAS.with(|m| m.borrow_mut().insert(key, schema.clone()));
    Ok(schema)
}

/// The text before the caret (the caret is a UTF-16 offset).
fn before_caret(ta: &web_sys::HtmlTextAreaElement) -> (Vec<u16>, usize, String) {
    let units: Vec<u16> = ta.value().encode_utf16().collect();
    let pos = (ta.selection_start().ok().flatten().unwrap_or(0) as usize).min(units.len());
    let before = String::from_utf16_lossy(&units[..pos]);
    (units, pos, before)
}

#[component]
pub fn GqlQuery(tab: Tab, #[prop(into)] value: Signal<String>, on_change: Callback<String>, readonly: bool) -> impl IntoView {
    let schema = RwSignal::new(None::<Arc<Schema>>);
    let status = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let sugg = RwSignal::new(Vec::<Suggestion>::new());
    let sel = RwSignal::new(0usize);
    let word = StoredValue::new(0usize);
    let tried = StoredValue::new(String::new());
    let ta: NodeRef<Textarea> = NodeRef::new();

    // auto: on focus, once per URL (Postman fetches the schema by itself); else the Refresh link
    let load = move |auto: bool| {
        let url = tab.draft.with_untracked(|d| d.url.trim().to_string());
        if url.is_empty() || busy.get_untracked() {
            return;
        }
        if let (true, Some(c)) = (auto, SCHEMAS.with(|m| m.borrow().get(&url).cloned())) {
            status.set(format!("Schema: {} types", c.types.len()));
            return schema.set(Some(c));
        }
        if auto && tried.get_value() == url {
            return;
        }
        tried.set_value(url);
        busy.set(true);
        spawn_local(async move {
            match fetch(tab).await {
                Ok(c) => {
                    status.set(format!("Schema: {} types", c.types.len()));
                    schema.set(Some(c));
                }
                Err(e) => {
                    status.set(e);
                    schema.set(None);
                }
            }
            busy.set(false);
        });
    };
    let suggest = move |force: bool| {
        let (Some(c), Some(t)) = (schema.get_untracked(), ta.get_untracked()) else { return };
        let (_, _, before) = before_caret(&t);
        let (n, items) = c.complete(&before);
        let show = force || n > 0 || before.trim_end().ends_with('(');
        let exact = items.len() == 1 && n == items[0].label.chars().count();
        word.set_value(n);
        sel.set(0);
        sugg.set(if show && !exact { items } else { vec![] });
    };
    let accept = move |i: usize| {
        let (Some(t), Some(x)) = (ta.get_untracked(), sugg.with_untracked(|s| s.get(i).cloned())) else { return };
        let (units, pos, before) = before_caret(&t);
        let typed: usize = before.chars().rev().take(word.get_value()).map(char::len_utf16).sum();
        let mut out = units[..pos - typed].to_vec();
        out.extend(x.label.encode_utf16());
        let caret = out.len() as u32;
        out.extend_from_slice(&units[pos..]);
        let next = String::from_utf16_lossy(&out);
        t.set_value(&next);
        let _ = t.set_selection_range(caret, caret);
        sugg.set(vec![]);
        on_change.run(next);
    };
    let on_key = move |ev: leptos::ev::KeyboardEvent| {
        let n = sugg.with_untracked(Vec::len);
        let k = ev.key();
        if n > 0 && matches!(k.as_str(), "ArrowDown" | "ArrowUp" | "Enter" | "Tab" | "Escape") {
            ev.prevent_default();
            match k.as_str() {
                "ArrowDown" => sel.update(|s| *s = (*s + 1) % n),
                "ArrowUp" => sel.update(|s| *s = (*s + n - 1) % n),
                "Escape" => sugg.set(vec![]),
                _ => accept(sel.get_untracked()),
            }
        } else if k == " " && ev.ctrl_key() {
            ev.prevent_default();
            suggest(true);
        } else if !readonly {
            crate::editors::tab_indent(&ev, on_change);
        }
    };
    view! {
        <div class="sub-label gq-head">"QUERY"
            <span class="spacer"></span>
            <span class="muted small gq-status" title=rx(move || status.get())>{move || status.get()}</span>
            <button class="link" disabled=rx(move || busy.get()) on:click=ev_fn(leptos::ev::click, move |_| load(false))
                title="Fetch the schema with an introspection query to this URL">
                {move || if busy.get() { "Fetching…" } else { "Refresh schema" }}
            </button>
        </div>
        <div class="gq-query">
            <textarea class="code" node_ref=ta spellcheck="false" readonly=readonly
                placeholder="Write a query. Fields are suggested once the schema is fetched; Ctrl+Space shows them all."
                prop:value=rx(move || value.get())
                on:input=ev_fn(leptos::ev::input, move |ev| { on_change.run(event_target_value(&ev)); suggest(false) })
                on:keydown=ev_fn(leptos::ev::keydown, on_key)
                on:focus=ev_fn(leptos::ev::focus, move |_| load(true))
                on:blur=ev_fn(leptos::ev::blur, move |_| sugg.set(vec![]))></textarea>
            <When when=rx(move || sugg.with(|s| !s.is_empty()))>
                <ul class="gq-sugg">
                    {move || sugg.get().into_iter().enumerate().map(|(i, x)| view! {
                        <li class:sel=rx(move || sel.get() == i) on:mousedown=ev_fn(leptos::ev::mousedown, move |ev| { ev.prevent_default(); accept(i) })>
                            <span>{x.label}</span><span class="muted">{x.detail}</span>
                        </li>
                    }).collect_view()}
                </ul>
            </When>
        </div>
    }
}
