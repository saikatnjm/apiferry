//! Text snippets: code, a log or a response body shared with the team, coloured by language.
//! Its own module with its own API (`/snippets`), so it can get its own place in the app later;
//! Chat shares one as a `snippet` card and shows its first lines (see `ui/snippet.rs`).
use crate::net::Method;
use crate::state::{Modal, State};
use crate::team::Load;
use crate::widgets::lex::Lang;
use apiferry_core::{ChatCard, Snippet};
use serde_json::json;
use std::collections::HashMap;

/// Largest snippet (the server says the same).
pub const MAX: usize = 256 * 1024;

/// Lines shown in a chat card before "Show all".
pub const PREVIEW_LINES: usize = 8;

/// Languages to pick from: (code, name). "auto" is resolved when the snippet is created.
pub const LANGS: &[(&str, &str)] = &[
    ("auto", "Auto detect"),
    ("json", "JSON"),
    ("javascript", "JavaScript"),
    ("typescript", "TypeScript"),
    ("xml", "XML"),
    ("html", "HTML"),
    ("graphql", "GraphQL"),
    ("shell", "Shell"),
    ("sql", "SQL"),
    ("python", "Python"),
    ("yaml", "YAML"),
    ("rust", "Rust"),
    ("go", "Go"),
    ("java", "Java"),
    ("text", "Plain text"),
];

/// A language's name ("JSON"); unknown codes as they are.
pub fn label(code: &str) -> &str {
    LANGS.iter().find(|(c, _)| *c == code).map(|(_, n)| *n).unwrap_or(code)
}

/// The editor's colours for a language (those it has no colours for show plain).
pub fn lang(code: &str) -> Lang {
    match code {
        "json" => Lang::Json,
        "javascript" | "typescript" => Lang::Js,
        "xml" => Lang::Xml,
        "html" => Lang::Html,
        "graphql" => Lang::GraphQl,
        _ => Lang::Text,
    }
}

/// A guess at the language from the text (the "Auto detect" choice).
pub fn detect(body: &str) -> &'static str {
    let t = body.trim_start();
    let low: String = t.chars().take(200).collect::<String>().to_lowercase();
    let first = low.lines().next().unwrap_or("");
    if (t.starts_with('{') || t.starts_with('[')) && serde_json::from_str::<serde_json::Value>(body).is_ok() {
        "json"
    } else if low.starts_with("<!doctype html") || low.starts_with("<html") {
        "html"
    } else if t.starts_with('<') {
        "xml"
    } else if t.starts_with("#!")
        || ["curl ", "$ ", "sudo ", "export ", "cd ", "npm ", "cargo "]
            .iter()
            .any(|p| low.starts_with(p))
    {
        "shell"
    } else if ["select ", "insert ", "update ", "delete ", "create ", "alter ", "with "]
        .iter()
        .any(|p| low.starts_with(p))
    {
        "sql"
    } else if ["query ", "query{", "mutation ", "fragment ", "subscription "]
        .iter()
        .any(|p| low.starts_with(p))
    {
        "graphql"
    } else if ["def ", "import ", "from ", "class "].iter().any(|p| first.starts_with(p)) && low.contains(':') && !low.contains(';') {
        "python"
    } else if ["fn ", "use ", "pub ", "impl ", "struct "].iter().any(|p| first.starts_with(p)) {
        "rust"
    } else if ["function ", "const ", "let ", "var ", "export ", "async "]
        .iter()
        .any(|p| first.starts_with(p))
        || low.contains("=>")
    {
        "javascript"
    } else if first.starts_with("---")
        || (first.contains(": ")
            && !first.contains('{')
            && !first.contains(';')
            && low
                .lines()
                .all(|l| l.is_empty() || l.contains(':') || l.starts_with(' ') || l.starts_with('-')))
    {
        "yaml"
    } else {
        "text"
    }
}

/// The snippet being written in the dialog.
#[derive(Default)]
pub struct Draft {
    /// The chat channel it goes to, and its name for the dialog ("# general", "Diureza").
    pub channel: String,
    pub to: String,
    pub title: String,
    /// A code from `LANGS`.
    pub lang: String,
    pub body: String,
    pub message: String,
    /// Waiting for the server.
    pub busy: bool,
}

#[derive(Default)]
pub struct Snippets {
    pub draft: Option<Box<Draft>>,
    /// Snippets fetched to show, by id.
    pub cache: HashMap<String, Load<Snippet>>,
}

/// Open "Create snippet" for a chat channel, with text to start from.
pub fn start(st: &mut State, channel: String, to: String, body: String) {
    st.extras.snippets.draft = Some(Box::new(Draft {
        channel,
        to,
        lang: "auto".into(),
        body,
        ..Default::default()
    }));
    st.modal = Some(Modal::NewSnippet);
}

/// Create the snippet, then share it in its chat channel with the message (the dialog closes
/// when that's done; on an error it stays open with the text).
pub fn create(st: &mut State) {
    let Some(d) = st.extras.snippets.draft.as_deref_mut() else { return };
    if d.busy || d.body.trim().is_empty() || d.body.len() > MAX {
        return;
    }
    d.busy = true;
    let lang = if d.lang == "auto" { detect(&d.body) } else { d.lang.as_str() };
    let b = json!({ "channel_id": d.channel, "title": d.title.trim(), "lang": lang, "body": d.body });
    let (ch, message) = (d.channel.clone(), d.message.trim().to_string());
    st.net
        .call::<serde_json::Value>(Method::Post, "/snippets", Some(b), move |st, res| {
            let s: Snippet = match res {
                Ok(v) => apiferry_core::de::from_value(v).unwrap_or_default(),
                Err(e) => {
                    if let Some(d) = st.extras.snippets.draft.as_deref_mut() {
                        d.busy = false;
                    }
                    return st.error(e.msg);
                }
            };
            let card = ChatCard {
                kind: "snippet".into(),
                id: s.id.clone(),
                name: s.title.clone(),
                mime: s.lang.clone(),
                size: s.lines,
                ..Default::default()
            };
            st.extras.snippets.cache.insert(s.id.clone(), Load::Ready(s));
            st.extras.snippets.draft = None;
            if st.modal == Some(Modal::NewSnippet) {
                st.modal = None;
            }
            crate::chat::post(st, ch, message, Some(card));
        });
}

/// Fetch a snippet to show, once.
pub fn fetch(st: &mut State, id: &str) {
    if st.extras.snippets.cache.contains_key(id) {
        return;
    }
    st.extras.snippets.cache.insert(id.to_string(), Load::Loading);
    let key = id.to_string();
    st.net
        .call::<serde_json::Value>(Method::Get, &format!("/snippets/{id}"), None, move |st, res| {
            let v = match res {
                Ok(v) => Load::Ready(apiferry_core::de::from_value(v).unwrap_or_default()),
                Err(e) => Load::Failed(e.msg),
            };
            st.extras.snippets.cache.insert(key, v);
        });
}

/// Show a snippet whole.
pub fn open(st: &mut State, id: String) {
    fetch(st, &id);
    st.modal = Some(Modal::ViewSnippet(id));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_common_languages() {
        assert_eq!(detect("{\"a\": 1}"), "json");
        assert_eq!(detect("<note><to>x</to></note>"), "xml");
        assert_eq!(detect("<!DOCTYPE html><html></html>"), "html");
        assert_eq!(detect("curl -X POST https://x"), "shell");
        assert_eq!(detect("SELECT * FROM users"), "sql");
        assert_eq!(detect("query { me { id } }"), "graphql");
        assert_eq!(detect("const a = () => 1;"), "javascript");
        assert_eq!(detect("name: api\nport: 8080"), "yaml");
        assert_eq!(detect("def f(x):\n    return x"), "python");
        assert_eq!(detect("just some words"), "text");
        assert_eq!(detect("{ not json"), "text");
    }
}
