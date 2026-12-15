//! Small helpers: formatting, method colours, JSON highlighting.

pub const METHODS: [&str; 7] = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];

pub fn method_class(m: &str) -> &'static str {
    match m.to_uppercase().as_str() {
        "GET" => "m-get",
        "POST" => "m-post",
        "PUT" => "m-put",
        "PATCH" => "m-patch",
        "DELETE" => "m-delete",
        "HEAD" => "m-head",
        "OPTIONS" => "m-options",
        _ => "m-other",
    }
}

/// The short label shown in the sidebar (Postman shows DEL / OPTIONS as OPT).
pub fn method_short(m: &str) -> String {
    match m.to_uppercase().as_str() {
        "DELETE" => "DEL".into(),
        "OPTIONS" => "OPT".into(),
        other => other.chars().take(6).collect(),
    }
}

pub fn fmt_size(b: u64) -> String {
    if b < 1024 {
        format!("{b} B")
    } else if b < 1024 * 1024 {
        format!("{:.2} KB", b as f64 / 1024.0)
    } else {
        format!("{:.2} MB", b as f64 / 1024.0 / 1024.0)
    }
}

pub fn fmt_ms(ms: u64) -> String {
    if ms < 1000 {
        format!("{ms} ms")
    } else {
        format!("{:.2} s", ms as f64 / 1000.0)
    }
}

pub fn status_class(code: u16) -> &'static str {
    match code {
        200..=299 => "ok",
        300..=399 => "redirect",
        _ => "bad",
    }
}

pub fn escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 16);
    for c in s.chars() {
        match c {
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '&' => o.push_str("&amp;"),
            '"' => o.push_str("&quot;"),
            c => o.push(c),
        }
    }
    o
}

/// Pretty-print JSON (keeps key order). None when the text isn't JSON.
pub fn pretty_json(text: &str) -> Option<String> {
    let t = text.trim_start();
    if !(t.starts_with('{') || t.starts_with('[')) {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    serde_json::to_string_pretty(&v).ok()
}

/// Syntax-highlight already-pretty JSON into HTML spans (escaped).
#[cfg(test)]
pub fn highlight_json(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = String::with_capacity(src.len() * 2);
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'"' {
            let start = i;
            i += 1;
            while i < b.len() {
                if b[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if b[i] == b'"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            let i2 = i.min(b.len());
            let tok = &src[start..i2];
            // a key is followed by ':'
            let mut j = i2;
            while j < b.len() && (b[j] == b' ') {
                j += 1;
            }
            let cls = if j < b.len() && b[j] == b':' { "jk" } else { "js" };
            out.push_str(&format!("<span class=\"{cls}\">{}</span>", escape(tok)));
            i = i2;
        } else if c == b'-' || c.is_ascii_digit() {
            let start = i;
            while i < b.len() && (b[i].is_ascii_digit() || matches!(b[i], b'-' | b'+' | b'.' | b'e' | b'E')) {
                i += 1;
            }
            out.push_str(&format!("<span class=\"jn\">{}</span>", &src[start..i]));
        } else if src[i..].starts_with("true") || src[i..].starts_with("false") {
            let n = if src[i..].starts_with("true") { 4 } else { 5 };
            out.push_str(&format!("<span class=\"jb\">{}</span>", &src[i..i + n]));
            i += n;
        } else if src[i..].starts_with("null") {
            out.push_str("<span class=\"jl\">null</span>");
            i += 4;
        } else {
            // copy one whole UTF-8 character
            let ch = src[i..].chars().next().unwrap_or(' ');
            match ch {
                '<' => out.push_str("&lt;"),
                '>' => out.push_str("&gt;"),
                '&' => out.push_str("&amp;"),
                c => out.push(c),
            }
            i += ch.len_utf8();
        }
    }
    out
}

pub fn line_numbers(text: &str) -> String {
    let n = text.lines().count().max(1);
    let mut s = String::with_capacity(n * 4);
    for i in 1..=n {
        s.push_str(&i.to_string());
        s.push('\n');
    }
    s
}

pub fn day_label(ms: f64) -> String {
    let d = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(ms));
    let now = js_sys::Date::new_0();
    let same = |a: &js_sys::Date, b: &js_sys::Date| a.get_full_year() == b.get_full_year() && a.get_month() == b.get_month() && a.get_date() == b.get_date();
    if same(&d, &now) {
        return "Today".into();
    }
    let y = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(js_sys::Date::now() - 86_400_000.0));
    if same(&d, &y) {
        return "Yesterday".into();
    }
    const M: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    format!("{} {}", M[d.get_month() as usize % 12], d.get_date())
}

/// "14:03:27" for the Console.
pub fn clock(ms: f64) -> String {
    let d = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(ms));
    format!("{:02}:{:02}:{:02}", d.get_hours(), d.get_minutes(), d.get_seconds())
}

pub fn time_label(ms: f64) -> String {
    let d = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(ms));
    format!("{:02}:{:02}", d.get_hours(), d.get_minutes())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hl() {
        let p = pretty_json(r#"{"a":"<b>","n":-1.5,"t":true,"z":null,"u":"ঢাকা"}"#).unwrap();
        let h = highlight_json(&p);
        assert!(h.contains("<span class=\"jk\">\"a\"</span>"));
        assert!(h.contains("&lt;b&gt;"));
        assert!(h.contains("ঢাকা"));
    }
}

/// "5 min ago" for a unix time in seconds.
pub fn ago(secs: i64) -> String {
    let d = (crate::api::now_ms() / 1000.0) as i64 - secs;
    match d {
        i64::MIN..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", d / 60),
        3600..=86399 => format!("{} h ago", d / 3600),
        _ => format!("{} days ago", d / 86400),
    }
}

/// Pretty JSON as highlighted HTML plus the plain text, laid out exactly like
/// `serde_json::to_string_pretty`. Every scalar value carries `data-p` = its path
/// (`data.items[0].id`), so a click can turn it into a variable.
pub fn render_json(v: &serde_json::Value) -> (String, String) {
    use serde_json::Value;
    fn attr(p: &str) -> String {
        escape(p)
    }
    fn go(v: &Value, path: &str, indent: usize, html: &mut String, text: &mut String) {
        let pad = |n: usize| "  ".repeat(n);
        match v {
            Value::Object(m) if m.is_empty() => {
                html.push_str("{}");
                text.push_str("{}");
            }
            Value::Array(a) if a.is_empty() => {
                html.push_str("[]");
                text.push_str("[]");
            }
            Value::Object(m) => {
                html.push_str("{\n");
                text.push_str("{\n");
                let n = m.len();
                for (i, (k, val)) in m.iter().enumerate() {
                    let ks = serde_json::to_string(k).unwrap_or_default();
                    let p = apiferry_core::capture::push_key(path, k);
                    html.push_str(&pad(indent + 1));
                    html.push_str(&format!("<span class=\"jk\">{}</span>: ", escape(&ks)));
                    text.push_str(&pad(indent + 1));
                    text.push_str(&ks);
                    text.push_str(": ");
                    go(val, &p, indent + 1, html, text);
                    if i + 1 < n {
                        html.push(',');
                        text.push(',');
                    }
                    html.push('\n');
                    text.push('\n');
                }
                html.push_str(&pad(indent));
                html.push('}');
                text.push_str(&pad(indent));
                text.push('}');
            }
            Value::Array(a) => {
                html.push_str("[\n");
                text.push_str("[\n");
                let n = a.len();
                for (i, val) in a.iter().enumerate() {
                    let p = format!("{path}[{i}]");
                    html.push_str(&pad(indent + 1));
                    text.push_str(&pad(indent + 1));
                    go(val, &p, indent + 1, html, text);
                    if i + 1 < n {
                        html.push(',');
                        text.push(',');
                    }
                    html.push('\n');
                    text.push('\n');
                }
                html.push_str(&pad(indent));
                html.push(']');
                text.push_str(&pad(indent));
                text.push(']');
            }
            scalar => {
                let s = serde_json::to_string(scalar).unwrap_or_default();
                let cls = match scalar {
                    Value::String(_) => "js",
                    Value::Number(_) => "jn",
                    Value::Bool(_) => "jb",
                    _ => "jl",
                };
                html.push_str(&format!("<span class=\"{cls} jv\" data-p=\"{}\">{}</span>", attr(path), escape(&s)));
                text.push_str(&s);
            }
        }
    }
    let (mut html, mut text) = (String::new(), String::new());
    go(v, "", 0, &mut html, &mut text);
    (html, text)
}

/// A time as the user's own date and clock (seconds since 1970).
pub fn when(secs: i64) -> String {
    js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(secs as f64 * 1000.0)).to_locale_string("default", &wasm_bindgen::JsValue::UNDEFINED).into()
}

/// Every `on:event` handler goes through here. Boxing them into one shared type means the UI
/// library's event plumbing is compiled once per event kind instead of once per handler: about
/// 400 handlers, so a much smaller download. Same behaviour.
pub fn ev_fn<E: leptos::tachys::html::event::EventDescriptor>(
    _event: E,
    f: impl FnMut(E::EventType) + 'static,
) -> Box<dyn FnMut(E::EventType)> {
    Box::new(f)
}

/// The same idea for reactive attributes (`class:x=rx(move || ..)`, `prop:value`, `disabled`,
/// `<When when>`): one boxed closure type per value type, so the update code is shared.
pub fn rx<T: 'static>(f: impl Fn() -> T + Send + Sync + 'static) -> Box<dyn Fn() -> T + Send + Sync> {
    Box::new(f)
}

/// Stable sort that shares one copy of the standard sort across the app: it sorts a list of
/// positions through a `dyn` comparator, then moves the items into place. Calling `sort_by`
/// directly compiles the whole sort again for every call site (about 5 KB each).
pub fn sort_with<T>(v: &mut Vec<T>, cmp: impl Fn(&T, &T) -> std::cmp::Ordering) {
    let order = sorted_positions(v.len(), &mut |a, b| cmp(&v[a], &v[b]));
    let mut old: Vec<Option<T>> = std::mem::take(v).into_iter().map(Some).collect();
    v.extend(order.into_iter().filter_map(|i| old[i].take()));
}

#[inline(never)]
fn sorted_positions(n: usize, cmp: &mut dyn FnMut(usize, usize) -> std::cmp::Ordering) -> Vec<usize> {
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|a, b| cmp(*a, *b));
    order
}

/// Leptos's `<Show>`, with its parts type-erased: the condition is a boxed closure (see `rx`) and
/// the children are `ChildrenFn`. `<Show>` is generic over both, so it was compiled again for
/// each of its ~90 uses; this is compiled once. Same behaviour: the condition is memoised, and
/// the children are only built while it is true.
#[leptos::component]
pub fn When(
    children: leptos::children::ChildrenFn,
    when: Box<dyn Fn() -> bool + Send + Sync>,
    #[prop(optional, into)] fallback: leptos::prelude::ViewFn,
) -> impl leptos::IntoView {
    use leptos::prelude::Get;
    let memo = leptos::prelude::ArcMemo::new(move |_| when());
    move || if memo.get() { leptos::either::Either::Left(children()) } else { leptos::either::Either::Right(fallback.run()) }
}

/// One row of a keyed list: its key (hashed) and a builder for its view.
pub struct Row {
    key: u64,
    build: Box<dyn FnOnce() -> leptos::prelude::AnyView + Send>,
}

/// Leptos's `<For>` as a function: `{each(move || items, |item| key, move |item| view! {..})}`.
/// `<For>` is generic over the item, key and view types, so its keyed-diff code was compiled again
/// for every list (~8 KB each). Here each item becomes a `Row` and a single `<For>` over rows does
/// the work. Same keyed updates: a row's view is only built when its key is new.
pub fn each<T, I, K, V>(
    items: impl Fn() -> I + Send + Sync + 'static,
    key: impl Fn(&T) -> K + Send + Sync + 'static,
    view: impl Fn(T) -> V + Send + Clone + 'static,
) -> leptos::prelude::AnyView
where
    I: IntoIterator<Item = T>,
    T: Send + 'static,
    K: std::hash::Hash,
    V: leptos::IntoView + 'static,
{
    use leptos::prelude::IntoAny;
    use std::hash::Hasher;
    keyed(Box::new(move || {
        items()
            .into_iter()
            .map(|t| {
                let mut h = std::hash::DefaultHasher::new();
                key(&t).hash(&mut h);
                let view = view.clone();
                Row { key: h.finish(), build: Box::new(move || view(t).into_any()) }
            })
            .collect()
    }))
}

fn keyed(rows: Box<dyn Fn() -> Vec<Row> + Send>) -> leptos::prelude::AnyView {
    use leptos::prelude::*;
    view! { <For each=move || rows() key=|r: &Row| r.key children=|r: Row| (r.build)() /> }.into_any()
}

/// "now", "2 min", "3 h", "4 d" for an age in seconds.
pub fn age_short(s: i64) -> String {
    match s {
        i64::MIN..=59 => "now".into(),
        60..=3599 => format!("{} min", s / 60),
        3600..=86399 => format!("{} h", s / 3600),
        _ => format!("{} d", s / 86400),
    }
}

/// "Claude Code 2.1" from a `{name, version}` client.
pub fn tool_label(c: &serde_json::Value) -> String {
    let n = c["name"].as_str().unwrap_or("AI tool");
    match c["version"].as_str() { Some(v) if !v.is_empty() => format!("{n} {v}"), _ => n.to_string() }
}

/// One (tool label, token name, seen_ago) per (token, tool) pair, tokens in order.
pub fn ai_pairs(tokens: &[serde_json::Value]) -> Vec<(String, String, i64)> {
    tokens.iter().flat_map(|t| {
        let tn = t["name"].as_str().unwrap_or("").to_string();
        t["clients"].as_array().into_iter().flatten().map(move |c| (tool_label(c), tn.clone(), c["seen_ago"].as_i64().unwrap_or(i64::MAX))).collect::<Vec<_>>()
    }).collect()
}
