//! Code snippets for a request, like Postman's `</>` panel: the request as it would be sent
//! (variables resolved, auth applied), in a few languages. Plain string building, no deps.
use crate::{SendBody, SendRequest};

pub const LANGS: &[(&str, &str)] = &[
    ("curl", "cURL"),
    ("fetch", "JavaScript - Fetch"),
    ("axios", "NodeJs - Axios"),
    ("python", "Python - Requests"),
    ("go", "Go - Native"),
    ("csharp", "C# - HttpClient"),
    ("httpie", "Shell - HTTPie"),
];

pub fn generate(lang: &str, r: &SendRequest) -> String {
    match lang {
        "fetch" => fetch(r),
        "axios" => axios(r),
        "python" => python(r),
        "go" => go(r),
        "csharp" => csharp(r),
        "httpie" => httpie(r),
        _ => curl(r),
    }
}

/// Single-quoted for POSIX shells.
fn sh(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// A double-quoted string literal (JSON rules work for JS, Python, Go and C# here).
fn q(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

fn content_type(r: &SendRequest) -> Option<&str> {
    r.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("content-type")).map(|(_, v)| v.as_str())
}

fn curl(r: &SendRequest) -> String {
    let mut out = format!("curl --location --request {} {}", r.method, sh(&r.url));
    for (k, v) in &r.headers {
        out += &format!(" \\\n--header {}", sh(&format!("{k}: {v}")));
    }
    match &r.body {
        SendBody::None => {}
        SendBody::Text(t) => out += &format!(" \\\n--data-raw {}", sh(t)),
        SendBody::Form(f) => {
            for (k, v) in f {
                out += &format!(" \\\n--data-urlencode {}", sh(&format!("{k}={v}")));
            }
        }
        SendBody::Multipart(f) => {
            for (k, v) in f {
                out += &format!(" \\\n--form {}", sh(&format!("{k}={v}")));
            }
        }
    }
    for f in &r.files {
        match &f.field {
            Some(k) => out += &format!(" \\\n--form {}", sh(&format!("{k}=@\"{}\"", f.file_name))),
            None => out += &format!(" \\\n--data-binary {}", sh(&format!("@{}", f.file_name))),
        }
    }
    out
}

fn httpie(r: &SendRequest) -> String {
    let mut out = String::new();
    if let SendBody::Text(t) = &r.body {
        out += &format!("printf %s {} | ", sh(t));
    }
    out += &format!("http {} {}", r.method, sh(&r.url));
    if matches!(r.body, SendBody::Form(_)) {
        out = out.replacen("http ", "http --form ", 1);
    }
    if matches!(r.body, SendBody::Multipart(_)) {
        out = out.replacen("http ", "http --multipart ", 1);
    }
    for (k, v) in &r.headers {
        out += &format!(" \\\n  {}", sh(&format!("{k}:{v}")));
    }
    if let SendBody::Form(f) | SendBody::Multipart(f) = &r.body {
        for (k, v) in f {
            out += &format!(" \\\n  {}", sh(&format!("{k}={v}")));
        }
    }
    out
}

fn js_headers(r: &SendRequest, indent: &str) -> String {
    r.headers.iter().map(|(k, v)| format!("{indent}{}: {}", q(k), q(v))).collect::<Vec<_>>().join(",\n")
}

fn fetch(r: &SendRequest) -> String {
    let mut out = String::new();
    let mut opts = vec![format!("  method: {}", q(&r.method))];
    if !r.headers.is_empty() {
        opts.push(format!("  headers: {{\n{}\n  }}", js_headers(r, "    ")));
    }
    match &r.body {
        SendBody::None => {}
        SendBody::Text(t) => opts.push(format!("  body: {}", q(t))),
        SendBody::Form(f) => {
            out += "const body = new URLSearchParams();\n";
            for (k, v) in f {
                out += &format!("body.append({}, {});\n", q(k), q(v));
            }
            out += "\n";
            opts.push("  body".into());
        }
        SendBody::Multipart(f) => {
            out += "const body = new FormData();\n";
            for (k, v) in f {
                out += &format!("body.append({}, {});\n", q(k), q(v));
            }
            out += "\n";
            opts.push("  body".into());
        }
    }
    out += &format!(
        "fetch({}, {{\n{}\n}})\n  .then((response) => response.text())\n  .then((result) => console.log(result))\n  .catch((error) => console.error(error));",
        q(&r.url),
        opts.join(",\n")
    );
    out
}

fn axios(r: &SendRequest) -> String {
    let mut out = "const axios = require('axios');\n".to_string();
    let mut cfg = vec![format!("  method: {}", q(&r.method.to_lowercase())), "  maxBodyLength: Infinity".into(), format!("  url: {}", q(&r.url))];
    if !r.headers.is_empty() {
        cfg.push(format!("  headers: {{\n{}\n  }}", js_headers(r, "    ")));
    }
    match &r.body {
        SendBody::None => {}
        SendBody::Text(t) => cfg.push(format!("  data: {}", q(t))),
        SendBody::Form(f) => {
            out += "const qs = require('qs');\n";
            let fields = f.iter().map(|(k, v)| format!("  {}: {}", q(k), q(v))).collect::<Vec<_>>().join(",\n");
            out += &format!("const data = qs.stringify({{\n{fields}\n}});\n");
            cfg.push("  data".into());
        }
        SendBody::Multipart(f) => {
            out += "const FormData = require('form-data');\nconst data = new FormData();\n";
            for (k, v) in f {
                out += &format!("data.append({}, {});\n", q(k), q(v));
            }
            cfg.push("  data".into());
        }
    }
    out += &format!(
        "\nconst config = {{\n{}\n}};\n\naxios.request(config)\n  .then((response) => console.log(JSON.stringify(response.data)))\n  .catch((error) => console.log(error));",
        cfg.join(",\n")
    );
    out
}

fn python(r: &SendRequest) -> String {
    let mut out = format!("import requests\n\nurl = {}\n\n", q(&r.url));
    let mut args = vec![q(&r.method), "url".to_string()];
    match &r.body {
        SendBody::None => {}
        SendBody::Text(t) => {
            out += &format!("payload = {}\n", q(t));
            args.push("data=payload".into());
        }
        SendBody::Form(f) => {
            let fields = f.iter().map(|(k, v)| format!("  {}: {}", q(k), q(v))).collect::<Vec<_>>().join(",\n");
            out += &format!("payload = {{\n{fields}\n}}\n");
            args.push("data=payload".into());
        }
        SendBody::Multipart(f) => {
            let fields = f.iter().map(|(k, v)| format!("  {}: (None, {})", q(k), q(v))).collect::<Vec<_>>().join(",\n");
            out += &format!("files = {{\n{fields}\n}}\n");
            args.push("files=files".into());
        }
    }
    let headers = r.headers.iter().map(|(k, v)| format!("  {}: {}", q(k), q(v))).collect::<Vec<_>>().join(",\n");
    out += &format!("headers = {{\n{headers}\n}}\n\n");
    args.insert(2, "headers=headers".into());
    out += &format!("response = requests.request({})\n\nprint(response.text)", args.join(", "));
    out.replace("headers = {\n\n}", "headers = {}")
}

fn go(r: &SendRequest) -> String {
    let mut imports = vec!["\"fmt\"", "\"io\"", "\"net/http\""];
    let mut body = String::new();
    let payload = match &r.body {
        SendBody::None => "nil".to_string(),
        SendBody::Text(t) => {
            imports.push("\"strings\"");
            body = format!("  payload := strings.NewReader({})\n\n", q(t).replace('`', "\\`"));
            "payload".into()
        }
        SendBody::Form(f) | SendBody::Multipart(f) => {
            imports.extend(["\"net/url\"", "\"strings\""]);
            body = "  form := url.Values{}\n".into();
            for (k, v) in f {
                body += &format!("  form.Add({}, {})\n", q(k), q(v));
            }
            body += "  payload := strings.NewReader(form.Encode())\n\n";
            "payload".into()
        }
    };
    imports.sort();
    let mut out = format!("package main\n\nimport (\n{}\n)\n\nfunc main() {{\n", imports.iter().map(|i| format!("  {i}")).collect::<Vec<_>>().join("\n"));
    out += &body;
    out += &format!("  req, err := http.NewRequest({}, {}, {payload})\n  if err != nil {{\n    fmt.Println(err)\n    return\n  }}\n", q(&r.method), q(&r.url));
    for (k, v) in &r.headers {
        out += &format!("  req.Header.Add({}, {})\n", q(k), q(v));
    }
    if matches!(r.body, SendBody::Form(_) | SendBody::Multipart(_)) && content_type(r).is_none() {
        out += "  req.Header.Add(\"Content-Type\", \"application/x-www-form-urlencoded\")\n";
    }
    out += "\n  res, err := http.DefaultClient.Do(req)\n  if err != nil {\n    fmt.Println(err)\n    return\n  }\n  defer res.Body.Close()\n\n  body, err := io.ReadAll(res.Body)\n  if err != nil {\n    fmt.Println(err)\n    return\n  }\n  fmt.Println(string(body))\n}";
    out
}

fn csharp(r: &SendRequest) -> String {
    let method = match r.method.as_str() {
        m @ ("GET" | "POST" | "PUT" | "DELETE" | "PATCH" | "HEAD" | "OPTIONS") => format!("HttpMethod.{}{}", &m[..1], m[1..].to_lowercase()),
        m => format!("new HttpMethod({})", q(m)),
    };
    let mut out = format!("var client = new HttpClient();\nvar request = new HttpRequestMessage({method}, {});\n", q(&r.url));
    let ct = content_type(r).unwrap_or("text/plain").split(';').next().unwrap_or("text/plain").trim().to_string();
    for (k, v) in r.headers.iter().filter(|(k, _)| !k.eq_ignore_ascii_case("content-type")) {
        out += &format!("request.Headers.Add({}, {});\n", q(k), q(v));
    }
    match &r.body {
        SendBody::None => {}
        SendBody::Text(t) => out += &format!("request.Content = new StringContent({}, null, {});\n", q(t), q(&ct)),
        SendBody::Form(f) => {
            out += "var collection = new List<KeyValuePair<string, string>>();\n";
            for (k, v) in f {
                out += &format!("collection.Add(new({}, {}));\n", q(k), q(v));
            }
            out += "request.Content = new FormUrlEncodedContent(collection);\n";
        }
        SendBody::Multipart(f) => {
            out += "var content = new MultipartFormDataContent();\n";
            for (k, v) in f {
                out += &format!("content.Add(new StringContent({}), {});\n", q(v), q(k));
            }
            out += "request.Content = content;\n";
        }
    }
    out += "var response = await client.SendAsync(request);\nresponse.EnsureSuccessStatusCode();\nConsole.WriteLine(await response.Content.ReadAsStringAsync());";
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(body: SendBody) -> SendRequest {
        SendRequest {
            method: "POST".into(),
            url: "https://api.example.com/users?x=1".into(),
            headers: vec![("Content-Type".into(), "application/json".into()), ("X-Note".into(), "it's \"ok\"".into())],
            body,
            insecure: false,
            timeout_ms: 1000,
            follow_redirects: true,
            files: vec![],
            net: Default::default(),
            sign: None,
        }
    }

    #[test]
    fn curl_quotes_for_the_shell() {
        let c = generate("curl", &req(SendBody::Text("{\"a\":\"b'c\"}".into())));
        assert!(c.starts_with("curl --location --request POST 'https://api.example.com/users?x=1'"));
        assert!(c.contains(r#"--header 'X-Note: it'\''s "ok"'"#), "{c}");
        assert!(c.contains(r#"--data-raw '{"a":"b'\''c"}'"#), "{c}");
    }

    #[test]
    fn every_language_has_url_method_headers_and_body() {
        let r = req(SendBody::Text("{\"a\":1}".into()));
        for (lang, _) in LANGS {
            let c = generate(lang, &r);
            assert!(c.contains("api.example.com/users"), "{lang}: {c}");
            assert!(c.to_lowercase().contains("post"), "{lang}: {c}");
            assert!(c.contains("X-Note"), "{lang}: {c}");
            assert!(c.contains("a") && c.contains('1'), "{lang}: {c}");
        }
    }

    #[test]
    fn forms() {
        let r = req(SendBody::Form(vec![("user".into(), "ada".into())]));
        assert!(generate("curl", &r).contains("--data-urlencode 'user=ada'"));
        assert!(generate("python", &r).contains("\"user\": \"ada\""));
        assert!(generate("fetch", &r).contains("new URLSearchParams()"));
        let m = req(SendBody::Multipart(vec![("file".into(), "x".into())]));
        assert!(generate("curl", &m).contains("--form 'file=x'"));
        assert!(generate("csharp", &m).contains("MultipartFormDataContent"));
    }

    #[test]
    fn get_without_body() {
        let mut r = req(SendBody::None);
        r.method = "GET".into();
        r.headers.clear();
        let p = generate("python", &r);
        assert!(p.contains("headers = {}") && p.contains("requests.request(\"GET\", url, headers=headers)"), "{p}");
        assert!(generate("go", &r).contains("http.NewRequest(\"GET\", \"https://api.example.com/users?x=1\", nil)"));
        assert!(generate("csharp", &r).contains("HttpMethod.Get"));
    }
}
