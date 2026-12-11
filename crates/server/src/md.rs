//! A small Markdown renderer for descriptions on the documentation pages: headings, paragraphs,
//! lists, fenced code, quotes, **bold**, *italic*, `code` and links. Everything is escaped first,
//! so no HTML from a description reaches the page; links are only http(s), mailto and #anchors.

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Inline marks in one escaped line.
fn inline(text: &str) -> String {
    let t = esc(text);
    let mut out = String::new();
    let mut rest = t.as_str();
    while !rest.is_empty() {
        // `code`: nothing inside is formatted
        if let Some(r) = rest.strip_prefix('`') {
            if let Some(end) = r.find('`') {
                out += &format!("<code>{}</code>", &r[..end]);
                rest = &r[end + 1..];
                continue;
            }
        }
        // [text](url)
        if let Some(r) = rest.strip_prefix('[') {
            if let Some(close) = r.find("](") {
                if let Some(end) = r[close + 2..].find(')') {
                    let (label, url) = (&r[..close], &r[close + 2..close + 2 + end]);
                    let lower = url.to_ascii_lowercase();
                    if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:") || url.starts_with('#') {
                        out += &format!("<a href=\"{url}\" rel=\"noopener nofollow\">{}</a>", inline_marks(label));
                        rest = &r[close + 3 + end..];
                        continue;
                    }
                }
            }
        }
        let n = rest.find(['`', '[']).map(|i| i.max(1)).unwrap_or(rest.len());
        out += &inline_marks(&rest[..n]);
        rest = &rest[n..];
    }
    out
}

/// **bold**, __bold__, *italic*, _italic_ in already-escaped text.
fn inline_marks(t: &str) -> String {
    let mut s = t.to_string();
    for (mark, tag) in [("**", "strong"), ("__", "strong"), ("*", "em"), ("_", "em")] {
        let mut out = String::new();
        let mut rest = s.as_str();
        while let Some(a) = rest.find(mark) {
            let after = &rest[a + mark.len()..];
            // `_` inside words (snake_case) is not emphasis
            let word_before = mark == "_" && rest[..a].chars().last().is_some_and(|c| c.is_alphanumeric());
            match after.find(mark) {
                Some(b) if b > 0 && !word_before && !after.starts_with(' ') => {
                    out += &rest[..a];
                    out += &format!("<{tag}>{}</{tag}>", &after[..b]);
                    rest = &after[b + mark.len()..];
                }
                _ => {
                    out += &rest[..a + mark.len()];
                    rest = after;
                }
            }
        }
        out += rest;
        s = out;
    }
    s
}

fn list_item(line: &str) -> Option<(bool, &str)> {
    let l = line.trim_start();
    for p in ["- ", "* ", "+ "] {
        if let Some(r) = l.strip_prefix(p) {
            return Some((false, r));
        }
    }
    let digits = l.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 {
        if let Some(r) = l[digits..].strip_prefix(". ").or_else(|| l[digits..].strip_prefix(") ")) {
            return Some((true, r));
        }
    }
    None
}

pub fn render(src: &str) -> String {
    let mut out = String::new();
    let mut para: Vec<&str> = Vec::new();
    let mut list: Option<bool> = None;
    let mut lines = src.lines().peekable();
    let flush = |para: &mut Vec<&str>, out: &mut String| {
        if !para.is_empty() {
            *out += &format!("<p>{}</p>", para.iter().map(|l| inline(l.trim())).collect::<Vec<_>>().join("<br>"));
            para.clear();
        }
    };
    let close_list = |list: &mut Option<bool>, out: &mut String| {
        if let Some(ordered) = list.take() {
            *out += if ordered { "</ol>" } else { "</ul>" };
        }
    };
    while let Some(line) = lines.next() {
        let t = line.trim();
        if let Some(lang) = t.strip_prefix("```") {
            flush(&mut para, &mut out);
            close_list(&mut list, &mut out);
            let mut code = Vec::new();
            for l in lines.by_ref() {
                if l.trim_start().starts_with("```") {
                    break;
                }
                code.push(l);
            }
            let _ = lang;
            out += &format!("<pre>{}</pre>", esc(&code.join("\n")));
            continue;
        }
        if t.is_empty() {
            flush(&mut para, &mut out);
            close_list(&mut list, &mut out);
            continue;
        }
        let hashes = t.chars().take_while(|&c| c == '#').count();
        if (1..=6).contains(&hashes) && t[hashes..].starts_with(' ') {
            flush(&mut para, &mut out);
            close_list(&mut list, &mut out);
            // the page's own headings are h1-h3: description headings start at h4
            let h = (hashes + 3).min(6);
            out += &format!("<h{h}>{}</h{h}>", inline(t[hashes..].trim()));
            continue;
        }
        if let Some(q) = t.strip_prefix('>') {
            flush(&mut para, &mut out);
            close_list(&mut list, &mut out);
            out += &format!("<blockquote>{}</blockquote>", inline(q.trim()));
            continue;
        }
        if let Some((ordered, item)) = list_item(line) {
            flush(&mut para, &mut out);
            if list != Some(ordered) {
                close_list(&mut list, &mut out);
                out += if ordered { "<ol>" } else { "<ul>" };
                list = Some(ordered);
            }
            out += &format!("<li>{}</li>", inline(item.trim()));
            continue;
        }
        close_list(&mut list, &mut out);
        para.push(line);
    }
    flush(&mut para, &mut out);
    close_list(&mut list, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::render;

    #[test]
    fn blocks_and_marks() {
        let h = render("# Users\n\nGet **one** user by `id`, see [docs](https://example.com).\n\n- a\n- b\n\n1. x\n\n```\n<b>\n```");
        assert_eq!(
            h,
            "<h4>Users</h4><p>Get <strong>one</strong> user by <code>id</code>, see <a href=\"https://example.com\" rel=\"noopener nofollow\">docs</a>.</p><ul><li>a</li><li>b</li></ul><ol><li>x</li></ol><pre>&lt;b&gt;</pre>"
        );
    }

    #[test]
    fn nothing_unsafe_gets_through() {
        let h = render("<script>alert(1)</script> [x](javascript:alert(1)) <img src=x onerror=y>");
        assert!(!h.contains("<script") && !h.contains("<img") && !h.contains("href=\"javascript"), "{h}");
        assert_eq!(render("snake_case_name and *it*"), "<p>snake_case_name and <em>it</em></p>");
    }
}
