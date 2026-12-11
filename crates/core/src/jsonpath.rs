//! A small JSONPath, for filtering a response body the way Postman's response filter does:
//! `$.data.items[0].name`, `$.items[*].id`, `$..id`, `$['odd key']`, `$.items[-1]`, `$.items[0:2]`.
use serde_json::Value;

#[derive(Debug, PartialEq)]
enum Step {
    Key(String),
    Index(i64),
    Slice(Option<i64>, Option<i64>),
    All,
    /// `..name` (or `..*`): search at any depth
    Deep(Option<String>),
}

fn parse(path: &str) -> Result<Vec<Step>, String> {
    let p = path.trim();
    let p = p.strip_prefix('$').unwrap_or(p);
    let c: Vec<char> = p.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    let name = |i: &mut usize| {
        let st = *i;
        while *i < c.len() && c[*i] != '.' && c[*i] != '[' {
            *i += 1;
        }
        c[st..*i].iter().collect::<String>()
    };
    while i < c.len() {
        match c[i] {
            '.' if c.get(i + 1) == Some(&'.') => {
                i += 2;
                let n = name(&mut i);
                out.push(Step::Deep(if n.is_empty() || n == "*" { None } else { Some(n) }));
            }
            '.' => {
                i += 1;
                let n = name(&mut i);
                match n.as_str() {
                    "" => return Err("A name is missing after \".\"".into()),
                    "*" => out.push(Step::All),
                    _ => out.push(Step::Key(n)),
                }
            }
            '[' => {
                let end = c[i..].iter().position(|&x| x == ']').ok_or("A \"[\" is not closed")? + i;
                let inner: String = c[i + 1..end].iter().collect::<String>().trim().to_string();
                i = end + 1;
                if inner == "*" {
                    out.push(Step::All);
                } else if (inner.starts_with('\'') && inner.ends_with('\'') || inner.starts_with('"') && inner.ends_with('"')) && inner.len() >= 2 {
                    out.push(Step::Key(inner[1..inner.len() - 1].to_string()));
                } else if let Some((a, b)) = inner.split_once(':') {
                    let n = |s: &str| if s.trim().is_empty() { Ok(None) } else { s.trim().parse::<i64>().map(Some).map_err(|_| format!("\"{inner}\" is not a valid slice")) };
                    out.push(Step::Slice(n(a)?, n(b)?));
                } else {
                    out.push(Step::Index(inner.parse().map_err(|_| format!("\"[{inner}]\" is not an index; use ['{inner}'] for a key"))?));
                }
            }
            _ if out.is_empty() => {
                // "data.items" without "$."
                let n = name(&mut i);
                out.push(Step::Key(n));
            }
            x => return Err(format!("Unexpected \"{x}\"")),
        }
    }
    Ok(out)
}

fn children(v: &Value) -> Vec<&Value> {
    match v {
        Value::Array(a) => a.iter().collect(),
        Value::Object(o) => o.values().collect(),
        _ => vec![],
    }
}

fn deep<'a>(v: &'a Value, key: &Option<String>, out: &mut Vec<&'a Value>) {
    match (key, v) {
        (Some(k), Value::Object(o)) => {
            if let Some(x) = o.get(k) {
                out.push(x);
            }
        }
        (None, _) => out.extend(children(v)),
        _ => {}
    }
    for c in children(v) {
        deep(c, key, out);
    }
}

/// The values a path selects. An empty path returns the whole value.
pub fn query(v: &Value, path: &str) -> Result<Vec<Value>, String> {
    let steps = parse(path)?;
    let mut cur: Vec<&Value> = vec![v];
    for s in &steps {
        let mut next = Vec::new();
        for x in cur {
            match s {
                Step::Key(k) => {
                    if let Some(y) = x.get(k) {
                        next.push(y)
                    }
                }
                Step::Index(n) => {
                    if let Value::Array(a) = x {
                        let i = if *n < 0 { a.len() as i64 + n } else { *n };
                        if let Some(y) = usize::try_from(i).ok().and_then(|i| a.get(i)) {
                            next.push(y)
                        }
                    }
                }
                Step::Slice(a, b) => {
                    if let Value::Array(arr) = x {
                        let len = arr.len() as i64;
                        let fix = |n: i64| (if n < 0 { len + n } else { n }).clamp(0, len) as usize;
                        let (s, e) = (fix(a.unwrap_or(0)), fix(b.unwrap_or(len)));
                        if s < e {
                            next.extend(arr[s..e].iter());
                        }
                    }
                }
                Step::All => next.extend(children(x)),
                Step::Deep(k) => deep(x, k, &mut next),
            }
        }
        cur = next;
    }
    Ok(cur.into_iter().cloned().collect())
}

/// What the response filter shows: one match as itself, several as an array.
pub fn filter(v: &Value, path: &str) -> Result<Value, String> {
    let steps_single = parse(path)?.iter().all(|s| matches!(s, Step::Key(_) | Step::Index(_)));
    let mut r = query(v, path)?;
    Ok(if steps_single && r.len() == 1 { r.remove(0) } else { Value::Array(r) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn paths() {
        let v = json!({"data": {"items": [{"id": 1, "name": "a"}, {"id": 2, "name": "b"}, {"id": 3, "tags": {"id": 9}}]}, "odd key": true});
        assert_eq!(filter(&v, "$.data.items[0].name").unwrap(), json!("a"));
        assert_eq!(filter(&v, "data.items[1].id").unwrap(), json!(2));
        assert_eq!(filter(&v, "$.data.items[*].id").unwrap(), json!([1, 2, 3]));
        assert_eq!(filter(&v, "$.data.items[-1].id").unwrap(), json!(3));
        assert_eq!(filter(&v, "$.data.items[0:2].name").unwrap(), json!(["a", "b"]));
        assert_eq!(filter(&v, "$..id").unwrap(), json!([1, 2, 3, 9]));
        assert_eq!(filter(&v, "$['odd key']").unwrap(), json!(true));
        assert_eq!(filter(&v, "$.nope").unwrap(), json!([]));
        assert!(filter(&v, "$.data[").is_err());
    }
}
