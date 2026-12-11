//! Left side: icon rail + Collections / Environments / History panels.
use crate::icons::icon;
use crate::store::*;
use crate::util::*;
use apiferry_core::*;
use leptos::prelude::*;
use std::collections::HashSet;

/// A right-click / "…" menu.
#[derive(Clone)]
pub struct Menu {
    pub x: f64,
    pub y: f64,
    pub entries: Vec<(&'static str, Callback<()>, bool)>,
}

pub fn menu_signal() -> RwSignal<Option<Menu>> {
    expect_context::<RwSignal<Option<Menu>>>()
}

fn open_menu(ev: &leptos::ev::MouseEvent, entries: Vec<(&'static str, Callback<()>, bool)>) {
    ev.prevent_default();
    ev.stop_propagation();
    // Keep the whole menu on screen (rows near the bottom / right edge).
    let (w, h) = web_sys::window()
        .map(|w| (w.inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(1e4), w.inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(1e4)))
        .unwrap_or((1e4, 1e4));
    let menu_h = entries.iter().map(|e| if e.0 == "-" { 9.0 } else { 30.0 }).sum::<f64>() + 12.0;
    let x = (ev.client_x() as f64).min(w - 210.0).max(4.0);
    let y = (ev.client_y() as f64).min(h - menu_h - 4.0).max(4.0);
    menu_signal().set(Some(Menu { x, y, entries }));
}

/// Is `id` (an item) somewhere below `ancestor`?
fn is_inside(id: &str, ancestor: &str) -> bool {
    let s = store();
    let mut cur = s.items.with_untracked(|v| v.iter().find(|i| i.id == id).and_then(|i| i.parent_id.clone()));
    let mut guard = 0;
    while let Some(p) = cur {
        if p == ancestor || guard > 256 {
            return true;
        }
        guard += 1;
        cur = s.items.with_untracked(|v| v.iter().find(|i| i.id == p).and_then(|i| i.parent_id.clone()));
    }
    false
}

fn cb(f: impl Fn() + Send + Sync + 'static) -> Callback<()> {
    Callback::new(move |_| f())
}

#[component]
pub fn ContextMenu() -> impl IntoView {
    let m = menu_signal();
    view! {
        <When when=rx(move || m.with(|m| m.is_some()))>
            <div class="menu-backdrop" on:click=ev_fn(leptos::ev::click, move |_| m.set(None)) on:contextmenu=ev_fn(leptos::ev::contextmenu, move |ev| { ev.prevent_default(); m.set(None) })></div>
            <div class="menu" style:left=rx(move || format!("{}px", m.with(|m| m.as_ref().map(|m| m.x).unwrap_or(0.0))))
                style:top=rx(move || format!("{}px", m.with(|m| m.as_ref().map(|m| m.y).unwrap_or(0.0))))>
                {move || m.get().map(|menu| menu.entries.into_iter().map(|(label, f, danger)| {
                    if label == "-" {
                        view! { <div class="menu-sep"></div> }.into_any()
                    } else {
                        view! { <button class="menu-item" class:danger=danger on:click=ev_fn(leptos::ev::click, move |_| { m.set(None); let _ = f.try_run(()); })>{label}</button> }.into_any()
                    }
                }).collect_view())}
            </div>
        </When>
    }
}

#[component]
pub fn Sidebar() -> impl IntoView {
    let s = store();
    let rail = move |p: Panel, ico: &'static str, label: &'static str| {
        view! {
            <button class="rail-btn" class:active=rx(move || s.panel.get() == p) on:click=ev_fn(leptos::ev::click, move |_| { if s.panel.get_untracked() != p { s.filter.set(String::new()) } s.panel.set(p) }) title=label>
                <span class="rail-ico">{icon(ico)}</span>
                <span class="rail-label">{label}</span>
            </button>
        }
    };
    let dragging = RwSignal::new(false);
    let moved = move |ev: leptos::ev::PointerEvent| {
        if dragging.get_untracked() {
            s.sidebar_w.set((ev.client_x() as f64 - 72.0).clamp(200.0, 600.0));
        }
    };
    let end = move |_| {
        if dragging.get_untracked() {
            dragging.set(false);
            crate::api::ls_set("af.sidebar", &s.sidebar_w.get_untracked().to_string());
        }
    };
    view! {
        <aside class="sidebar">
            <nav class="rail">
                {rail(Panel::Collections, "collection", "Collections")}
                {rail(Panel::Environments, "env", "Environments")}
                {rail(Panel::History, "history", "History")}
                {rail(Panel::Activity, "activity", "Activity")}
            </nav>
            <div class="panel" style:width=rx(move || format!("{}px", s.sidebar_w.get()))>
                <div class="panel-top">
                    <span class="ws-name" title="Workspace">{move || s.workspace().map(|w| w.name).unwrap_or_default()}</span>
                    <span class="spacer"></span>
                    <button class="btn small" disabled=rx(move || !s.can_edit()) on:click=ev_fn(leptos::ev::click, move |_| s.modal.set(Some(Modal::NewMenu)))>"New"</button>
                    <button class="btn small" disabled=rx(move || !s.can_edit()) on:click=ev_fn(leptos::ev::click, move |_| s.modal.set(Some(Modal::Import)))>"Import"</button>
                </div>
                {move || match s.panel.get() {
                    Panel::Collections => view! { <CollectionsPanel /> }.into_any(),
                    Panel::Environments => view! { <EnvironmentsPanel /> }.into_any(),
                    Panel::History => view! { <HistoryPanel /> }.into_any(),
                    Panel::Activity => view! { <crate::collab::ActivityPanel /> }.into_any(),
                }}
            </div>
            <div class="vsplit" class:active=rx(move || dragging.get()) on:pointerdown=ev_fn(leptos::ev::pointerdown, move |ev| { ev.prevent_default(); crate::request::capture(&ev); dragging.set(true) })
                on:pointermove=ev_fn(leptos::ev::pointermove, moved) on:pointerup=ev_fn(leptos::ev::pointerup, end) on:pointercancel=ev_fn(leptos::ev::pointercancel, end)></div>
        </aside>
    }
}

#[component]
fn PanelSearch(#[prop(into)] placeholder: String, on_add: Callback<()>) -> impl IntoView {
    let s = store();
    view! {
        <div class="panel-search">
            <button class="icon-btn add" title="Create new" disabled=rx(move || !s.can_edit()) on:click=ev_fn(leptos::ev::click, move |_| on_add.run(()))>"+"</button>
            <input class="search" placeholder=placeholder prop:value=rx(move || s.filter.get()) on:input=ev_fn(leptos::ev::input, move |ev| s.filter.set(event_target_value(&ev))) />
        </div>
    }
}

/// When filtering: the ids of matching requests plus all their ancestors.
fn visible_ids(s: Store, q: &str) -> Option<HashSet<String>> {
    let q = q.trim().to_lowercase();
    if q.is_empty() {
        return None;
    }
    s.items.with(|items| {
        let mut set = HashSet::new();
        for it in items {
            let hit = it.name.to_lowercase().contains(&q)
                || matches!(&it.data, ItemData::Request(r) if r.url.to_lowercase().contains(&q));
            if hit {
                set.insert(it.id.clone());
                set.insert(it.collection_id.clone());
                let mut cur = it.parent_id.clone();
                while let Some(p) = cur {
                    if !set.insert(p.clone()) {
                        break;
                    }
                    cur = items.iter().find(|i| i.id == p).and_then(|i| i.parent_id.clone());
                }
            }
        }
        // collections whose name matches show fully
        s.collections.with(|cs| {
            for c in cs.iter().filter(|c| c.name.to_lowercase().contains(&q)) {
                set.insert(c.id.clone());
                for it in items.iter().filter(|i| i.collection_id == c.id) {
                    set.insert(it.id.clone());
                }
            }
        });
        Some(set)
    })
}

#[component]
fn CollectionsPanel() -> impl IntoView {
    let s = store();
    let visible = Memo::new(move |_| visible_ids(s, &s.filter.get()));
    let drag = RwSignal::new(None::<String>);
    provide_context(DragCtx { drag, over: RwSignal::new(None), visible });
    view! {
        <PanelSearch placeholder="Search collections" on_add=Callback::new(move |_| s.create_collection("New Collection")) />
        <div class="tree">
            <When when=rx(move || s.collections.with(|c| c.is_empty()))>
                <div class="panel-empty">
                    <p>"Create a collection for your requests"</p>
                    <p class="muted small">"A collection lets you group related requests and share them with your team."</p>
                    <button class="btn" disabled=rx(move || !s.can_edit()) on:click=ev_fn(leptos::ev::click, move |_| s.create_collection("New Collection"))>"Create Collection"</button>
                    <button class="btn" disabled=rx(move || !s.can_edit()) on:click=ev_fn(leptos::ev::click, move |_| s.modal.set(Some(Modal::Import)))>"Import"</button>
                </div>
            </When>
            {each(move || {
                    let vis = visible.get();
                    s.collections.with(|cs| cs.iter().filter(|c| vis.as_ref().is_none_or(|v| v.contains(&c.id))).map(|c| c.id.clone()).collect::<Vec<_>>())
                }, |id| id.clone(), move |id| view! {
                <CollectionNode id=id />
            })}
        </div>
    }
}

#[derive(Clone, Copy)]
struct DragCtx {
    drag: RwSignal<Option<String>>,
    /// Drop indicator: (row id, "before" | "into" | "after").
    over: RwSignal<Option<(String, &'static str)>>,
    visible: Memo<Option<HashSet<String>>>,
}

#[component]
fn CollectionNode(id: String) -> impl IntoView {
    let s = store();
    let ctx = expect_context::<DragCtx>();
    let id_s = StoredValue::new(id.clone());
    let open = move || ctx.visible.with(|v| v.is_some()) || s.expanded.with(|e| id_s.with_value(|id| e.contains(id)));
    let name = move || id_s.with_value(|id| s.collection(id).map(|c| c.name).unwrap_or_default());
    let toggle = move |_| {
        let id = id_s.get_value();
        s.expanded.update(|e| {
            if !e.remove(&id) {
                e.insert(id);
            }
        })
    };
    let menu = move |ev: leptos::ev::MouseEvent| {
        let id = id_s.get_value();
        let edit = s.can_edit_col(&id);
        let mut entries = vec![("Edit", { let id = id.clone(); cb(move || s.open_collection_tab(&id)) }, false)];
        if edit {
            entries.extend([
                ("Add request", { let id = id.clone(); cb(move || s.add_item(&id, None, false)) }, false),
                ("Add folder", { let id = id.clone(); cb(move || s.add_item(&id, None, true)) }, false),
                ("-", cb(|| {}), false),
                ("Rename", { let id = id.clone(); cb(move || s.modal.set(Some(Modal::Rename { kind: "collection", id: id.clone(), name: s.collection(&id).map(|c| c.name).unwrap_or_default() }))) }, false),
                ("Duplicate", { let id = id.clone(); cb(move || s.duplicate_collection(&id)) }, false),
                ("Re-sync from API spec", { let id = id.clone(); cb(move || s.modal.set(Some(Modal::Resync { id: id.clone() }))) }, false),
            ]);
        }
        if !crate::api::is_local() {
            entries.push(("Publish API documentation", { let id = id.clone(); cb(move || s.modal.set(Some(Modal::Share { id: id.clone() }))) }, false));
            entries.push(("Monitor", { let id = id.clone(); cb(move || s.modal.set(Some(Modal::Monitor { id: id.clone() }))) }, false));
            entries.push(("Mock collection", { let id = id.clone(); cb(move || s.modal.set(Some(Modal::Mock { id: id.clone() }))) }, false));
        }
        entries.push(("Create a fork", { let id = id.clone(); cb(move || s.modal.set(Some(Modal::Fork { id: id.clone() }))) }, false));
        entries.push(("Run collection", { let id = id.clone(); cb(move || s.open_runner(&id, None)) }, false));
        entries.push(("Export", { let id = id.clone(); cb(move || s.export("collection", &id, &s.collection(&id).map(|c| c.name).unwrap_or_default())) }, false));
        if edit {
            entries.push(("-", cb(|| {}), false));
            entries.push(("Delete", { let id = id.clone(); cb(move || s.modal.set(Some(Modal::Confirm {
                title: "Delete collection?".into(),
                body: format!("\"{}\" and all its requests will be deleted for everyone in this workspace.", s.collection(&id).map(|c| c.name).unwrap_or_default()),
                action: ConfirmAction::DeleteCollection(id.clone()),
            }))) }, true));
        }
        open_menu(&ev, entries);
    };
    let drop_here = move |ev: leptos::ev::DragEvent| {
        ev.prevent_default();
        if let Some(d) = ctx.drag.get_untracked() {
            s.move_item(d, id_s.get_value(), None, None);
        }
        ctx.drag.set(None);
        ctx.over.set(None);
    };
    let col_over = move || ctx.over.with(|o| o.as_ref().is_some_and(|(i, _)| id_s.with_value(|me| i == me)));
    let key = id_s.with_value(|id| format!("c:{id}"));
    view! {
        <div class="node collection">
            <div class="row" class:selected=rx(move || s.selected.get().as_ref() == Some(&id_s.get_value()))
                on:click=ev_fn(leptos::ev::click, toggle) on:contextmenu=ev_fn(leptos::ev::contextmenu, menu)
                class:drop-into=col_over
                on:dragover=ev_fn(leptos::ev::dragover, move |ev| { ev.prevent_default(); if ctx.drag.with_untracked(|d| d.is_some()) { ctx.over.set(Some((id_s.get_value(), "into"))) } })
                on:dragleave=ev_fn(leptos::ev::dragleave, move |_| if col_over() { ctx.over.set(None) })
                on:drop=ev_fn(leptos::ev::drop, drop_here)>
                <span class="chev" class:open=open>"›"</span>
                <span class="name">{name}</span>
                <button class="icon-btn more" title="View more actions" on:click=ev_fn(leptos::ev::click, menu)>"⋯"</button>
            </div>
            <When when=rx(open)>
                <Children parent=key.clone() depth=1 collection=id_s.get_value() />
                <When when=rx(move || s.children.with(|c| c.get(&id_s.with_value(|id| format!("c:{id}"))).is_none_or(|v| v.is_empty())))>
                    <div class="row empty-hint" style="padding-left:28px">
                        <span class="muted small">"This collection is empty. "</span>
                        <button class="link small" disabled=rx(move || !s.can_edit_col(&id_s.get_value())) on:click=ev_fn(leptos::ev::click, move |_| s.add_item(&id_s.get_value(), None, false))>"Add a request"</button>
                    </div>
                </When>
            </When>
        </div>
    }
}

#[component]
fn Children(parent: String, depth: usize, collection: String) -> AnyView {
    let s = store();
    let ctx = expect_context::<DragCtx>();
    let parent = StoredValue::new(parent);
    let collection = StoredValue::new(collection);
    view! {
        {each(move || {
                let vis = ctx.visible.get();
                s.children.with(|c| parent.with_value(|p| c.get(p).cloned().unwrap_or_default()))
                    .into_iter().filter(|id| vis.as_ref().is_none_or(|v| v.contains(id))).collect::<Vec<_>>()
            }, |id| id.clone(), move |id| view! {
            <ItemNode id=id depth=depth collection=collection.get_value() />
        })}
    }
    .into_any()
}

#[component]
fn ItemNode(id: String, depth: usize, collection: String) -> AnyView {
    let s = store();
    let ctx = expect_context::<DragCtx>();
    let id_s = StoredValue::new(id);
    let col = StoredValue::new(collection);
    let item = Memo::new(move |_| id_s.with_value(|id| s.items.with(|is| is.iter().find(|i| &i.id == id).map(|i| (i.name.clone(), i.data.is_folder(), match &i.data { ItemData::Request(r) => r.method.clone(), _ => String::new() }, i.parent_id.clone())))));
    let is_folder = move || item.with(|i| i.as_ref().is_some_and(|i| i.1));
    let open = move || ctx.visible.with(|v| v.is_some()) || s.expanded.with(|e| id_s.with_value(|id| e.contains(id)));
    let pad = format!("padding-left:{}px", 8 + depth * 14);
    let click = move |_| {
        let id = id_s.get_value();
        if is_folder() {
            s.expanded.update(|e| {
                if !e.remove(&id) {
                    e.insert(id);
                }
            });
        } else {
            s.open_item(&id, true);
        }
    };
    let dbl = move |_| {
        if !is_folder() {
            s.open_item(&id_s.get_value(), false);
        }
    };
    let menu = move |ev: leptos::ev::MouseEvent| {
        let id = id_s.get_value();
        let name = item.with_untracked(|i| i.as_ref().map(|i| i.0.clone()).unwrap_or_default());
        let folder = is_folder();
        let mut entries = vec![];
        if folder {
            entries.push(("Edit", { let id = id.clone(); cb(move || s.open_folder_tab(&id)) }, false));
            entries.push(("Run folder", { let id = id.clone(); cb(move || s.open_runner(&col.get_value(), Some(id.clone()))) }, false));
        } else {
            entries.push(("Open in new tab", { let id = id.clone(); cb(move || s.open_item(&id, false)) }, false));
        }
        if s.can_edit_col(&col.get_value()) {
            if folder {
                entries.push(("Add request", { let id = id.clone(); cb(move || s.add_item(&col.get_value(), Some(id.clone()), false)) }, false));
                entries.push(("Add folder", { let id = id.clone(); cb(move || s.add_item(&col.get_value(), Some(id.clone()), true)) }, false));
                entries.push(("-", cb(|| {}), false));
            }
            entries.push(("Rename", { let id = id.clone(); let name = name.clone(); cb(move || s.modal.set(Some(Modal::Rename { kind: "item", id: id.clone(), name: name.clone() }))) }, false));
            entries.push(("Duplicate", { let id = id.clone(); cb(move || s.duplicate_item(&id)) }, false));
            entries.push(("-", cb(|| {}), false));
            entries.push(("Delete", { let id = id.clone(); cb(move || s.modal.set(Some(Modal::Confirm {
                title: if folder { "Delete folder?".into() } else { "Delete request?".into() },
                body: format!("\"{name}\"{} will be deleted for everyone in this workspace.", if folder { " and everything in it" } else { "" }),
                action: ConfirmAction::DeleteItem(id.clone()),
            }))) }, true));
        }
        if !entries.is_empty() {
            open_menu(&ev, entries);
        }
    };
    // Where in the row the pointer is: top → before, bottom → after, middle of a folder → into.
    let zone = move |ev: &leptos::ev::DragEvent| -> &'static str {
        use wasm_bindgen::JsCast;
        let Some(el) = ev.current_target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else { return "into" };
        let r = el.get_bounding_client_rect();
        let f = (ev.client_y() as f64 - r.top()) / r.height().max(1.0);
        if untrack(is_folder) {
            if f < 0.25 { "before" } else if f > 0.75 { "after" } else { "into" }
        } else if f < 0.5 { "before" } else { "after" }
    };
    let on_over = move |ev: leptos::ev::DragEvent| {
        ev.prevent_default();
        ev.stop_propagation();
        let Some(d) = ctx.drag.get_untracked() else { return };
        let me = id_s.get_value();
        let z = if d == me || is_inside(&me, &d) { "" } else { zone(&ev) };
        if ctx.over.with_untracked(|o| o.as_ref().map(|(i, zz)| (i.as_str(), *zz)) != Some((me.as_str(), z))) {
            ctx.over.set((!z.is_empty()).then_some((me, z)));
        }
    };
    let on_drop = move |ev: leptos::ev::DragEvent| {
        ev.prevent_default();
        ev.stop_propagation();
        let z = zone(&ev);
        ctx.over.set(None);
        let Some(d) = ctx.drag.get_untracked() else { return };
        ctx.drag.set(None);
        let me = id_s.get_value();
        if d == me || is_inside(&me, &d) {
            return; // a folder cannot go inside itself
        }
        let parent = item.with_untracked(|i| i.as_ref().and_then(|i| i.3.clone()));
        match z {
            "into" => s.move_item(d, col.get_value(), Some(me), None),
            "before" => s.move_item(d, col.get_value(), parent, Some(me)),
            _ => {
                let next = s.next_sibling(&me).filter(|n| *n != d);
                s.move_item(d, col.get_value(), parent, next)
            }
        }
    };
    let over_zone = move |z: &'static str| ctx.over.with(|o| o.as_ref().is_some_and(|(i, zz)| *zz == z && id_s.with_value(|me| i == me)));
    let open_tab = move || s.active_tab().and_then(|t| t.item_id.get()).as_ref() == Some(&id_s.get_value());
    view! {
        <div class="node">
            <div class="row" style=pad class:selected=open_tab
                draggable=rx(move || if s.can_edit() { "true" } else { "false" })
                on:dragstart=ev_fn(leptos::ev::dragstart, move |ev: leptos::ev::DragEvent| {
                    // Firefox only starts a drag that carries data.
                    if let Some(dt) = ev.data_transfer() {
                        let _ = dt.set_data("text/plain", &id_s.get_value());
                        dt.set_effect_allowed("move");
                    }
                    ctx.drag.set(Some(id_s.get_value()))
                })
                on:dragend=ev_fn(leptos::ev::dragend, move |_| { ctx.drag.set(None); ctx.over.set(None) })
                on:dragover=ev_fn(leptos::ev::dragover, on_over)
                class:drop-before=rx(move || over_zone("before"))
                class:drop-after=rx(move || over_zone("after"))
                class:drop-into=rx(move || over_zone("into"))
                on:drop=ev_fn(leptos::ev::drop, on_drop)
                on:click=ev_fn(leptos::ev::click, click) on:dblclick=ev_fn(leptos::ev::dblclick, dbl) on:contextmenu=ev_fn(leptos::ev::contextmenu, menu)>
                {move || if is_folder() {
                    view! { <span class="chev" class:open=open>"›"</span><span class="folder-ico">{icon("folder")}</span> }.into_any()
                } else {
                    let m = item.with(|i| i.as_ref().map(|i| i.2.clone()).unwrap_or_default());
                    view! { <span class=format!("mbadge {}", method_class(&m))>{method_short(&m)}</span> }.into_any()
                }}
                <span class="name">{move || item.with(|i| i.as_ref().map(|i| i.0.clone()).unwrap_or_default())}</span>
                <button class="icon-btn more" title="View more actions" on:click=ev_fn(leptos::ev::click, menu)>"⋯"</button>
            </div>
            <When when=rx(move || is_folder() && open())>
                <Children parent=id_s.get_value() depth=depth + 1 collection=col.get_value() />
            </When>
        </div>
    }
    .into_any()
}

#[component]
fn EnvironmentsPanel() -> impl IntoView {
    let s = store();
    view! {
        <PanelSearch placeholder="Search environments" on_add=Callback::new(move |_| s.create_env()) />
        <div class="tree">
            <div class="row globals-row" title="Variables for every request in this workspace, kept in this browser (pm.globals)" on:click=ev_fn(leptos::ev::click, move |_| s.modal.set(Some(Modal::Globals)))>
                <span class="check">{icon("globe")}</span>
                <span class="name">"Globals"</span>
            </div>
            <div class="row" class:selected=rx(move || s.active_env.get().is_none()) on:click=ev_fn(leptos::ev::click, move |_| s.set_env(None))>
                <span class="check">{move || if s.active_env.get().is_none() { "✓" } else { "" }}</span>
                <span class="name muted">"No environment"</span>
            </div>
            {each(move || {
                    let q = s.filter.get().to_lowercase();
                    s.envs.with(|es| es.iter().filter(|e| e.name.to_lowercase().contains(&q)).map(|e| (e.id.clone(), e.name.clone())).collect::<Vec<_>>())
                }, |e| e.clone(), move |e| view! {
                {
                    let (id, name) = e;
                    let id = StoredValue::new(id);
                    let name = StoredValue::new(name);
                    let menu = move |ev: leptos::ev::MouseEvent| {
                        let id = id.get_value();
                        let name = name.get_value();
                        let mut entries = vec![
                            ("Set active", { let id = id.clone(); cb(move || s.set_env(Some(id.clone()))) }, false),
                            ("Export", { let id = id.clone(); let name = name.clone(); cb(move || s.export("env", &id, &name)) }, false),
                        ];
                        if s.can_edit() {
                            entries.push(("Rename", { let id = id.clone(); let name = name.clone(); cb(move || s.modal.set(Some(Modal::Rename { kind: "env", id: id.clone(), name: name.clone() }))) }, false));
                            entries.push(("-", cb(|| {}), false));
                            entries.push(("Delete", { let id = id.clone(); cb(move || s.modal.set(Some(Modal::Confirm {
                                title: "Delete environment?".into(),
                                body: format!("\"{name}\" will be deleted for everyone in this workspace."),
                                action: ConfirmAction::DeleteEnv(id.clone()),
                            }))) }, true));
                        }
                        open_menu(&ev, entries);
                    };
                    view! {
                        <div class="row" class:selected=rx(move || s.active_env.get() == Some(id.get_value()))
                            on:click=ev_fn(leptos::ev::click, move |_| s.open_env_tab(&id.get_value())) on:contextmenu=ev_fn(leptos::ev::contextmenu, menu)>
                            <span class="check" title="Set active"
                                on:click=ev_fn(leptos::ev::click, move |ev| { ev.stop_propagation(); s.set_env(Some(id.get_value())) })>
                                {move || if s.active_env.get() == Some(id.get_value()) { "✓" } else { "○" }}
                            </span>
                            <span class="name">{name.get_value()}</span>
                            <button class="icon-btn more" on:click=ev_fn(leptos::ev::click, menu)>"⋯"</button>
                        </div>
                    }
                }
            })}
        </div>
    }
}

#[component]
fn HistoryPanel() -> impl IntoView {
    let s = store();
    let groups = Memo::new(move |_| {
        let q = s.filter.get().to_lowercase();
        let mut out: Vec<(String, Vec<(usize, HistoryEntry)>)> = vec![];
        s.history.with(|h| {
            for (i, e) in h.iter().enumerate() {
                if !q.is_empty() && !e.req.url.to_lowercase().contains(&q) && !e.name.to_lowercase().contains(&q) {
                    continue;
                }
                let day = day_label(e.at);
                match out.last_mut() {
                    Some((d, v)) if *d == day => v.push((i, e.clone())),
                    _ => out.push((day, vec![(i, e.clone())])),
                }
            }
        });
        out
    });
    view! {
        <div class="panel-search">
            <input class="search" placeholder="Search history" prop:value=rx(move || s.filter.get()) on:input=ev_fn(leptos::ev::input, move |ev| s.filter.set(event_target_value(&ev))) />
            <button class="icon-btn" title="Clear all" on:click=ev_fn(leptos::ev::click, move |_| { s.history.set(vec![]); crate::api::ls_del(&s.history_key()) })>{icon("trash")}</button>
        </div>
        <div class="tree">
            <When when=rx(move || s.history.with(|h| h.is_empty()))>
                <div class="panel-empty"><p class="muted">"Requests you send are saved here on this device."</p></div>
            </When>
            {move || groups.get().into_iter().map(|(day, entries)| view! {
                <div class="hist-day">{day}</div>
                {entries.into_iter().map(|(_, e)| {
                    let e2 = e.clone();
                    view! {
                        <div class="row hist" on:click=ev_fn(leptos::ev::click, move |_| s.open_history(e2.req.clone(), &e2.name))>
                            <span class=format!("mbadge {}", method_class(&e.req.method))>{method_short(&e.req.method)}</span>
                            <span class="name" title=e.req.url.clone()>{if e.req.url.is_empty() { e.name.clone() } else { e.req.url.clone() }}</span>
                            <span class="muted small">{time_label(e.at)}</span>
                        </div>
                    }
                }).collect_view()}
            }).collect_view()}
        </div>
    }
}
