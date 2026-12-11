//! GraphQL schemas, as in Postman's GraphQL body: fetch the schema with an introspection query,
//! then suggest fields and arguments as you type. No GraphQL library: the introspection result
//! is read into a small map, and the query is scanned just enough to know where the caret is.
use serde_json::Value;
use std::collections::BTreeMap;

/// The introspection query (enough for completion: fields, their types and arguments).
pub const INTROSPECTION: &str = "query IntrospectionQuery { __schema { queryType { name } mutationType { name } subscriptionType { name } types { kind name fields(includeDeprecated: true) { name args { name type { ...T } } type { ...T } } } } }\nfragment T on __Type { kind name ofType { kind name ofType { kind name ofType { kind name ofType { kind name } } } } }";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Field {
    pub name: String,
    /// As written in GraphQL: `[User!]!`
    pub ty: String,
    /// The named type underneath (`User`), whose fields come next.
    pub base: String,
    pub args: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Schema {
    pub query: String,
    pub mutation: String,
    pub subscription: String,
    /// Object and interface types with their fields.
    pub types: BTreeMap<String, Vec<Field>>,
}

/// One suggestion: what to insert, and its type shown beside it.
#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    pub label: String,
    pub detail: String,
}

/// `[User!]!` and `User` from an introspection type reference.
fn type_ref(t: &Value) -> (String, String) {
    match t["kind"].as_str() {
        Some("NON_NULL") => {
            let (s, b) = type_ref(&t["ofType"]);
            (s + "!", b)
        }
        Some("LIST") => {
            let (s, b) = type_ref(&t["ofType"]);
            (format!("[{s}]"), b)
        }
        _ => {
            let n = t["name"].as_str().unwrap_or("?").to_string();
            (n.clone(), n)
        }
    }
}

impl Schema {
    /// Read an introspection response (`{"data": {"__schema": ...}}` or the `__schema` itself).
    pub fn from_introspection(v: &Value) -> Result<Schema, String> {
        let s = if v["data"]["__schema"].is_object() { &v["data"]["__schema"] } else if v["__schema"].is_object() { &v["__schema"] } else {
            let msg = v["errors"][0]["message"].as_str().unwrap_or("the response has no __schema");
            return Err(format!("Could not read the schema: {msg}"));
        };
        let name = |k: &str| s[k]["name"].as_str().unwrap_or("").to_string();
        let mut types = BTreeMap::new();
        for t in s["types"].as_array().into_iter().flatten() {
            let Some(fields) = t["fields"].as_array() else { continue };
            let list = fields
                .iter()
                .map(|f| {
                    let (ty, base) = type_ref(&f["type"]);
                    let args = f["args"].as_array().into_iter().flatten().map(|a| (a["name"].as_str().unwrap_or("").to_string(), type_ref(&a["type"]).0)).collect();
                    Field { name: f["name"].as_str().unwrap_or("").to_string(), ty, base, args }
                })
                .collect();
            types.insert(t["name"].as_str().unwrap_or("").to_string(), list);
        }
        Ok(Schema { query: name("queryType"), mutation: name("mutationType"), subscription: name("subscriptionType"), types })
    }

    fn field(&self, ty: &str, name: &str) -> Option<&Field> {
        self.types.get(ty)?.iter().find(|f| f.name == name)
    }

    /// Suggestions at the end of `before` (the query up to the caret), and how many characters
    /// of it (the word being typed) the chosen one replaces.
    pub fn complete(&self, before: &str) -> (usize, Vec<Suggestion>) {
        let word_len = before.chars().rev().take_while(|c| c.is_alphanumeric() || *c == '_').count();
        let cut = before.char_indices().rev().nth(word_len.wrapping_sub(1)).map(|(i, _)| i).unwrap_or(before.len());
        let (head, word) = if word_len == 0 { (before, "") } else { before.split_at(cut) };
        let c = scan(self, head);
        if c.in_string {
            return (0, vec![]);
        }
        let low = word.to_lowercase();
        let keep = |n: &str| n.to_lowercase().starts_with(&low);
        let items: Vec<Suggestion> = match (&c.stack.last(), c.paren) {
            // arguments: right after "(" or ","
            (Some(Some(ty)), Some(f)) if matches!(head.trim_end().chars().last(), Some('(' | ',')) => self
                .field(ty, &f)
                .map(|f| f.args.iter().filter(|(n, _)| keep(n)).map(|(n, t)| Suggestion { label: n.clone(), detail: t.clone() }).collect())
                .unwrap_or_default(),
            (_, Some(_)) => vec![],
            (Some(Some(ty)), None) => self
                .types
                .get(ty)
                .into_iter()
                .flatten()
                .filter(|f| keep(&f.name))
                .map(|f| Suggestion { label: f.name.clone(), detail: f.ty.clone() })
                .chain(keep("__typename").then(|| Suggestion { label: "__typename".into(), detail: "String!".into() }))
                .collect(),
            (Some(None), None) => vec![],
            (None, None) if !word.is_empty() => ["query", "mutation", "subscription", "fragment"].into_iter().filter(|k| keep(k)).map(|k| Suggestion { label: k.into(), detail: String::new() }).collect(),
            _ => vec![],
        };
        (word_len, items.into_iter().take(60).collect())
    }
}

/// Where the caret is: the type of each open selection set, and the field whose arguments
/// are open, if any.
struct Ctx {
    stack: Vec<Option<String>>,
    paren: Option<String>,
    in_string: bool,
}

fn scan(schema: &Schema, text: &str) -> Ctx {
    let mut stack: Vec<Option<String>> = vec![];
    let mut op = String::new(); // query | mutation | subscription at the top level
    let mut last: Option<String> = None; // the last field name in this selection set
    let mut on_type: Option<String> = None; // "... on Type" / "fragment X on Type"
    let mut expect_type = false;
    let mut skip_next = false; // the name after "@" (a directive)
    let mut paren = 0usize;
    let mut paren_field: Option<String> = None;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '#' => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            '"' => {
                let mut closed = false;
                while let Some(c) = chars.next() {
                    if c == '\\' {
                        chars.next();
                    } else if c == '"' {
                        closed = true;
                        break;
                    }
                }
                if !closed {
                    return Ctx { stack, paren: None, in_string: true };
                }
            }
            '{' if paren == 0 => {
                let ty = if let Some(t) = on_type.take() {
                    Some(t)
                } else if stack.is_empty() {
                    Some(match op.as_str() { "mutation" => schema.mutation.clone(), "subscription" => schema.subscription.clone(), _ => schema.query.clone() })
                } else {
                    match (stack.last(), &last) {
                        (Some(Some(t)), Some(f)) => schema.field(t, f).map(|f| f.base.clone()),
                        _ => None,
                    }
                };
                stack.push(ty);
                last = None;
            }
            '}' if paren == 0 => {
                stack.pop();
                last = None;
                if stack.is_empty() {
                    op.clear();
                }
            }
            '(' => {
                paren += 1;
                if paren == 1 {
                    paren_field = last.clone();
                }
            }
            ')' => paren = paren.saturating_sub(1),
            ':' if paren == 0 => last = None, // "alias: field"
            '@' => skip_next = true,
            c if c.is_alphabetic() || c == '_' => {
                let mut w = String::from(c);
                while let Some(&n) = chars.peek() {
                    if n.is_alphanumeric() || n == '_' {
                        w.push(n);
                        chars.next();
                    } else {
                        break;
                    }
                }
                if paren > 0 {
                    continue;
                }
                if skip_next {
                    skip_next = false;
                } else if expect_type {
                    on_type = Some(w);
                    expect_type = false;
                } else if w == "on" && (stack.is_empty() || last.is_none()) {
                    expect_type = true;
                } else if stack.is_empty() {
                    if matches!(w.as_str(), "query" | "mutation" | "subscription") {
                        op = w;
                    }
                } else {
                    last = Some(w);
                }
            }
            _ => {}
        }
    }
    Ctx { stack, paren: if paren > 0 { paren_field } else { None }, in_string: false }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn t(kind: &str, name: &str) -> Value {
        json!({ "kind": kind, "name": name, "ofType": null })
    }
    fn nn(inner: Value) -> Value {
        json!({ "kind": "NON_NULL", "name": null, "ofType": inner })
    }
    fn list(inner: Value) -> Value {
        json!({ "kind": "LIST", "name": null, "ofType": inner })
    }

    fn schema() -> Schema {
        let v = json!({ "data": { "__schema": {
            "queryType": { "name": "Query" }, "mutationType": { "name": "Mutation" }, "subscriptionType": null,
            "types": [
                { "kind": "OBJECT", "name": "Query", "fields": [
                    { "name": "user", "args": [{ "name": "id", "type": nn(t("SCALAR", "ID")) }], "type": t("OBJECT", "User") },
                    { "name": "users", "args": [{ "name": "first", "type": t("SCALAR", "Int") }, { "name": "after", "type": t("SCALAR", "String") }], "type": nn(list(nn(t("OBJECT", "User")))) }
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

    fn labels(s: &Schema, q: &str) -> Vec<String> {
        s.complete(q).1.into_iter().map(|x| x.label).collect()
    }

    #[test]
    fn reads_schema() {
        let s = schema();
        assert_eq!(s.query, "Query");
        assert_eq!(s.types.len(), 3);
        let users = &s.types["Query"][1];
        assert_eq!((users.ty.as_str(), users.base.as_str()), ("[User!]!", "User"));
        assert!(Schema::from_introspection(&json!({"errors": [{"message": "introspection is disabled"}]})).unwrap_err().contains("introspection is disabled"));
    }

    #[test]
    fn completes_fields_by_context() {
        let s = schema();
        assert_eq!(labels(&s, "{ "), ["user", "users", "__typename"]);
        assert_eq!(labels(&s, "query Q { us"), ["user", "users"]);
        assert_eq!(s.complete("query Q { us").0, 2);
        assert_eq!(labels(&s, "{ users(first: 2) { id fr"), ["friends"]);
        assert_eq!(labels(&s, "{ users { friends { na"), ["name"]);
        assert_eq!(labels(&s, "{ me: user(id: \"1\") { n"), ["name"]);
        assert_eq!(labels(&s, "mutation { re"), ["rename"]);
        assert_eq!(labels(&s, "{ user { id } us"), ["user", "users"]);
        assert_eq!(labels(&s, "# { user {\n{ users { ...on User { i"), ["id"]);
        assert_eq!(labels(&s, "fragment F on User { na"), ["name"]);
        assert_eq!(labels(&s, "qu"), ["query"]);
    }

    #[test]
    fn completes_arguments() {
        let s = schema();
        assert_eq!(labels(&s, "{ users("), ["first", "after"]);
        assert_eq!(labels(&s, "{ users(first: 1, a"), ["after"]);
        assert!(labels(&s, "{ users(first: ").is_empty());
        assert!(labels(&s, "{ user(id: \"a b").is_empty());
    }
}
