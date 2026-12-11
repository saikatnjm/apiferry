//! Data files for the Collection Runner, as Postman reads them: a JSON array of objects, or
//! CSV with a header row. Each row is one iteration (pm.iterationData).
use std::collections::BTreeMap;

pub type Row = BTreeMap<String, String>;

pub fn parse(text: &str) -> Result<Vec<Row>, String> {
    let t = text.trim_start_matches('\u{feff}').trim();
    if t.is_empty() {
        return Err("The file is empty.".into());
    }
    if t.starts_with('[') {
        let v: Vec<serde_json::Value> = serde_json::from_str(t).map_err(|e| format!("Not valid JSON: {e}"))?;
        return v
            .into_iter()
            .map(|o| match o {
                serde_json::Value::Object(m) => Ok(m.into_iter().map(|(k, v)| (k, match v { serde_json::Value::String(s) => s, other => other.to_string() })).collect()),
                _ => Err("A JSON data file is an array of objects, like [{\"id\": 1}, {\"id\": 2}].".to_string()),
            })
            .collect();
    }
    let rows = csv(t);
    let mut it = rows.into_iter();
    let head = it.next().ok_or("The file is empty.")?;
    Ok(it
        .filter(|r| !(r.len() == 1 && r[0].is_empty()))
        .map(|r| head.iter().cloned().zip(r.into_iter().chain(std::iter::repeat(String::new()))).filter(|(k, _)| !k.is_empty()).collect())
        .collect())
}

/// RFC 4180 CSV: quoted fields, "" inside quotes, commas and newlines inside quotes.
fn csv(t: &str) -> Vec<Vec<String>> {
    let mut rows = vec![];
    let mut row = vec![];
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = t.chars().peekable();
    while let Some(c) = chars.next() {
        match (quoted, c) {
            (true, '"') if chars.peek() == Some(&'"') => {
                chars.next();
                field.push('"');
            }
            (true, '"') => quoted = false,
            (true, c) => field.push(c),
            (false, '"') if field.is_empty() => quoted = true,
            (false, ',') => row.push(std::mem::take(&mut field)),
            (false, '\r') => {}
            (false, '\n') => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            (false, c) => field.push(c),
        }
    }
    row.push(field);
    rows.push(row);
    for r in rows.iter_mut().take(1) {
        for h in r.iter_mut() {
            *h = h.trim().to_string();
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn csv_rows() {
        let r = parse("id,name\r\n1,\"Ada, L\"\n2,\"say \"\"hi\"\"\"\n").unwrap();
        assert_eq!(r.len(), 2);
        assert_eq!(r[0]["name"], "Ada, L");
        assert_eq!(r[1]["name"], "say \"hi\"");
        assert_eq!(r[1]["id"], "2");
    }
    #[test]
    fn json_rows() {
        let r = parse("[{\"id\": 1, \"ok\": true, \"n\": \"x\"}]").unwrap();
        assert_eq!(r[0]["id"], "1");
        assert_eq!(r[0]["ok"], "true");
        assert!(parse("[1]").is_err());
        assert!(parse("  ").is_err());
    }
}
