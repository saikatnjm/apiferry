//! Code snippets for the `</>` panel: a request written as code in many languages. cURL,
//! HTTPie, Fetch, Axios, Python, Go and C# come from `apiferry_core::snippet` (shared with the
//! web app); wget, Rust, Java, PHP and PowerShell are written here. Plain string building, with
//! each language's own quoting rules.
use apiferry_core::resolve::{build_request, var_names, Vars};
use apiferry_core::{Auth, RequestData, SendBody, SendRequest};

/// (id, label) of every language, in menu order.
pub const LANGS: &[(&str, &str)] = &[
    ("curl", "cURL"),
    ("wget", "Shell - wget"),
    ("httpie", "Shell - HTTPie"),
    ("fetch", "JavaScript - Fetch"),
    ("axios", "NodeJs - Axios"),
    ("python", "Python - Requests"),
    ("go", "Go - Native"),
    ("rust", "Rust - reqwest"),
    ("java", "Java - OkHttp"),
    ("csharp", "C# - HttpClient"),
    ("php", "PHP - cURL"),
    ("powershell", "PowerShell - RestMethod"),
];

/// The label of a language id ("cURL" for unknown ids).
pub fn label(id: &str) -> &'static str {
    LANGS.iter().find(|l| l.0 == id).map(|l| l.1).unwrap_or("cURL")
}

/// The request as code.
pub fn generate(lang: &str, r: &SendRequest) -> String {
    match lang {
        "wget" => wget(r),
        "rust" => rust(r),
        "java" => java(r),
        "php" => php(r),
        "powershell" => powershell(r),
        other => apiferry_core::snippet::generate(other, r),
    }
}

/// The request a snippet shows: variables filled in from `vars`, or (None) kept as
/// `{{name}}`. Headers the app adds by itself (User-Agent, Accept) are left out.
pub fn snippet_request(draft: &RequestData, auth: &Auth, vars: Option<&Vars>) -> SendRequest {
    let keep;
    let vars = match vars {
        Some(v) => v,
        None => {
            let mut v = Vars::new(None, &[]);
            let text = serde_json::to_string(draft).unwrap_or_default() + &serde_json::to_string(auth).unwrap_or_default();
            for n in var_names(&text) {
                if !n.starts_with('$') {
                    v.set(&n, &format!("{{{{{n}}}}}"));
                }
            }
            keep = v;
            &keep
        }
    };
    let mut r = build_request(draft, auth, vars);
    let own = |n: &str| draft.headers.iter().any(|h| h.enabled && h.key.trim().eq_ignore_ascii_case(n));
    r.headers.retain(|(k, _)| {
        !(k.eq_ignore_ascii_case("user-agent") && !own("user-agent") || k.eq_ignore_ascii_case("accept") && !own("accept"))
    });
    // {{vars}} kept as they are: undo the URL encoding of the braces and the added scheme
    r.url = r.url.replace("%7B%7B", "{{").replace("%7D%7D", "}}");
    if draft.url.trim_start().starts_with("{{") {
        if let Some(rest) = r.url.strip_prefix("http://{{") {
            r.url = format!("{{{{{rest}");
        }
    }
    r
}

// ---------- quoting ----------

/// Single-quoted for POSIX shells.
fn sh(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// A double-quoted literal with JSON escapes (valid in Java).
fn dq(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

/// A Rust string literal.
fn rs(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A PHP single-quoted string.
fn php_q(s: &str) -> String {
    format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"))
}

/// A PowerShell single-quoted string (a quote is written twice; nothing else is special).
fn ps(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// A form body, URL-encoded as browsers send it.
fn form_encoded(f: &[(String, String)]) -> String {
    let enc = |s: &str| -> String {
        s.bytes()
            .map(|b| match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => (b as char).to_string(),
                b' ' => "+".to_string(),
                _ => format!("%{b:02X}"),
            })
            .collect()
    };
    f.iter()
        .map(|(k, v)| format!("{}={}", enc(k), enc(v)))
        .collect::<Vec<_>>()
        .join("&")
}

fn content_type(r: &SendRequest) -> Option<&str> {
    r.headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
        .map(|(_, v)| v.as_str())
}

/// The file sent as the whole body (binary body), if any.
fn body_file(r: &SendRequest) -> Option<&str> {
    r.files.iter().find(|f| f.field.is_none()).map(|f| f.file_name.as_str())
}

// ---------- languages ----------

fn wget(r: &SendRequest) -> String {
    let mut out = format!("wget --no-check-certificate --quiet \\\n  --method {} \\\n  --timeout=0", r.method);
    for (k, v) in &r.headers {
        out += &format!(" \\\n  --header {}", sh(&format!("{k}: {v}")));
    }
    match &r.body {
        SendBody::None => {}
        SendBody::Text(t) => out += &format!(" \\\n  --body-data {}", sh(t)),
        SendBody::Form(f) => out += &format!(" \\\n  --body-data {}", sh(&form_encoded(f))),
        SendBody::Multipart(f) => {
            out = format!("# wget can't send form-data: the fields go URL-encoded\n{out}");
            out += &format!(" \\\n  --body-data {}", sh(&form_encoded(f)));
        }
    }
    if let Some(name) = body_file(r) {
        out += &format!(" \\\n  --body-file={}", sh(name));
    }
    out + &format!(" \\\n   -O - {}", sh(&r.url))
}

fn rust(r: &SendRequest) -> String {
    let method = match r.method.as_str() {
        m @ ("GET" | "POST" | "PUT" | "DELETE" | "PATCH" | "HEAD" | "OPTIONS") => format!("reqwest::Method::{m}"),
        m => format!("reqwest::Method::from_bytes({}.as_bytes())?", rs(m)),
    };
    let mut out = String::from(
        "#[tokio::main]\nasync fn main() -> Result<(), Box<dyn std::error::Error>> {\n    let client = reqwest::Client::builder().build()?;\n\n",
    );
    match &r.body {
        SendBody::Multipart(f) => {
            out += "    let form = reqwest::multipart::Form::new()";
            for (k, v) in f {
                out += &format!("\n        .text({}, {})", rs(k), rs(v));
            }
            out += ";\n\n";
        }
        SendBody::Text(t) => out += &format!("    let data = {};\n\n", rs(t)),
        _ => {}
    }
    out += &format!("    let request = client.request({method}, {})", rs(&r.url));
    for (k, v) in &r.headers {
        out += &format!("\n        .header({}, {})", rs(k), rs(v));
    }
    match &r.body {
        SendBody::None => {}
        SendBody::Text(_) => out += "\n        .body(data)",
        SendBody::Form(f) => {
            let pairs: Vec<String> = f.iter().map(|(k, v)| format!("({}, {})", rs(k), rs(v))).collect();
            out += &format!("\n        .form(&[{}])", pairs.join(", "));
        }
        SendBody::Multipart(_) => out += "\n        .multipart(form)",
    }
    if let Some(name) = body_file(r) {
        out += &format!("\n        .body(std::fs::read({})?)", rs(name));
    }
    out + ";\n\n    let response = request.send().await?;\n    let body = response.text().await?;\n    println!(\"{}\", body);\n\n    Ok(())\n}"
}

fn java(r: &SendRequest) -> String {
    let mut out = String::from("OkHttpClient client = new OkHttpClient().newBuilder()\n  .build();\n");
    let needs_body = !matches!(r.method.as_str(), "GET" | "HEAD");
    let ct = content_type(r).unwrap_or("text/plain");
    let body = match &r.body {
        SendBody::Text(t) => {
            out += &format!("MediaType mediaType = MediaType.parse({});\n", dq(ct));
            out += &format!("RequestBody body = RequestBody.create(mediaType, {});\n", dq(t));
            "body"
        }
        SendBody::Form(f) => {
            out += "RequestBody body = new FormBody.Builder()\n";
            for (k, v) in f {
                out += &format!("  .add({}, {})\n", dq(k), dq(v));
            }
            out += "  .build();\n";
            "body"
        }
        SendBody::Multipart(f) => {
            out += "RequestBody body = new MultipartBody.Builder().setType(MultipartBody.FORM)\n";
            for (k, v) in f {
                out += &format!("  .addFormDataPart({}, {})\n", dq(k), dq(v));
            }
            for file in r.files.iter().filter(|x| x.field.is_some()) {
                let k = file.field.as_deref().unwrap_or_default();
                out += &format!(
                    "  .addFormDataPart({}, {}, RequestBody.create(MediaType.parse(\"application/octet-stream\"), new File({})))\n",
                    dq(k),
                    dq(&file.file_name),
                    dq(&file.file_name)
                );
            }
            out += "  .build();\n";
            "body"
        }
        SendBody::None if needs_body => {
            out += &format!("MediaType mediaType = MediaType.parse({});\n", dq(ct));
            match body_file(r) {
                Some(name) => out += &format!("RequestBody body = RequestBody.create(mediaType, new File({}));\n", dq(name)),
                None => out += "RequestBody body = RequestBody.create(mediaType, \"\");\n",
            }
            "body"
        }
        SendBody::None => "null",
    };
    out += &format!(
        "Request request = new Request.Builder()\n  .url({})\n  .method({}, {body})\n",
        dq(&r.url),
        dq(&r.method)
    );
    for (k, v) in &r.headers {
        out += &format!("  .addHeader({}, {})\n", dq(k), dq(v));
    }
    out + "  .build();\nResponse response = client.newCall(request).execute();"
}

fn php(r: &SendRequest) -> String {
    let mut opts = vec![
        format!("CURLOPT_URL => {}", php_q(&r.url)),
        "CURLOPT_RETURNTRANSFER => true".into(),
        "CURLOPT_ENCODING => ''".into(),
        "CURLOPT_MAXREDIRS => 10".into(),
        "CURLOPT_TIMEOUT => 0".into(),
        "CURLOPT_FOLLOWLOCATION => true".into(),
        "CURLOPT_HTTP_VERSION => CURL_HTTP_VERSION_1_1".into(),
        format!("CURLOPT_CUSTOMREQUEST => {}", php_q(&r.method)),
    ];
    match &r.body {
        SendBody::None => {
            if let Some(name) = body_file(r) {
                opts.push(format!("CURLOPT_POSTFIELDS => file_get_contents({})", php_q(name)));
            }
        }
        SendBody::Text(t) => opts.push(format!("CURLOPT_POSTFIELDS => {}", php_q(t))),
        SendBody::Form(f) => opts.push(format!("CURLOPT_POSTFIELDS => {}", php_q(&form_encoded(f)))),
        SendBody::Multipart(f) => {
            let mut fields: Vec<String> = f.iter().map(|(k, v)| format!("{} => {}", php_q(k), php_q(v))).collect();
            for file in r.files.iter() {
                if let Some(k) = &file.field {
                    fields.push(format!("{} => new CURLFILE({})", php_q(k), php_q(&file.file_name)));
                }
            }
            opts.push(format!("CURLOPT_POSTFIELDS => array({})", fields.join(", ")));
        }
    }
    if !r.headers.is_empty() {
        let hs: Vec<String> = r
            .headers
            .iter()
            .map(|(k, v)| format!("    {}", php_q(&format!("{k}: {v}"))))
            .collect();
        opts.push(format!("CURLOPT_HTTPHEADER => array(\n{}\n  )", hs.join(",\n")));
    }
    format!(
        "<?php\n\n$curl = curl_init();\n\ncurl_setopt_array($curl, array(\n  {},\n));\n\n$response = curl_exec($curl);\n\ncurl_close($curl);\necho $response;\n",
        opts.join(",\n  ")
    )
}

fn powershell(r: &SendRequest) -> String {
    let mut out = String::new();
    let mut args = vec![ps(&r.url), format!("-Method {}", ps(&r.method))];
    let headers: Vec<&(String, String)> = r.headers.iter().filter(|(k, _)| !k.eq_ignore_ascii_case("content-type")).collect();
    if !headers.is_empty() {
        out += "$headers = New-Object \"System.Collections.Generic.Dictionary[[String],[String]]\"\n";
        for (k, v) in headers {
            out += &format!("$headers.Add({}, {})\n", ps(k), ps(v));
        }
        out += "\n";
        args.push("-Headers $headers".into());
    }
    if let Some(ct) = content_type(r) {
        args.push(format!("-ContentType {}", ps(ct)));
    }
    match &r.body {
        SendBody::None => {
            if let Some(name) = body_file(r) {
                args.push(format!("-InFile {}", ps(name)));
            }
        }
        SendBody::Text(t) => {
            out += &format!("$body = {}\n\n", ps(t));
            args.push("-Body $body".into());
        }
        SendBody::Form(f) => {
            out += &format!("$body = {}\n\n", ps(&form_encoded(f)));
            if content_type(r).is_none() {
                args.push("-ContentType 'application/x-www-form-urlencoded'".into());
            }
            args.push("-Body $body".into());
        }
        SendBody::Multipart(f) => {
            out += "$form = @{\n";
            for (k, v) in f {
                out += &format!("    {} = {}\n", ps(k), ps(v));
            }
            for file in r.files.iter() {
                if let Some(k) = &file.field {
                    out += &format!("    {} = Get-Item -Path {}\n", ps(k), ps(&file.file_name));
                }
            }
            out += "}\n\n";
            args.push("-Form $form".into());
        }
    }
    out + &format!("$response = Invoke-RestMethod {}\n$response | ConvertTo-Json", args.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use apiferry_core::{Body, KV};

    fn req(body: SendBody) -> SendRequest {
        SendRequest {
            method: "POST".into(),
            url: "https://api.example.test/it's?q=1".into(),
            headers: vec![("X-Note".into(), "say \"hi\" it's".into())],
            body,
            ..Default::default()
        }
    }

    #[test]
    fn every_language_writes_the_url() {
        let r = req(SendBody::Text("{\"a\":1}".into()));
        for (id, _) in LANGS {
            let code = generate(id, &r);
            assert!(code.contains("api.example.test"), "{id}: {code}");
        }
    }

    #[test]
    fn shell_quotes_survive() {
        let code = generate("wget", &req(SendBody::Text("it's".into())));
        assert!(code.contains(r"--body-data 'it'\''s'"), "{code}");
        assert!(code.contains(r"-O - 'https://api.example.test/it'\''s?q=1'"), "{code}");
    }

    #[test]
    fn rust_escapes_quotes_and_controls() {
        assert_eq!(rs("a\"b\\c\nd\u{1}"), "\"a\\\"b\\\\c\\nd\\u{1}\"");
        let code = generate("rust", &req(SendBody::Form(vec![("k".into(), "v w".into())])));
        assert!(code.contains(".form(&[(\"k\", \"v w\")])"), "{code}");
        assert!(code.contains("reqwest::Method::POST"));
    }

    #[test]
    fn php_and_powershell_quotes() {
        assert_eq!(php_q(r"it's \ok"), r"'it\'s \\ok'");
        assert_eq!(ps("it's"), "'it''s'");
        let code = generate("php", &req(SendBody::Form(vec![("a b".into(), "1&2".into())])));
        assert!(code.contains("CURLOPT_POSTFIELDS => 'a+b=1%262'"), "{code}");
        assert!(code.contains("'X-Note: say \"hi\" it\\'s'"), "{code}");
        let code = generate("powershell", &req(SendBody::Text("x".into())));
        assert!(code.contains("$headers.Add('X-Note', 'say \"hi\" it''s')"), "{code}");
        assert!(code.contains("-Method 'POST'"));
    }

    #[test]
    fn java_bodies() {
        let code = generate("java", &req(SendBody::Multipart(vec![("f".into(), "v".into())])));
        assert!(code.contains(".addFormDataPart(\"f\", \"v\")"), "{code}");
        let get = SendRequest {
            method: "GET".into(),
            url: "http://x.test".into(),
            ..Default::default()
        };
        assert!(generate("java", &get).contains(".method(\"GET\", null)"));
        let empty_post = SendRequest {
            method: "POST".into(),
            ..get
        };
        assert!(generate("java", &empty_post).contains("RequestBody.create(mediaType, \"\")"));
    }

    #[test]
    fn variables_can_stay() {
        let draft = RequestData {
            url: "{{base}}/users/{{id}}?q={{q}}".into(),
            headers: vec![KV::new("X-Key", "{{key}}")],
            body: Body::Raw {
                text: "{\"n\":\"{{name}}\"}".into(),
                lang: "json".into(),
            },
            ..Default::default()
        };
        let kept = snippet_request(&draft, &Auth::None, None);
        assert_eq!(kept.url, "{{base}}/users/{{id}}?q={{q}}");
        assert!(kept.headers.iter().any(|(k, v)| k == "X-Key" && v == "{{key}}"));
        assert!(!kept.headers.iter().any(|(k, _)| k == "User-Agent"));
        assert_eq!(kept.body, SendBody::Text("{\"n\":\"{{name}}\"}".into()));
        let env = [KV::new("base", "https://h.test"), KV::new("id", "7"), KV::new("q", "a b")];
        let vars = Vars::new(Some(&env), &[]);
        let filled = snippet_request(&draft, &Auth::None, Some(&vars));
        assert_eq!(filled.url, "https://h.test/users/7?q=a%20b");
    }

    #[test]
    fn labels() {
        assert_eq!(label("rust"), "Rust - reqwest");
        assert_eq!(label("nope"), "cURL");
    }
}
