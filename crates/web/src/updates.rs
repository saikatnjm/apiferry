//! Team updates: one light feed per workspace. Changed an API? Say so here (a request can be
//! attached with "Notify team") and everyone in the workspace gets a badge, a toast and, if
//! they like, a sound and a system notification; a click on the request opens it.
//! Off until the server's admin switches it on in Settings.
use crate::icons::icon;
use crate::store::*;
use crate::util::*;
use leptos::prelude::*;

/// "POST Login" → ("POST", "Login"); anything else is shown whole.
fn split_label(label: &str) -> (Option<&str>, &str) {
    match label.split_once(' ') {
        Some((m, rest)) if METHODS.contains(&m) => (Some(m), rest),
        _ => (None, label),
    }
}

#[component]
pub fn UpdatesDock() -> impl IntoView {
    let s = store();
    let text = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let list = NodeRef::<leptos::html::Div>::new();
    let input = NodeRef::<leptos::html::Textarea>::new();
    let me_id = StoredValue::new(s.my_id());

    // A new post (not "Show earlier") scrolls into view.
    let newest = Memo::new(move |_| s.notices.with(|n| n.last().map(|n| n.id)));
    Effect::new(move |_| {
        newest.track();
        if let Some(el) = list.get() {
            request_animation_frame(move || el.set_scroll_top(el.scroll_height()));
        }
    });
    // Opened with "Notify team": the cursor is ready in the message box.
    Effect::new(move |_| {
        s.compose_item.track();
        if let Some(i) = input.get() {
            let _ = i.focus();
        }
    });

    let attached = move || s.compose_item.get().and_then(|id| s.item(&id));
    // the request in the open tab, offered as "attach" when nothing is attached yet
    let open_request = move || {
        if s.compose_item.with(|c| c.is_some()) {
            return None;
        }
        s.active_tab().and_then(|t| t.item_id.get()).and_then(|id| s.item(&id))
    };
    let send = move || {
        let body = text.get_untracked();
        let item = s.compose_item.get_untracked();
        if busy.get_untracked() || (body.trim().is_empty() && item.is_none()) {
            return;
        }
        busy.set(true);
        s.post_notice(body, item, move |ok| {
            busy.set(false);
            if ok {
                text.set(String::new());
                s.compose_item.set(None);
            }
        });
    };
    // other workspaces with unread updates: one click away
    let elsewhere = move || {
        let cur = s.workspace_id.get();
        let unread = s.unread.get();
        s.me.with(|m| {
            m.as_ref()
                .map(|m| {
                    m.workspaces
                        .iter()
                        .filter(|w| Some(&w.id) != cur.as_ref())
                        .filter_map(|w| unread.get(&w.id).filter(|n| **n > 0).map(|n| (w.id.clone(), w.name.clone(), *n)))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
    };

    view! {
        <aside class="dock">
            <div class="dock-head">
                <b>"Team updates"</b>
                <span class="muted small dock-ws">{move || s.workspace().map(|w| w.name).unwrap_or_default()}</span>
                <span class="spacer"></span>
                <button class="icon-btn" title="Close" on:click=ev_fn(leptos::ev::click, move |_| s.close_dock())>"×"</button>
            </div>
            {move || {
                let e = elsewhere();
                (!e.is_empty()).then(|| view! {
                    <div class="dock-else">
                        <span class="muted small">"Unread in:"</span>
                        {e.into_iter().map(|(id, name, n)| view! {
                            <button class="link small" on:click=ev_fn(leptos::ev::click, move |_| s.switch_workspace(id.clone()))>{name}<span class="badge">{n}</span></button>
                        }).collect_view()}
                    </div>
                })
            }}
            <div class="dock-list" node_ref=list>
                <When when=rx(move || s.notices_more.get())>
                    <button class="link small dock-more" on:click=ev_fn(leptos::ev::click, move |_| s.load_earlier())>"Show earlier"</button>
                </When>
                <When when=rx(move || s.notices.with(|n| n.is_empty()))>
                    <p class="muted small dock-empty">
                        {move || if s.workspace().is_some_and(|w| w.personal()) {
                            "This is a personal workspace: only you see what is posted here. Team workspaces have a feed everyone in them sees."
                        } else {
                            "Nothing yet. Changed an API? Tell the team here, or press Notify team on a request so they can open it with one click."
                        }}
                    </p>
                </When>
                {each(move || s.notices.get(), |n| n.id, move |n| view! {
                    {
                        let id = n.id;
                        let mine = n.user_id == me_id.get_value();
                        let can_delete = mine || s.workspace_untracked().is_some_and(|w| w.role.can_manage());
                        let at = n.at as f64 * 1000.0;
                        let item_id = n.item_id.clone();
                        let (method, name) = split_label(&n.item_label);
                        let chip = (!n.item_label.is_empty()).then(|| view! {
                            <button class="n-chip" title="Open this request" on:click=ev_fn(leptos::ev::click, move |_| {
                                match item_id.as_ref().filter(|i| s.item(i).is_some()) {
                                    Some(i) => s.open_item(i, false),
                                    None => s.toast("That request is no longer in this workspace."),
                                }
                            })>
                                {method.map(|m| view! { <span class=format!("tmethod {}", method_class(m))>{method_short(m)}</span> })}
                                <span class="n-chip-name">{name.to_string()}</span>
                            </button>
                        });
                        view! {
                            <div class="notice" class:mine=mine>
                                <div class="n-head">
                                    <span class="n-avatar">{n.user_name.chars().next().unwrap_or('?').to_uppercase().to_string()}</span>
                                    <b class="n-name">{n.user_name.clone()}</b>
                                    <span class="muted small">{format!("{} {}", day_label(at), time_label(at))}</span>
                                    <span class="spacer"></span>
                                    {can_delete.then(|| view! { <button class="icon-btn n-del" title="Delete this post" on:click=ev_fn(leptos::ev::click, move |_| s.delete_notice(id))>"×"</button> })}
                                </div>
                                {chip}
                                {if n.body.is_empty() {
                                    view! { <div class="n-body muted">"updated this request"</div> }.into_any()
                                } else {
                                    view! { <div class="n-body">{n.body.clone()}</div> }.into_any()
                                }}
                            </div>
                        }
                    }
                })}
            </div>
            <form class="dock-compose" on:submit=ev_fn(leptos::ev::submit, move |ev| { ev.prevent_default(); send() })>
                {move || attached().map(|it| {
                    let label = match &it.data {
                        apiferry_core::ItemData::Request(r) => view! { <span class=format!("tmethod {}", method_class(&r.method))>{method_short(&r.method)}</span> }.into_any(),
                        apiferry_core::ItemData::Folder(_) => view! { <span class="tmethod ticon">{icon("folder")}</span> }.into_any(),
                    };
                    view! {
                        <div class="n-chip attached" title="Teammates open this request with one click">
                            {label}<span class="n-chip-name">{it.name.clone()}</span>
                            <button type="button" class="icon-btn" title="Don't attach" on:click=ev_fn(leptos::ev::click, move |_| s.compose_item.set(None))>"×"</button>
                        </div>
                    }
                })}
                {move || open_request().map(|it| {
                    let id = it.id.clone();
                    view! { <button type="button" class="link small" on:click=ev_fn(leptos::ev::click, move |_| s.compose_item.set(Some(id.clone())))>{format!("+ Attach \"{}\"", it.name)}</button> }
                })}
                <textarea node_ref=input rows="3" maxlength="4000" placeholder="What changed? Enter sends, Shift+Enter makes a new line."
                    prop:value=rx(move || text.get())
                    on:input=ev_fn(leptos::ev::input, move |ev| text.set(event_target_value(&ev)))
                    on:keydown=ev_fn(leptos::ev::keydown, move |ev| if ev.key() == "Enter" && !ev.shift_key() && !ev.is_composing() { ev.prevent_default(); send() })></textarea>
                <div class="inline">
                    <span class="muted small">{move || s.workspace().map(|w| if w.personal() { "Only you see this".to_string() } else { "Everyone in this workspace is notified".to_string() }).unwrap_or_default()}</span>
                    <span class="spacer"></span>
                    <button class="btn primary small" type="submit" disabled=rx(move || busy.get() || (text.with(|t| t.trim().is_empty()) && s.compose_item.with(|c| c.is_none())))>
                        {move || if busy.get() { "Posting…" } else { "Post" }}
                    </button>
                </div>
            </form>
        </aside>
    }
}
