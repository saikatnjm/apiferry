//! GraphQL requests (an HTTP POST with a GraphQL body), as in Postman: the schema is fetched with
//! an introspection query sent like the request itself (its URL, headers, auth and variables;
//! its scripts don't run), shown as a tree of types and fields, and used to suggest fields and
//! arguments while typing (`apiferry_core::graphql`). Fields clicked in the tree are inserted
//! into the query.
use crate::state::State;
use apiferry_core::graphql::{Field, Schema, Suggestion, INTROSPECTION};
use apiferry_core::resolve::build_request;
use apiferry_core::{Body, SendResponse};
use std::collections::HashSet;
use std::sync::Arc;

/// The GraphQL editor's state for one tab.
#[derive(Default)]
pub struct GqlState {
    pub schema: Option<Arc<Schema>>,
    /// The URL the schema came from.
    pub schema_url: String,
    pub loading: bool,
    /// The last error, or "".
    pub error: String,
    /// The URL a fetch was last tried for (so a failing one isn't retried on every frame).
    pub tried: String,
    /// The editor asks for the schema; done after drawing.
    pub want_fetch: bool,
    /// Open rows of the schema tree, by path ("Query.user.friends").
    pub expanded: HashSet<String>,
    /// Search in the schema tree.
    pub filter: String,
    /// The suggestion list under the caret.
    pub suggest: Suggest,
    /// The explorer is folded away.
    pub explorer_hidden: bool,
    /// Text and caret (chars) to put in the query after drawing.
    pub pending_insert: Option<(String, usize)>,
    /// The query editor had the focus last frame / just got it.
    pub had_focus: bool,
    pub got_focus: bool,
    /// The tab was drawn before (a saved request fetches its schema when first shown).
    pub seen: bool,
}

/// Suggestions shown while typing.
#[derive(Default)]
pub struct Suggest {
    pub open: bool,
    pub items: Vec<Suggestion>,
    pub sel: usize,
    /// How many characters before the caret the chosen one replaces.
    pub word: usize,
}

/// Fetch the schema of tab `key`'s URL.
pub fn fetch_schema(st: &mut State, key: u64) {
    let Some(t) = st.tab(key) else { return };
    let url_written = t.draft.url.trim().to_string();
    if url_written.is_empty() {
        return st.error("Enter the GraphQL endpoint's URL first.");
    }
    let mut d = t.draft.clone();
    d.method = "POST".into();
    d.body = Body::GraphQl {
        query: INTROSPECTION.into(),
        variables: String::new(),
    };
    let vars = st.vars_for(t.item_id.as_deref());
    let auth = st.auth_for(t.item_id.as_deref(), &d);
    let mut req = build_request(&d, &auth, &vars);
    req.insecure = !d.settings.ssl_verify.unwrap_or(!st.settings.insecure);
    req.follow_redirects = d.settings.follow_redirects.unwrap_or(st.settings.follow_redirects);
    req.timeout_ms = d.settings.timeout_ms.unwrap_or(st.settings.timeout_ms);
    let g = &mut st.proto.entry(key).gql;
    if g.loading {
        return;
    }
    g.loading = true;
    g.tried = url_written.clone();
    st.net.run(apiferry_core::engine::send(req), move |st, res| {
        let parsed = res.and_then(|r| read_schema(&r));
        let g = &mut st.proto.entry(key).gql;
        g.loading = false;
        match parsed {
            Ok(s) => {
                let s = Arc::new(s);
                g.error.clear();
                g.expanded = roots(&s).into_iter().map(|(_, ty)| ty).collect();
                g.schema = Some(s.clone());
                g.schema_url = url_written.clone();
                st.proto.schemas.insert(url_written, s);
            }
            Err(e) => g.error = e,
        }
    });
}

/// The schema in an introspection answer.
pub fn read_schema(r: &SendResponse) -> Result<Schema, String> {
    if r.body_is_base64 {
        return Err(format!("The server answered {} {} without JSON", r.status, r.status_text));
    }
    let v: serde_json::Value =
        serde_json::from_str(&r.body).map_err(|_| format!("The server answered {} {} without JSON", r.status, r.status_text))?;
    Schema::from_introspection(&v)
}

/// Before drawing: use a schema fetched earlier (by any tab) for this URL; a request opened with
/// a URL asks for its schema once (a URL being typed waits until the query editor is used).
pub fn ensure_schema(st: &mut State, key: u64) {
    let Some(url) = st.tab(key).map(|t| t.draft.url.trim().to_string()) else {
        return;
    };
    if url.is_empty() {
        return;
    }
    let cached = st.proto.schemas.get(&url).cloned();
    let g = &mut st.proto.entry(key).gql;
    let first = !std::mem::replace(&mut g.seen, true);
    if g.schema_url == url || g.loading {
        return;
    }
    match cached {
        Some(s) => {
            g.expanded = roots(&s).into_iter().map(|(_, ty)| ty).collect();
            g.schema = Some(s);
            g.schema_url = url;
            g.error.clear();
        }
        None if first && g.tried != url => g.want_fetch = true,
        None => {}
    }
}

/// After drawing: keep the editor's state with the tab, and fetch the schema when asked to, or
/// when the query editor gets the focus while the URL has none yet.
pub fn after_draw(st: &mut State, key: u64, mut g: GqlState) {
    let url = st.tab(key).map(|t| t.draft.url.trim().to_string()).unwrap_or_default();
    let on_focus = std::mem::take(&mut g.got_focus) && !url.is_empty() && url != g.tried && url != g.schema_url;
    let fetch = std::mem::take(&mut g.want_fetch) || on_focus;
    st.proto.entry(key).gql = g;
    if fetch {
        fetch_schema(st, key);
    }
}

/// The root operations a schema has: ("query", "Query")...
pub fn roots(s: &Schema) -> Vec<(&'static str, String)> {
    [("query", &s.query), ("mutation", &s.mutation), ("subscription", &s.subscription)]
        .into_iter()
        .filter(|(_, ty)| !ty.is_empty() && s.types.contains_key(ty.as_str()))
        .map(|(op, ty)| (op, ty.clone()))
        .collect()
}

/// One row of the schema tree.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub depth: usize,
    /// "Query.user.friends": unique, and the key for open rows.
    pub path: String,
    /// Field name (or the root type's name for depth 0).
    pub name: String,
    /// Type as written ("[User!]!"); the operation ("query") for roots.
    pub ty: String,
    /// It has fields of its own.
    pub expandable: bool,
    pub open: bool,
    /// The operation it belongs to.
    pub op: &'static str,
    /// Field names from the root down to this one (empty for roots).
    pub fields: Vec<String>,
    /// Arguments that must be given ("id: ID!").
    pub required: Vec<(String, String)>,
}

/// The schema as tree rows: roots, then the fields of every open row. `filter` keeps the root
/// fields whose name contains it (and everything opened under them).
pub fn tree_rows(s: &Schema, expanded: &HashSet<String>, filter: &str) -> Vec<Row> {
    let filter = filter.trim().to_lowercase();
    let mut out = vec![];
    for (op, root) in roots(s) {
        let open = expanded.contains(&root) || !filter.is_empty();
        out.push(Row {
            depth: 0,
            path: root.clone(),
            name: root.clone(),
            ty: op.into(),
            expandable: true,
            open,
            op,
            fields: vec![],
            required: vec![],
        });
        if open {
            add_fields(s, &root, &root, &[], 1, expanded, &filter, op, &mut out);
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn add_fields(
    s: &Schema,
    ty: &str,
    path: &str,
    trail: &[String],
    depth: usize,
    expanded: &HashSet<String>,
    filter: &str,
    op: &'static str,
    out: &mut Vec<Row>,
) {
    if depth > 16 {
        return;
    }
    for f in s.types.get(ty).into_iter().flatten() {
        if depth == 1 && !filter.is_empty() && !f.name.to_lowercase().contains(filter) {
            continue;
        }
        let p = format!("{path}.{}", f.name);
        let expandable = s.types.contains_key(&f.base);
        let open = expandable && expanded.contains(&p);
        let mut fields = trail.to_vec();
        fields.push(f.name.clone());
        out.push(Row {
            depth,
            path: p.clone(),
            name: f.name.clone(),
            ty: f.ty.clone(),
            expandable,
            open,
            op,
            fields: fields.clone(),
            required: required_args(f),
        });
        if open {
            add_fields(s, &f.base, &p, &fields, depth + 1, expanded, filter, op, out);
        }
    }
}

fn required_args(f: &Field) -> Vec<(String, String)> {
    f.args.iter().filter(|(_, t)| t.ends_with('!')).cloned().collect()
}

/// The text a clicked field adds: `name`, `name(id: )` with required arguments, and `{ }` when it
/// has fields of its own. Also where the caret goes (chars from the start).
pub fn field_snippet(row: &Row) -> (String, usize) {
    let mut s = row.name.clone();
    let mut caret = None;
    if !row.required.is_empty() {
        s.push('(');
        for (i, (n, _)) in row.required.iter().enumerate() {
            if i > 0 {
                s.push_str(", ");
            }
            s.push_str(n);
            s.push_str(": ");
            if caret.is_none() {
                caret = Some(s.chars().count());
            }
        }
        s.push(')');
    }
    if row.expandable {
        s.push_str(" { ");
        if caret.is_none() {
            caret = Some(s.chars().count());
        }
        s.push('}');
    }
    let n = s.chars().count();
    (s, caret.unwrap_or(n))
}

/// A whole query for a field when the editor is empty: `query {\n  user {\n    name\n  }\n}`.
pub fn query_for(row: &Row) -> (String, usize) {
    let mut s = format!("{} {{\n", row.op);
    let mut caret = 0;
    let last = row.fields.len().saturating_sub(1);
    for (i, f) in row.fields.iter().enumerate() {
        let pad = "  ".repeat(i + 1);
        s.push_str(&pad);
        if i < last {
            s.push_str(f);
            s.push_str(" {\n");
            continue;
        }
        let (snip, at) = field_snippet(row);
        if row.expandable {
            let base = s.chars().count();
            s.push_str(snip.trim_end_matches(" { }"));
            s.push_str(" {\n");
            s.push_str(&pad);
            s.push_str("  ");
            caret = if row.required.is_empty() { s.chars().count() } else { base + at };
            s.push('\n');
            s.push_str(&pad);
            s.push_str("}\n");
        } else {
            caret = s.chars().count() + at;
            s.push_str(&snip);
            s.push('\n');
        }
    }
    for i in (0..last).rev() {
        s.push_str(&"  ".repeat(i + 1));
        s.push_str("}\n");
    }
    s.push('}');
    (s, caret)
}

/// Insert `snippet` at `caret` (chars), adding a space where words would run together.
/// Returns the new text and where the caret goes.
pub fn insert_at(text: &str, caret: usize, snippet: &str, snippet_caret: usize) -> (String, usize) {
    let at = text.char_indices().nth(caret).map(|(i, _)| i).unwrap_or(text.len());
    let (head, tail) = text.split_at(at);
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let pre = if word(head.chars().last()) || matches!(head.chars().last(), Some('}' | ')')) {
        " "
    } else {
        ""
    };
    let post = if word(tail.chars().next()) { " " } else { "" };
    let out = format!("{head}{pre}{snippet}{post}{tail}");
    (out, caret + pre.len() + snippet_caret)
}

/// Replace the `word` characters before `caret` with `label`. Returns the text and new caret.
pub fn accept(text: &str, caret: usize, word: usize, label: &str) -> (String, usize) {
    let start = caret.saturating_sub(word);
    let b = |c: usize| text.char_indices().nth(c).map(|(i, _)| i).unwrap_or(text.len());
    let (bs, be) = (b(start), b(caret));
    let out = format!("{}{label}{}", &text[..bs], &text[be..]);
    (out, start + label.chars().count())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn t(kind: &str, name: &str) -> Value {
        json!({ "kind": kind, "name": name, "ofType": null })
    }
    fn nn(inner: Value) -> Value {
        json!({ "kind": "NON_NULL", "name": null, "ofType": inner })
    }
    fn list(inner: Value) -> Value {
        json!({ "kind": "LIST", "name": null, "ofType": inner })
    }

    /// A small introspection answer, as a server sends it.
    fn schema() -> Schema {
        let v = json!({ "data": { "__schema": {
            "queryType": { "name": "Query" }, "mutationType": { "name": "Mutation" }, "subscriptionType": null,
            "types": [
                { "kind": "OBJECT", "name": "Query", "fields": [
                    { "name": "user", "args": [{ "name": "id", "type": nn(t("SCALAR", "ID")) }], "type": t("OBJECT", "User") },
                    { "name": "users", "args": [{ "name": "first", "type": t("SCALAR", "Int") }], "type": nn(list(nn(t("OBJECT", "User")))) },
                    { "name": "version", "args": [], "type": t("SCALAR", "String") }
                ] },
                { "kind": "OBJECT", "name": "User", "fields": [
                    { "name": "id", "args": [], "type": nn(t("SCALAR", "ID")) },
                    { "name": "name", "args": [], "type": t("SCALAR", "String") },
                    { "name": "friends", "args": [], "type": list(t("OBJECT", "User")) }
                ] },
                { "kind": "OBJECT", "name": "Mutation", "fields": [
                    { "name": "rename", "args": [{ "name": "name", "type": nn(t("SCALAR", "String")) }], "type": t("OBJECT", "User") }
                ] },
                { "kind": "SCALAR", "name": "String", "fields": null }
            ]
        } } });
        Schema::from_introspection(&v).unwrap()
    }

    fn resp(body: &str) -> SendResponse {
        SendResponse {
            status: 200,
            status_text: "OK".into(),
            body: body.into(),
            ..Default::default()
        }
    }

    #[test]
    fn introspection_answers_are_read() {
        let s = schema();
        assert_eq!(roots(&s), [("query", "Query".to_string()), ("mutation", "Mutation".to_string())]);
        assert!(read_schema(&resp("<html>")).unwrap_err().contains("without JSON"));
        let err = read_schema(&resp("{\"errors\":[{\"message\":\"introspection is off\"}]}")).unwrap_err();
        assert!(err.contains("introspection is off"));
    }

    #[test]
    fn schema_tree_opens_and_filters() {
        let s = schema();
        let mut open: HashSet<String> = HashSet::from(["Query".to_string()]);
        let names = |rows: &[Row]| rows.iter().map(|r| r.path.clone()).collect::<Vec<_>>();
        let rows = tree_rows(&s, &open, "");
        assert_eq!(names(&rows), ["Query", "Query.user", "Query.users", "Query.version", "Mutation"]);
        assert!(rows[1].expandable && !rows[3].expandable);
        assert_eq!(rows[1].required, [("id".to_string(), "ID!".to_string())]);
        open.insert("Query.users".into());
        open.insert("Query.users.friends".into());
        let rows = tree_rows(&s, &open, "");
        assert!(names(&rows).contains(&"Query.users.friends.name".to_string()));
        let deep = rows.iter().find(|r| r.path == "Query.users.friends.name").unwrap();
        assert_eq!(
            (deep.depth, deep.fields.clone()),
            (3, vec!["users".into(), "friends".into(), "name".into()])
        );
        // the filter keeps matching root fields and opens every root
        let rows = tree_rows(&s, &HashSet::new(), "REN");
        assert_eq!(names(&rows), ["Query", "Mutation", "Mutation.rename"]);
    }

    #[test]
    fn clicked_fields_become_text() {
        let s = schema();
        let open: HashSet<String> = HashSet::from(["Query".to_string(), "Query.users".to_string()]);
        let rows = tree_rows(&s, &open, "");
        let row = |p: &str| rows.iter().find(|r| r.path == p).unwrap().clone();
        assert_eq!(field_snippet(&row("Query.user")), ("user(id: ) { }".to_string(), 9));
        assert_eq!(field_snippet(&row("Query.version")), ("version".to_string(), 7));
        assert_eq!(field_snippet(&row("Query.users")), ("users { }".to_string(), 8));
        let (q, caret) = query_for(&row("Query.users.name"));
        assert_eq!(q, "query {\n  users {\n    name\n  }\n}");
        assert_eq!(&q[..caret], "query {\n  users {\n    name");
        let (q, caret) = query_for(&row("Query.users"));
        assert_eq!(q, "query {\n  users {\n    \n  }\n}");
        assert_eq!(&q[..caret], "query {\n  users {\n    ");
        let (q, caret) = query_for(&row("Query.user"));
        assert_eq!(q, "query {\n  user(id: ) {\n    \n  }\n}");
        assert_eq!(&q[..caret], "query {\n  user(id: ");
    }

    #[test]
    fn inserting_and_accepting_suggestions() {
        assert_eq!(insert_at("{ id}", 5, "name", 4), ("{ id} name".to_string(), 10));
        assert_eq!(insert_at("{ id }", 4, "name", 4), ("{ id name }".to_string(), 9));
        assert_eq!(insert_at("{  }", 2, "name", 4), ("{ name }".to_string(), 6));
        assert_eq!(insert_at("é{}", 2, "x", 1), ("é{x}".to_string(), 3));
        assert_eq!(accept("{ us }", 4, 2, "users"), ("{ users }".to_string(), 7));
        assert_eq!(accept("{ ü", 3, 0, "id"), ("{ üid".to_string(), 5));
    }
}
