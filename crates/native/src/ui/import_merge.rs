//! "Add to an existing collection": an imported spec (OpenAPI from a link, a file or pasted text)
//! is matched against the workspace before anything is added. Each request is keyed by method and
//! path (`{id}`, `:id` and `{{id}}` are the same), so the plan can say which ones are already there
//! (left as they are: a teammate may have edited them), and where each new one goes: the folder of
//! the same name (the spec's tag), else the folder where its neighbouring paths live, else a new
//! folder. The person can change the collection and any group's folder, and untick requests.
use apiferry_core::import::{ImportedCollection, ImportedItem};
use apiferry_core::{Collection, FolderData, Item, ItemData};
use std::collections::HashMap;

/// Where a group of new requests goes inside the chosen collection.
#[derive(Clone, Debug, PartialEq)]
pub enum Dest {
    /// An existing folder (its id).
    Folder(String),
    /// A new folder named after the group.
    NewFolder,
    /// The collection itself, outside any folder.
    Root,
}

/// One imported request.
#[derive(Clone, Debug)]
pub struct Req {
    pub name: String,
    pub data: ItemData,
    /// "GET /orders/*": how it is matched.
    pub key: String,
    /// Already in the collection: where ("Orders / List orders").
    pub there: Option<String>,
    /// Ticked to be added.
    pub pick: bool,
}

/// The requests of one folder (tag) of the spec.
#[derive(Clone, Debug)]
pub struct Group {
    /// The spec's folder name; empty for requests outside any folder.
    pub tag: String,
    pub dest: Dest,
    pub reqs: Vec<Req>,
}

/// What Import will do in an existing collection.
#[derive(Clone, Debug)]
pub struct Plan {
    /// The chosen collection; None: a new collection (the whole spec, as a normal import).
    pub target: Option<String>,
    pub groups: Vec<Group>,
}

impl Plan {
    /// New requests ticked to be added.
    pub fn picked(&self) -> usize {
        self.groups
            .iter()
            .flat_map(|g| &g.reqs)
            .filter(|r| r.pick && r.there.is_none())
            .count()
    }

    /// Requests that are already in the collection.
    pub fn already(&self) -> usize {
        self.groups.iter().flat_map(|g| &g.reqs).filter(|r| r.there.is_some()).count()
    }
}

/// "GET /orders/*/items": method and path without the server, query or variable names.
pub fn key(method: &str, url: &str) -> String {
    let mut u = url.trim();
    // drop a leading {{baseUrl}}-style variable, or scheme and host
    if u.starts_with("{{") {
        u = u.find("}}").map(|i| &u[i + 2..]).unwrap_or(u);
    } else if let Some(i) = u.find("://") {
        u = &u[i + 3..];
        u = u.find('/').map(|i| &u[i..]).unwrap_or("");
    }
    let u = u.split(['?', '#']).next().unwrap_or("");
    let segs: Vec<String> = u
        .split('/')
        .filter(|s| !s.is_empty())
        .map(|s| {
            let s = s.trim();
            if s.starts_with(':') || (s.starts_with('{') && s.ends_with('}')) {
                "*".to_string()
            } else {
                s.to_lowercase()
            }
        })
        .collect();
    let slash = if u.ends_with('/') && !segs.is_empty() { "/" } else { "" };
    format!("{} /{}{slash}", method.trim().to_uppercase(), segs.join("/"))
}

/// The path part of a key, cut into segments.
fn segs(key: &str) -> Vec<&str> {
    key.split_once(' ')
        .map(|(_, p)| p)
        .unwrap_or("")
        .split('/')
        .filter(|s| !s.is_empty())
        .collect()
}

/// "Orders / Archive": a folder's place in its collection.
pub fn folder_path(items: &[Item], id: &str) -> String {
    let mut names = vec![];
    let mut at = Some(id.to_string());
    for _ in 0..32 {
        let Some(i) = at.as_deref().and_then(|a| items.iter().find(|x| x.id == a)) else {
            break;
        };
        names.push(i.name.clone());
        at = i.parent_id.clone();
    }
    names.reverse();
    names.join(" / ")
}

/// The collection's folders (id, path), in path order: the choices for a group.
pub fn folders(items: &[Item], collection: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = items
        .iter()
        .filter(|i| i.collection_id == collection && i.data.is_folder())
        .map(|i| (i.id.clone(), folder_path(items, &i.id)))
        .collect();
    out.sort_by_key(|f| f.1.to_lowercase());
    out
}

/// The spec's requests, grouped by their folder (one level, as OpenAPI tags make them).
fn spec_groups(c: &ImportedCollection) -> Vec<(String, Vec<(String, ItemData)>)> {
    fn walk(items: &[ImportedItem], tag: &str, out: &mut Vec<(String, Vec<(String, ItemData)>)>) {
        for i in items {
            if i.data.is_folder() {
                walk(&i.children, &i.name, out);
            } else {
                match out.iter_mut().find(|g| g.0 == tag) {
                    Some(g) => g.1.push((i.name.clone(), i.data.clone())),
                    None => out.push((tag.to_string(), vec![(i.name.clone(), i.data.clone())])),
                }
            }
        }
    }
    let mut out = vec![];
    walk(&c.items, "", &mut out);
    out
}

fn req_key(d: &ItemData) -> Option<String> {
    match d {
        ItemData::Request(q) => Some(key(&q.method, &q.url)),
        ItemData::Folder(_) => None,
    }
}

/// The collection most of the spec is already in (or one with its name); None: nothing matches.
pub fn best_collection(spec: &ImportedCollection, cols: &[Collection], items: &[Item]) -> Option<String> {
    let keys: Vec<String> = spec_groups(spec)
        .into_iter()
        .flat_map(|g| g.1)
        .filter_map(|(_, d)| req_key(&d))
        .collect();
    let mut best: Option<(usize, bool, &Collection)> = None;
    for c in cols {
        let have: std::collections::HashSet<String> = items
            .iter()
            .filter(|i| i.collection_id == c.id)
            .filter_map(|i| req_key(&i.data))
            .collect();
        let hits = keys.iter().filter(|k| have.contains(*k)).count();
        let named = c.name.trim().eq_ignore_ascii_case(spec.name.trim());
        if (hits > 0 || named) && best.is_none_or(|b| (hits, named) > (b.0, b.1)) {
            best = Some((hits, named, c));
        }
    }
    best.map(|b| b.2.id.clone())
}

/// Plan the import into `target` (None: a new collection).
pub fn plan(spec: &ImportedCollection, target: Option<String>, items: &[Item]) -> Plan {
    let groups = spec_groups(spec);
    let Some(cid) = target.clone() else {
        // a new collection takes everything, as it is in the spec
        let groups = groups
            .into_iter()
            .map(|(tag, reqs)| Group {
                dest: if tag.is_empty() { Dest::Root } else { Dest::NewFolder },
                reqs: reqs
                    .into_iter()
                    .map(|(name, data)| Req {
                        key: req_key(&data).unwrap_or_default(),
                        name,
                        data,
                        there: None,
                        pick: true,
                    })
                    .collect(),
                tag,
            })
            .collect();
        return Plan { target, groups };
    };
    let mine: Vec<&Item> = items.iter().filter(|i| i.collection_id == cid).collect();
    // where each existing request is: key -> (its folder, its place)
    let mut have: HashMap<String, (Option<String>, String)> = HashMap::new();
    for i in &mine {
        if let Some(k) = req_key(&i.data) {
            let place = match &i.parent_id {
                Some(p) => format!("{} / {}", folder_path(items, p), i.name),
                None => i.name.clone(),
            };
            have.entry(k).or_insert((i.parent_id.clone(), place));
        }
    }
    let folder_named = |tag: &str| {
        mine.iter()
            .filter(|i| i.data.is_folder() && i.name.trim().eq_ignore_ascii_case(tag.trim()))
            .map(|i| i.id.clone())
            .next()
    };
    let groups = groups
        .into_iter()
        .map(|(tag, reqs)| {
            let reqs: Vec<Req> = reqs
                .into_iter()
                .map(|(name, data)| {
                    let k = req_key(&data).unwrap_or_default();
                    let there = have.get(&k).map(|h| h.1.clone());
                    Req {
                        pick: there.is_none(),
                        there,
                        key: k,
                        name,
                        data,
                    }
                })
                .collect();
            let dest = if tag.is_empty() {
                Dest::Root
            } else if let Some(f) = folder_named(&tag) {
                Dest::Folder(f)
            } else {
                neighbours(&reqs, &have).map(Dest::Folder).unwrap_or(Dest::NewFolder)
            };
            Group { tag, dest, reqs }
        })
        .collect();
    Plan { target, groups }
}

/// The folder where most existing requests sharing the group's resource live: `/api/orders/...` goes
/// where the other `/api/orders/...` requests are (a shared "api" or "v1" alone doesn't count).
fn neighbours(reqs: &[Req], have: &HashMap<String, (Option<String>, String)>) -> Option<String> {
    let mut votes: HashMap<String, usize> = HashMap::new();
    for r in reqs {
        let mine = segs(&r.key);
        for (k, (folder, _)) in have {
            let Some(f) = folder else { continue };
            let theirs = segs(k);
            let common = mine.iter().zip(&theirs).take_while(|(a, b)| a == b && **a != "*").count();
            // "api", "v1": every path has them; the resource after them is what matters
            let generic = mine.iter().take(common).filter(|s| is_prefix(s)).count();
            if common > generic && common + 1 >= mine.len().min(theirs.len()) {
                *votes.entry(f.clone()).or_default() += 1;
            }
        }
    }
    votes
        .into_iter()
        .max_by_key(|(f, n)| (*n, std::cmp::Reverse(f.clone())))
        .map(|(f, _)| f)
}

/// A path segment every endpoint of an API may start with ("api", "rest", "v2").
fn is_prefix(seg: &str) -> bool {
    matches!(seg, "api" | "rest" | "public") || (seg.len() <= 3 && seg.starts_with('v') && seg[1..].chars().all(|c| c.is_ascii_digit()))
}

/// The new folder made for a group.
pub fn new_folder() -> ItemData {
    ItemData::Folder(FolderData::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use apiferry_core::RequestData;

    fn req(method: &str, url: &str) -> ItemData {
        ItemData::Request(RequestData {
            method: method.into(),
            url: url.into(),
            ..Default::default()
        })
    }
    fn item(id: &str, col: &str, parent: Option<&str>, name: &str, data: ItemData) -> Item {
        Item {
            id: id.into(),
            collection_id: col.into(),
            parent_id: parent.map(String::from),
            name: name.into(),
            sort: 0.0,
            data,
            rev: 1,
            updated_by: String::new(),
            updated_at: 0,
        }
    }
    fn col(id: &str, name: &str) -> Collection {
        Collection {
            id: id.into(),
            workspace_id: "w".into(),
            name: name.into(),
            description: String::new(),
            auth: Default::default(),
            variables: vec![],
            pre_request_script: String::new(),
            test_script: String::new(),
            rev: 1,
            updated_by: String::new(),
            updated_at: 0,
        }
    }
    fn spec() -> ImportedCollection {
        let r = |n: &str, m: &str, u: &str| ImportedItem {
            name: n.into(),
            data: req(m, u),
            children: vec![],
        };
        ImportedCollection {
            name: "Shop API".into(),
            items: vec![
                ImportedItem {
                    name: "Orders".into(),
                    data: new_folder(),
                    children: vec![
                        r("List orders", "GET", "{{baseUrl}}/api/orders"),
                        r("Cancel order", "POST", "{{baseUrl}}/api/orders/{id}/cancel"),
                    ],
                },
                ImportedItem {
                    name: "Billing".into(),
                    data: new_folder(),
                    children: vec![r("Invoice", "GET", "{{baseUrl}}/api/orders/{id}/invoice")],
                },
                ImportedItem {
                    name: "Payouts".into(),
                    data: new_folder(),
                    children: vec![r("Payouts", "GET", "{{baseUrl}}/payouts")],
                },
                r("Health", "GET", "{{baseUrl}}/health"),
            ],
            ..Default::default()
        }
    }
    fn workspace() -> (Vec<Collection>, Vec<Item>) {
        (
            vec![col("c1", "Other"), col("c2", "Shop")],
            vec![
                item("f1", "c2", None, "orders", new_folder()),
                item(
                    "r1",
                    "c2",
                    Some("f1"),
                    "All orders",
                    req("get", "https://shop.test/api/orders?page=2"),
                ),
                item("r2", "c2", Some("f1"), "One order", req("GET", "{{host}}/api/orders/:orderId")),
                item("r3", "c1", None, "Ping", req("GET", "{{baseUrl}}/ping")),
            ],
        )
    }

    #[test]
    fn keys_ignore_server_query_and_variable_names() {
        assert_eq!(key("get", "https://x.test/api/Orders/{id}?a=1"), "GET /api/orders/*");
        assert_eq!(key("GET", "{{baseUrl}}/api/orders/:orderId"), "GET /api/orders/*");
        assert_eq!(key("GET", "{{base}}/api/orders/{{id}}"), "GET /api/orders/*");
        assert_ne!(
            key("GET", "/api/orders/"),
            key("GET", "/api/orders"),
            "a trailing slash is another endpoint"
        );
    }

    #[test]
    fn finds_the_collection_and_where_each_request_goes() {
        let (cols, items) = workspace();
        let s = spec();
        assert_eq!(best_collection(&s, &cols, &items).as_deref(), Some("c2"));
        let p = plan(&s, Some("c2".into()), &items);
        let g = |t: &str| p.groups.iter().find(|g| g.tag == t).unwrap();
        // the folder of the same name (any case); "List orders" is already there
        assert_eq!(g("Orders").dest, Dest::Folder("f1".into()));
        assert_eq!(g("Orders").reqs[0].there.as_deref(), Some("orders / All orders"));
        assert!(!g("Orders").reqs[0].pick && g("Orders").reqs[1].pick);
        // no folder named Billing: goes where the other /api/orders/... requests are
        assert_eq!(g("Billing").dest, Dest::Folder("f1".into()));
        // nothing like it: a new folder; no tag: the collection itself
        assert_eq!(g("Payouts").dest, Dest::NewFolder);
        assert!(is_prefix("v2") && is_prefix("api") && !is_prefix("orders") && !is_prefix("videos"));
        assert_eq!(g("").dest, Dest::Root);
        assert_eq!((p.picked(), p.already()), (4, 1));
    }

    #[test]
    fn nothing_matching_means_a_new_collection() {
        let (cols, items) = workspace();
        let mut s = spec();
        s.items.clear();
        s.items.push(ImportedItem {
            name: "X".into(),
            data: req("GET", "/nothing/here"),
            children: vec![],
        });
        assert_eq!(best_collection(&s, &cols, &items), None);
        s.name = "other".into();
        assert_eq!(
            best_collection(&s, &cols, &items).as_deref(),
            Some("c1"),
            "or the collection with its name"
        );
        let p = plan(&s, None, &items);
        assert_eq!((p.picked(), p.already()), (1, 0));
    }
}
