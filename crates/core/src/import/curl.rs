//! cURL commands ("Copy as cURL" from browsers, docs, terminals), one or many.
use super::*;

pub fn looks_like_curl(text: &str) -> bool {
    text.trim_start().starts_with("curl ") || text.trim_start().starts_with("curl\t")
}

/// Shell-like split: quotes, escapes, `\`-newline continuations, `$'..'` strings.
fn tokens(text: &str) -> Vec<Vec<String>> {
    let mut cmds = vec![];
    let mut cur: Vec<String> = vec![];
    let mut tok = String::new();
    let mut has = false;
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\\' => match it.next() {
                Some('\n') => {}
                Some('\r') => {
                    if it.peek() == Some(&'\n') {
                        it.next();
                    }
                }
                Some(n) => {
                    tok.push(n);
                    has = true;
                }
                None => {}
            },
            '^' if it.peek() == Some(&'\n') || it.peek() == Some(&'\r') => {} // Windows cmd continuation
            '\'' => {
                has = true;
                for n in it.by_ref() {
                    if n == '\'' {
                        break;
                    }
                    tok.push(n);
                }
            }
            '$' if it.peek() == Some(&'\'') => {
                it.next();
                has = true;
                while let Some(n) = it.next() {
                    match n {
                        '\'' => break,
                        '\\' => match it.next() {
                            Some('n') => tok.push('\n'),
                            Some('t') => tok.push('\t'),
                            Some('r') => tok.push('\r'),
                            Some(x) => tok.push(x),
                            None => {}
                        },
                        x => tok.push(x),
                    }
                }
            }
            '"' => {
                has = true;
                while let Some(n) = it.next() {
                    match n {
                        '"' => break,
                        '\\' => match it.peek() {
                            Some('"') | Some('\\') | Some('$') | Some('`') => tok.push(it.next().unwrap_or_default()),
                            Some('\n') => {
                                it.next();
                            }
                            _ => tok.push('\\'),
                        },
                        x => tok.push(x),
                    }
                }
            }
            c if c.is_whitespace() || c == ';' || c == '&' || c == '|' => {
                if has {
                    cur.push(std::mem::take(&mut tok));
                    has = false;
                }
                if (c == '\n' || c == ';' || c == '&' || c == '|') && cur.first().is_some_and(|t| t == "curl") && cur.len() > 1 {
                    // a new command starts on the next "curl"
                    let next_is_curl = {
                        let rest: String = it.clone().collect();
                        looks_like_curl(rest.trim_start_matches(|x: char| x.is_whitespace() || x == '&' || x == ';' || x == '|'))
                    };
                    if next_is_curl {
                        cmds.push(std::mem::take(&mut cur));
                    }
                }
            }
            c => {
                tok.push(c);
                has = true;
            }
        }
    }
    if has {
        cur.push(tok);
    }
    if !cur.is_empty() {
        cmds.push(cur);
    }
    cmds.into_iter().filter(|c| c.first().is_some_and(|t| t == "curl")).collect()
}

fn request(args: &[String]) -> Option<RequestData> {
    let mut r = RequestData::default();
    let mut method: Option<String> = None;
    let mut data: Vec<String> = vec![];
    let mut form: Vec<FormField> = vec![];
    let mut get = false;
    let mut url = String::new();
    let mut i = 1;
    let val = |i: &mut usize| -> String {
        *i += 1;
        args.get(*i).cloned().unwrap_or_default()
    };
    while i < args.len() {
        let a = args[i].as_str();
        // --flag=value
        let (flag, inline) = match a.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f, Some(v.to_string())),
            _ => (a, None),
        };
        let take = |i: &mut usize| inline.clone().unwrap_or_else(|| val(i));
        match flag {
            "-X" | "--request" => method = Some(take(&mut i).to_uppercase()),
            "-H" | "--header" => {
                let h = take(&mut i);
                if let Some((k, v)) = h.split_once(':') {
                    r.headers.push(KV::new(k.trim(), v.trim()));
                }
            }
            "-d" | "--data" | "--data-raw" | "--data-binary" | "--data-ascii" | "--json" => {
                let d = take(&mut i);
                if flag == "--json" && !r.headers.iter().any(|h| h.key.eq_ignore_ascii_case("content-type")) {
                    r.headers.push(KV::new("Content-Type", "application/json"));
                }
                data.push(d);
            }
            "--data-urlencode" => data.push(take(&mut i)),
            "-F" | "--form" | "--form-string" => {
                let f = take(&mut i);
                if let Some((k, v)) = f.split_once('=') {
                    let file = v.starts_with('@') && flag != "--form-string";
                    form.push(FormField { key: k.into(), value: v.trim_start_matches('@').into(), enabled: true, kind: if file { "file".into() } else { "text".into() }, data: String::new() });
                }
            }
            "-u" | "--user" => {
                let u = take(&mut i);
                let (user, pass) = u.split_once(':').unwrap_or((&u, ""));
                r.auth = Auth::Basic { username: user.into(), password: pass.into() };
            }
            "-b" | "--cookie" => r.headers.push(KV::new("Cookie", take(&mut i))),
            "-A" | "--user-agent" => r.headers.push(KV::new("User-Agent", take(&mut i))),
            "-e" | "--referer" => r.headers.push(KV::new("Referer", take(&mut i))),
            "--url" => url = take(&mut i),
            "-G" | "--get" => get = true,
            "-I" | "--head" => method = Some("HEAD".into()),
            // flags with a value we don't use
            "-o" | "--output" | "-m" | "--max-time" | "--connect-timeout" | "-x" | "--proxy" | "-w" | "--write-out" | "--retry" | "--cacert" | "--cert" | "--key" | "-c" | "--cookie-jar" => {
                take(&mut i);
            }
            f if f.starts_with('-') => {} // --compressed, -k, -s, -L, -v, ...
            _ => {
                if url.is_empty() {
                    url = a.to_string();
                }
            }
        }
        i += 1;
    }
    if url.is_empty() {
        return None;
    }
    if !url.contains("://") && !url.starts_with("{{") {
        url = format!("http://{url}");
    }
    if get && !data.is_empty() {
        url.push(if url.contains('?') { '&' } else { '?' });
        url.push_str(&data.join("&"));
        data.clear();
    }
    let ct = r.headers.iter().find(|h| h.key.eq_ignore_ascii_case("content-type")).map(|h| h.value.to_ascii_lowercase()).unwrap_or_default();
    r.body = if !form.is_empty() {
        r.headers.retain(|h| !h.key.eq_ignore_ascii_case("content-type"));
        Body::FormData { fields: form }
    } else if !data.is_empty() {
        let text = data.join("&");
        let trimmed = text.trim_start();
        if ct.contains("json") || ((trimmed.starts_with('{') || trimmed.starts_with('[')) && ct.is_empty()) {
            Body::Raw { text: crate::import::pretty(&text), lang: "json".into() }
        } else if ct.is_empty() || ct.contains("x-www-form-urlencoded") {
            Body::UrlEncoded { fields: crate::resolve::parse_query(&format!("?{text}")) }
        } else {
            Body::Raw { text, lang: raw_lang_from_content_type(&ct) }
        }
    } else {
        Body::None
    };
    r.method = method.unwrap_or_else(|| if r.body != Body::None { "POST".into() } else { "GET".into() });
    r.params = crate::resolve::parse_query(&url);
    r.url = url;
    r.auth = if matches!(r.auth, Auth::Basic { .. }) { r.auth } else { Auth::Inherit };
    Some(r)
}

pub fn import(text: &str) -> Result<ImportResult, String> {
    let items: Vec<ImportedItem> = tokens(text)
        .iter()
        .filter_map(|c| request(c))
        .map(|r| {
            let path = r.url.split("://").nth(1).and_then(|x| x.find('/').map(|i| x[i..].split('?').next().unwrap_or("/").to_string())).unwrap_or_else(|| "/".into());
            ImportedItem { name: format!("{} {path}", r.method), data: ItemData::Request(r), children: vec![] }
        })
        .collect();
    if items.is_empty() {
        return Err("Couldn't read a URL from this cURL command.".into());
    }
    Ok(ImportResult {
        format: "cURL",
        collections: vec![ImportedCollection { name: if items.len() == 1 { items[0].name.clone() } else { "cURL import".into() }, auth: Auth::None, items, ..Default::default() }],
        environments: vec![],
        warnings: vec![],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_chrome_curl() {
        let t = "curl 'https://api.example.com/v1/users?page=2' \\\n  -H 'authorization: Bearer abc' \\\n  -H 'content-type: application/json' \\\n  --data-raw '{\"name\":\"x\"}' \\\n  --compressed";
        let r = import(t).unwrap();
        let ItemData::Request(req) = &r.collections[0].items[0].data else { panic!() };
        assert_eq!(req.method, "POST");
        assert_eq!(req.url, "https://api.example.com/v1/users?page=2");
        assert_eq!(req.headers.len(), 2);
        assert!(matches!(&req.body, Body::Raw { lang, .. } if lang == "json"));
        assert_eq!(req.params[0].key, "page");
    }

    #[test]
    fn many_commands_and_forms() {
        let t = "curl -X DELETE http://h/a ;\ncurl -u me:pw -F file=@a.png -F note=hi http://h/b";
        let r = import(t).unwrap();
        assert_eq!(r.collections[0].items.len(), 2);
        let ItemData::Request(b) = &r.collections[0].items[1].data else { panic!() };
        assert!(matches!(&b.auth, Auth::Basic { username, .. } if username == "me"));
        assert!(matches!(&b.body, Body::FormData { fields } if fields[0].kind == "file"));
    }
}

/// The first request in a pasted cURL command (for the URL bar; keeps the UI bundle small).
pub fn first_request(text: &str) -> Option<RequestData> {
    tokens(text).iter().find_map(|args| request(args))
}
