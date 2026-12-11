//! HAR (HTTP Archive) from browser DevTools "Save all as HAR": one folder per host.
use super::*;
use serde_json::Value;

pub fn is_har(v: &Value) -> bool {
    v.pointer("/log/entries").is_some_and(|e| e.is_array())
}

/// Headers the browser adds by itself; importing them only adds noise.
const SKIP: [&str; 14] = [
    "host", "content-length", "connection", "accept-encoding", "user-agent", "sec-ch-ua", "sec-ch-ua-mobile",
    "sec-ch-ua-platform", "sec-fetch-dest", "sec-fetch-mode", "sec-fetch-site", "origin", "referer", "priority",
];

pub fn import(v: &Value) -> Result<ImportResult, String> {
    let mut hosts: Vec<(String, Vec<ImportedItem>)> = vec![];
    for e in v.pointer("/log/entries").and_then(|e| e.as_array()).map(|a| a.as_slice()).unwrap_or(&[]) {
        let Some(r) = e.get("request") else { continue };
        let url = s(r, "url");
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            continue;
        }
        let method = { let m = s(r, "method").to_uppercase(); if m.is_empty() { "GET".into() } else { m } };
        let headers: Vec<KV> = arr(r, "headers")
            .iter()
            .map(|h| KV::new(s(h, "name"), s(h, "value")))
            .filter(|h| !h.key.starts_with(':') && !SKIP.contains(&h.key.to_ascii_lowercase().as_str()))
            .collect();
        let body = match r.get("postData") {
            Some(p) => {
                let mime = s(p, "mimeType");
                let params = arr(p, "params");
                if mime.contains("x-www-form-urlencoded") && !params.is_empty() {
                    Body::UrlEncoded { fields: params.iter().map(|x| KV::new(s(x, "name"), s(x, "value"))).collect() }
                } else if mime.contains("multipart") && !params.is_empty() {
                    Body::FormData {
                        fields: params
                            .iter()
                            .map(|x| FormField { key: s(x, "name"), value: if x.get("fileName").is_some() { s(x, "fileName") } else { s(x, "value") }, enabled: true, kind: if x.get("fileName").is_some() { "file".into() } else { "text".into() }, data: String::new() })
                            .collect(),
                    }
                } else {
                    let text = s(p, "text");
                    if text.is_empty() { Body::None } else { Body::Raw { text, lang: raw_lang_from_content_type(&mime) } }
                }
            }
            None => Body::None,
        };
        let host = url.split("://").nth(1).and_then(|x| x.split(['/', '?']).next()).unwrap_or("").to_string();
        let path = url.split("://").nth(1).and_then(|x| x.find('/').map(|i| &x[i..])).unwrap_or("/");
        let path = path.split('?').next().unwrap_or("/");
        let item = ImportedItem {
            name: format!("{method} {path}"),
            data: ItemData::Request(RequestData {
                params: crate::resolve::parse_query(&url),
                method,
                url,
                headers,
                body,
                auth: Auth::Inherit,
                ..Default::default()
            }),
            children: vec![],
        };
        match hosts.iter_mut().find(|(h, _)| *h == host) {
            Some((_, l)) => l.push(item),
            None => hosts.push((host, vec![item])),
        }
    }
    if hosts.is_empty() {
        return Err("No HTTP requests found in this HAR file.".into());
    }
    let items = hosts.into_iter().map(|(h, children)| ImportedItem { name: h, data: ItemData::Folder(FolderData::default()), children }).collect();
    Ok(ImportResult {
        format: "HAR",
        collections: vec![ImportedCollection { name: "HAR import".into(), auth: Auth::None, items, ..Default::default() }],
        environments: vec![],
        warnings: vec![],
    })
}
