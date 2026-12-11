//! Pure text logic with no egui in it: hand-rolled tokenizers (JSON, JS, XML/HTML, GraphQL), the
//! `{{variable}}` scanner, bracket matching, JSON beautify/minify, find, and `{{` autocomplete queries.
//! Everything here works on byte offsets into the original `&str` and is unit tested.
use std::collections::HashMap;

/// Languages the code editor can highlight.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lang {
    Json,
    Js,
    Xml,
    Html,
    GraphQl,
    Text,
}

impl Lang {
    /// Human name shown in the editor bar.
    pub fn label(self) -> &'static str {
        match self {
            Lang::Json => "JSON",
            Lang::Js => "JavaScript",
            Lang::Xml => "XML",
            Lang::Html => "HTML",
            Lang::GraphQl => "GraphQL",
            Lang::Text => "Text",
        }
    }
}

/// Token classes. `VarOk` / `VarBad` are `{{variable}}` chips (defined / undefined).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tok {
    Plain,
    Key,
    Str,
    Num,
    Kw,
    Punct,
    Comment,
    Tag,
    Attr,
    Func,
    Type,
    VarOk,
    VarBad,
}

/// `(start, end, token)`: byte range into the source text. A tokenised text is fully covered
/// (gaps are `Tok::Plain`), in order, with no overlaps.
pub type Span = (usize, usize, Tok);

struct Out {
    v: Vec<Span>,
    pos: usize,
}

impl Out {
    fn new() -> Self {
        Out { v: Vec::new(), pos: 0 }
    }
    fn add(&mut self, s: usize, e: usize, t: Tok) {
        if e <= s {
            return;
        }
        if let Some(last) = self.v.last_mut() {
            if last.2 == t && last.1 == s {
                last.1 = e;
                return;
            }
        }
        self.v.push((s, e, t));
    }
    fn push(&mut self, s: usize, e: usize, t: Tok) {
        if s > self.pos {
            self.add(self.pos, s, Tok::Plain);
        }
        self.add(s, e, t);
        self.pos = e;
    }
    fn finish(mut self, len: usize) -> Vec<Span> {
        if self.pos < len {
            self.add(self.pos, len, Tok::Plain);
        }
        self.v
    }
}

/// Length in bytes of the char starting at `i` (always >= 1, never past the end).
fn char_len(b: &[u8], i: usize) -> usize {
    let c = b[i];
    let n = if c < 0x80 {
        1
    } else if c >= 0xF0 {
        4
    } else if c >= 0xE0 {
        3
    } else {
        2
    };
    n.min(b.len() - i)
}

/// End of a quoted string that starts at `i` (the opening quote). Returns `(end, closed)`.
/// A backslash skips the next byte. Unless `multiline`, an unescaped newline ends the string unclosed.
fn scan_str(b: &[u8], i: usize, quote: u8, multiline: bool) -> (usize, bool) {
    let mut j = i + 1;
    while j < b.len() {
        match b[j] {
            b'\\' => j += 2,
            c if c == quote => return (j + 1, true),
            b'\n' if !multiline => return (j, false),
            _ => j += 1,
        }
    }
    (b.len(), false)
}

/// End of a number starting at `i` (digits, hex/bin/oct, fraction, exponent, `_` separators, bigint `n`).
fn scan_number(b: &[u8], i: usize) -> usize {
    let mut j = i;
    if b[j] == b'-' {
        j += 1;
    }
    if j + 1 < b.len() && b[j] == b'0' && matches!(b[j + 1], b'x' | b'X' | b'b' | b'B' | b'o' | b'O') {
        j += 2;
        while j < b.len() && (b[j].is_ascii_hexdigit() || b[j] == b'_') {
            j += 1;
        }
        return j;
    }
    while j < b.len() && (b[j].is_ascii_digit() || b[j] == b'_') {
        j += 1;
    }
    if j + 1 < b.len() && b[j] == b'.' && b[j + 1].is_ascii_digit() {
        j += 1;
        while j < b.len() && (b[j].is_ascii_digit() || b[j] == b'_') {
            j += 1;
        }
    }
    if j < b.len() && matches!(b[j], b'e' | b'E') {
        let mut k = j + 1;
        if k < b.len() && matches!(b[k], b'+' | b'-') {
            k += 1;
        }
        if k < b.len() && b[k].is_ascii_digit() {
            while k < b.len() && b[k].is_ascii_digit() {
                k += 1;
            }
            j = k;
        }
    }
    if j < b.len() && b[j] == b'n' {
        j += 1;
    }
    j
}

fn is_ident_start(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_' || c == b'$' || c >= 0x80
}
fn is_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'$' || c >= 0x80
}
fn eol(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && b[i] != b'\n' {
        i += 1;
    }
    i
}
fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\r' | b'\n') {
        i += 1;
    }
    i
}

/// Tokenise `text` for `lang`. Always returns spans covering the whole text.
pub fn tokenize(lang: Lang, text: &str) -> Vec<Span> {
    match lang {
        Lang::Json => tok_json(text),
        Lang::Js => tok_js(text),
        Lang::Xml | Lang::Html => tok_xml(text),
        Lang::GraphQl => tok_gql(text),
        Lang::Text => {
            if text.is_empty() {
                vec![]
            } else {
                vec![(0, text.len(), Tok::Plain)]
            }
        }
    }
}

fn tok_json(s: &str) -> Vec<Span> {
    let b = s.as_bytes();
    let mut o = Out::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'"' => {
                let (e, closed) = scan_str(b, i, b'"', false);
                let j = skip_ws(b, e);
                let key = closed && j < b.len() && b[j] == b':';
                o.push(i, e, if key { Tok::Key } else { Tok::Str });
                i = e;
            }
            b'/' if b.get(i + 1) == Some(&b'/') => {
                let e = eol(b, i);
                o.push(i, e, Tok::Comment);
                i = e;
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                let e = s[i + 2..].find("*/").map(|p| i + 2 + p + 2).unwrap_or(b.len());
                o.push(i, e, Tok::Comment);
                i = e;
            }
            b'-' if b.get(i + 1).is_some_and(|c| c.is_ascii_digit()) => {
                let e = scan_number(b, i);
                o.push(i, e, Tok::Num);
                i = e;
            }
            b'0'..=b'9' => {
                let e = scan_number(b, i);
                o.push(i, e, Tok::Num);
                i = e;
            }
            c if c.is_ascii_alphabetic() => {
                let mut e = i;
                while e < b.len() && b[e].is_ascii_alphanumeric() {
                    e += 1;
                }
                if matches!(&s[i..e], "true" | "false" | "null") {
                    o.push(i, e, Tok::Kw);
                }
                i = e;
            }
            b'{' | b'}' | b'[' | b']' | b',' | b':' => {
                o.push(i, i + 1, Tok::Punct);
                i += 1;
            }
            _ => i += char_len(b, i),
        }
    }
    o.finish(b.len())
}

const JS_KW: &[&str] = &[
    "const",
    "let",
    "var",
    "function",
    "return",
    "if",
    "else",
    "for",
    "while",
    "do",
    "switch",
    "case",
    "break",
    "continue",
    "default",
    "new",
    "delete",
    "typeof",
    "instanceof",
    "in",
    "of",
    "this",
    "class",
    "extends",
    "super",
    "import",
    "export",
    "from",
    "as",
    "try",
    "catch",
    "finally",
    "throw",
    "async",
    "await",
    "yield",
    "true",
    "false",
    "null",
    "undefined",
    "void",
    "static",
    "get",
    "set",
];

fn tok_js(s: &str) -> Vec<Span> {
    let b = s.as_bytes();
    let mut o = Out::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        match c {
            b'/' if b.get(i + 1) == Some(&b'/') => {
                let e = eol(b, i);
                o.push(i, e, Tok::Comment);
                i = e;
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                let e = s[i + 2..].find("*/").map(|p| i + 2 + p + 2).unwrap_or(b.len());
                o.push(i, e, Tok::Comment);
                i = e;
            }
            b'"' | b'\'' | b'`' => {
                let (e, _) = scan_str(b, i, c, c == b'`');
                o.push(i, e, Tok::Str);
                i = e;
            }
            b'0'..=b'9' => {
                let e = scan_number(b, i);
                o.push(i, e, Tok::Num);
                i = e;
            }
            b'.' if b.get(i + 1).is_some_and(|d| d.is_ascii_digit()) => {
                let e = scan_number(b, i + 1);
                o.push(i, e, Tok::Num);
                i = e;
            }
            c if is_ident_start(c) => {
                let mut e = i;
                while e < b.len() && is_ident(b[e]) {
                    e += 1;
                }
                let w = &s[i..e];
                let after = skip_inline_ws(b, e);
                let tok = if JS_KW.contains(&w) {
                    Tok::Kw
                } else if after < b.len() && b[after] == b'(' {
                    Tok::Func
                } else if w.as_bytes()[0].is_ascii_uppercase() {
                    Tok::Type
                } else {
                    Tok::Plain
                };
                o.push(i, e, tok);
                i = e;
            }
            c if c.is_ascii_punctuation() => {
                o.push(i, i + 1, Tok::Punct);
                i += 1;
            }
            _ => i += char_len(b, i),
        }
    }
    o.finish(b.len())
}

fn skip_inline_ws(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && matches!(b[i], b' ' | b'\t') {
        i += 1;
    }
    i
}

fn tok_xml(s: &str) -> Vec<Span> {
    let b = s.as_bytes();
    let mut o = Out::new();
    let mut i = 0;
    while i < b.len() {
        if s[i..].starts_with("<!--") {
            let e = s[i + 4..].find("-->").map(|p| i + 4 + p + 3).unwrap_or(b.len());
            o.push(i, e, Tok::Comment);
            i = e;
        } else if s[i..].starts_with("<![CDATA[") {
            let e = s[i..].find("]]>").map(|p| i + p + 3).unwrap_or(b.len());
            o.push(i, e, Tok::Str);
            i = e;
        } else if b[i] == b'<'
            && b.get(i + 1)
                .is_some_and(|c| c.is_ascii_alphabetic() || matches!(c, b'/' | b'?' | b'!' | b'_'))
        {
            let mut j = i + 1;
            if matches!(b[j], b'/' | b'?' | b'!') {
                j += 1;
            }
            while j < b.len() && (b[j].is_ascii_alphanumeric() || matches!(b[j], b':' | b'_' | b'.' | b'-')) {
                j += 1;
            }
            o.push(i, j, Tok::Tag);
            // attributes up to the closing '>'
            while j < b.len() {
                let c = b[j];
                if c == b'>' {
                    o.push(j, j + 1, Tok::Tag);
                    j += 1;
                    break;
                } else if (c == b'/' || c == b'?') && b.get(j + 1) == Some(&b'>') {
                    o.push(j, j + 2, Tok::Tag);
                    j += 2;
                    break;
                } else if c == b'"' || c == b'\'' {
                    let (e, _) = scan_str(b, j, c, true);
                    o.push(j, e, Tok::Str);
                    j = e;
                } else if c == b'=' {
                    o.push(j, j + 1, Tok::Punct);
                    j += 1;
                } else if c.is_ascii_alphabetic() || matches!(c, b'_' | b':' | b'@') {
                    let mut e = j;
                    while e < b.len() && (b[e].is_ascii_alphanumeric() || matches!(b[e], b':' | b'_' | b'.' | b'-' | b'@')) {
                        e += 1;
                    }
                    o.push(j, e, Tok::Attr);
                    j = e;
                } else {
                    j += char_len(b, j);
                }
            }
            i = j;
        } else if b[i] == b'&' {
            let end = s[i..].bytes().take(12).position(|c| c == b';');
            match end {
                Some(p) if p > 1 && s[i + 1..i + p].bytes().all(|c| c.is_ascii_alphanumeric() || c == b'#') => {
                    o.push(i, i + p + 1, Tok::Kw);
                    i += p + 1;
                }
                _ => i += 1,
            }
        } else {
            // plain text: jump to the next '<' or '&'
            let step = b[i + 1..]
                .iter()
                .position(|&c| c == b'<' || c == b'&')
                .map(|p| p + 1)
                .unwrap_or(b.len() - i);
            i += step;
        }
    }
    o.finish(b.len())
}

const GQL_KW: &[&str] = &[
    "query",
    "mutation",
    "subscription",
    "fragment",
    "on",
    "type",
    "input",
    "enum",
    "interface",
    "union",
    "scalar",
    "schema",
    "extend",
    "directive",
    "implements",
    "repeatable",
    "true",
    "false",
    "null",
];

fn tok_gql(s: &str) -> Vec<Span> {
    let b = s.as_bytes();
    let mut o = Out::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        match c {
            b'#' => {
                let e = eol(b, i);
                o.push(i, e, Tok::Comment);
                i = e;
            }
            b'"' if s[i..].starts_with("\"\"\"") => {
                let e = s[i + 3..].find("\"\"\"").map(|p| i + 3 + p + 3).unwrap_or(b.len());
                o.push(i, e, Tok::Str);
                i = e;
            }
            b'"' => {
                let (e, _) = scan_str(b, i, b'"', false);
                o.push(i, e, Tok::Str);
                i = e;
            }
            b'-' if b.get(i + 1).is_some_and(|d| d.is_ascii_digit()) => {
                let e = scan_number(b, i);
                o.push(i, e, Tok::Num);
                i = e;
            }
            b'0'..=b'9' => {
                let e = scan_number(b, i);
                o.push(i, e, Tok::Num);
                i = e;
            }
            b'$' | b'@' => {
                let mut e = i + 1;
                while e < b.len() && is_ident(b[e]) && b[e] != b'$' {
                    e += 1;
                }
                o.push(i, e, if c == b'$' { Tok::Attr } else { Tok::Func });
                i = e.max(i + 1);
            }
            b'.' if s[i..].starts_with("...") => {
                o.push(i, i + 3, Tok::Punct);
                i += 3;
            }
            c if c.is_ascii_alphabetic() || c == b'_' => {
                let mut e = i;
                while e < b.len() && (b[e].is_ascii_alphanumeric() || b[e] == b'_') {
                    e += 1;
                }
                let w = &s[i..e];
                let j = skip_ws(b, e);
                let tok = if GQL_KW.contains(&w) {
                    Tok::Kw
                } else if j < b.len() && b[j] == b':' {
                    Tok::Key
                } else if c.is_ascii_uppercase() {
                    Tok::Type
                } else {
                    Tok::Plain
                };
                o.push(i, e, tok);
                i = e;
            }
            b'{' | b'}' | b'(' | b')' | b'[' | b']' | b':' | b'=' | b'!' | b'|' | b'&' | b',' => {
                o.push(i, i + 1, Tok::Punct);
                i += 1;
            }
            _ => i += char_len(b, i),
        }
    }
    o.finish(b.len())
}

// ---------------------------------------------------------------------------------------------
// {{variables}}

/// One `{{name}}` occurrence: `start..end` covers the braces, `name_start..name_end` the trimmed name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VarSpan {
    /// Byte offset of the first `{`.
    pub start: usize,
    /// Byte offset just after the last `}`.
    pub end: usize,
    /// Byte offset where the trimmed name starts.
    pub name_start: usize,
    /// Byte offset just after the trimmed name.
    pub name_end: usize,
}

impl VarSpan {
    /// The trimmed variable name.
    pub fn name<'a>(&self, text: &'a str) -> &'a str {
        &text[self.name_start..self.name_end]
    }
}

/// If a `{{name}}` starts exactly at byte `i`, return its span.
pub fn var_at(text: &str, i: usize) -> Option<VarSpan> {
    let rest = text.get(i..)?;
    if !rest.starts_with("{{") {
        return None;
    }
    let limit = rest.len().min(260);
    let inner_area = rest.get(2..limit).unwrap_or(&rest[2..]);
    let close = inner_area.find("}}")?;
    let inner = &inner_area[..close];
    if inner.contains(['{', '}', '\n', '\r']) {
        return None;
    }
    let trimmed = inner.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lead = inner.len() - inner.trim_start().len();
    let name_start = i + 2 + lead;
    Some(VarSpan {
        start: i,
        end: i + 2 + close + 2,
        name_start,
        name_end: name_start + trimmed.len(),
    })
}

/// Every `{{name}}` in `text`, in order.
pub fn scan_vars(text: &str) -> Vec<VarSpan> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(p) = text[from..].find("{{") {
        let i = from + p;
        match var_at(text, i) {
            Some(v) => {
                from = v.end;
                out.push(v);
            }
            None => from = i + 1,
        }
    }
    out
}

/// Replace the parts of `spans` covered by `vars` (`(start, end, defined)`, sorted, disjoint) with chips.
pub fn overlay_vars(spans: Vec<Span>, vars: &[(usize, usize, bool)]) -> Vec<Span> {
    if vars.is_empty() {
        return spans;
    }
    let chip = |ok: bool| if ok { Tok::VarOk } else { Tok::VarBad };
    let mut out: Vec<Span> = Vec::with_capacity(spans.len() + vars.len() * 2);
    let mut vi = 0;
    for (s, e, t) in spans {
        let mut cur = s;
        while vi < vars.len() && vars[vi].0 < e {
            let (vs, ve, ok) = vars[vi];
            if ve <= cur {
                vi += 1;
                continue;
            }
            if vs > cur {
                out.push((cur, vs, t));
            }
            let a = vs.max(cur);
            let z = ve.min(e);
            out.push((a, z, chip(ok)));
            cur = z;
            if ve <= e {
                vi += 1;
            } else {
                break;
            }
        }
        if cur < e {
            out.push((cur, e, t));
        }
    }
    out
}

/// What is typed after a `{{` that is not yet closed, ending at `caret` (byte offset):
/// `(byte offset where the name starts, the partial name)`. Used for autocomplete.
pub fn var_query(text: &str, caret: usize) -> Option<(usize, &str)> {
    let before = text.get(..caret)?;
    let open = before.rfind("{{")?;
    let name = &before[open + 2..];
    if name.len() > 64 || name.contains(|c: char| c.is_whitespace() || c == '{' || c == '}') {
        return None;
    }
    Some((open + 2, name))
}

/// Names matching the typed prefix: prefix matches first, then substring matches (case-insensitive).
pub fn var_matches<'a>(names: &'a [String], prefix: &str, max: usize) -> Vec<&'a str> {
    let p = prefix.to_lowercase();
    let mut pre: Vec<&str> = Vec::new();
    let mut sub: Vec<&str> = Vec::new();
    for n in names {
        let l = n.to_lowercase();
        if l.starts_with(&p) {
            pre.push(n);
        } else if l.contains(&p) {
            sub.push(n);
        }
    }
    pre.extend(sub);
    pre.dedup();
    pre.truncate(max);
    pre
}

// ---------------------------------------------------------------------------------------------
// brackets

/// Bracket positions `(byte offset, char)` found in punctuation tokens only (not strings or comments).
pub fn brackets(text: &str, spans: &[Span]) -> Vec<(usize, u8)> {
    let mut out = Vec::new();
    for &(s, e, t) in spans {
        if t != Tok::Punct {
            continue;
        }
        for (k, c) in text.as_bytes()[s..e].iter().enumerate() {
            if matches!(c, b'(' | b')' | b'[' | b']' | b'{' | b'}') {
                out.push((s + k, *c));
            }
        }
    }
    out
}

/// Pair up brackets: offset -> offset of its partner. Unbalanced ones are left out.
pub fn bracket_pairs(brs: &[(usize, u8)]) -> HashMap<usize, usize> {
    let mut map = HashMap::new();
    let mut stack: Vec<(usize, u8)> = Vec::new();
    for &(i, c) in brs {
        match c {
            b'(' | b'[' | b'{' => stack.push((i, c)),
            _ => {
                let want = match c {
                    b')' => b'(',
                    b']' => b'[',
                    _ => b'{',
                };
                if let Some(&(oi, oc)) = stack.last() {
                    if oc == want {
                        stack.pop();
                        map.insert(oi, i);
                        map.insert(i, oi);
                    }
                }
            }
        }
    }
    map
}

/// The bracket the caret touches (the one before it first, then the one after) and its partner.
pub fn match_at_caret(pairs: &HashMap<usize, usize>, caret: usize) -> Option<(usize, usize)> {
    if caret > 0 {
        if let Some(&m) = pairs.get(&(caret - 1)) {
            return Some((caret - 1, m));
        }
    }
    pairs.get(&caret).map(|&m| (caret, m))
}

// ---------------------------------------------------------------------------------------------
// find

/// Byte offsets of every ASCII-case-insensitive occurrence of `q` (capped at `limit`).
pub fn find_all(text: &str, q: &str, limit: usize) -> Vec<usize> {
    let mut out = Vec::new();
    let (t, p) = (text.as_bytes(), q.as_bytes());
    if p.is_empty() || p.len() > t.len() {
        return out;
    }
    let first = p[0];
    let (f_lo, f_up) = (first.to_ascii_lowercase(), first.to_ascii_uppercase());
    let mut i = 0;
    while i + p.len() <= t.len() {
        let c = t[i];
        if (c == f_lo || c == f_up) && t[i..i + p.len()].eq_ignore_ascii_case(p) && text.is_char_boundary(i) {
            out.push(i);
            if out.len() >= limit {
                break;
            }
            i += p.len();
        } else {
            i += 1;
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// JSON beautify / minify

/// Re-indent JSON with two spaces. Tolerant of `{{variables}}` used as bare values and of comments.
/// Strings and unknown tokens are copied verbatim. Errors on unbalanced brackets or an open string.
pub fn beautify_json(s: &str) -> Result<String, String> {
    reformat_json(s, true)
}

/// Strip insignificant whitespace from JSON.
pub fn minify_json(s: &str) -> Result<String, String> {
    reformat_json(s, false)
}

fn reformat_json(s: &str, pretty: bool) -> Result<String, String> {
    let b = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len() + b.len() / 4);
    let mut stack: Vec<u8> = Vec::new();
    let nl = |out: &mut Vec<u8>, depth: usize| {
        if pretty {
            out.push(b'\n');
            out.extend(std::iter::repeat_n(b' ', depth * 2));
        }
    };
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        match c {
            b' ' | b'\t' | b'\r' | b'\n' => i += 1,
            b'"' => {
                let (e, closed) = scan_str(b, i, b'"', false);
                if !closed {
                    return Err(format!("Unterminated string at offset {i}"));
                }
                out.extend_from_slice(&b[i..e]);
                i = e;
            }
            b'{' if var_at(s, i).is_some() => {
                let Some(v) = var_at(s, i) else { break };
                out.extend_from_slice(&b[v.start..v.end]);
                i = v.end;
            }
            b'{' | b'[' => {
                let close = if c == b'{' { b'}' } else { b']' };
                let j = skip_ws(b, i + 1);
                if j < b.len() && b[j] == close {
                    out.push(c);
                    out.push(close);
                    i = j + 1;
                } else {
                    stack.push(c);
                    out.push(c);
                    nl(&mut out, stack.len());
                    i += 1;
                }
            }
            b'}' | b']' => {
                let want = if c == b'}' { b'{' } else { b'[' };
                if stack.pop() != Some(want) {
                    return Err(format!("Unexpected '{}' at offset {i}", c as char));
                }
                nl(&mut out, stack.len());
                out.push(c);
                i += 1;
            }
            b',' => {
                out.push(b',');
                nl(&mut out, stack.len());
                i += 1;
            }
            b':' => {
                out.push(b':');
                if pretty {
                    out.push(b' ');
                }
                i += 1;
            }
            b'/' if b.get(i + 1) == Some(&b'/') => {
                let e = eol(b, i);
                if pretty {
                    // keep a line comment on its own line, trailing text stays after it
                    if out.last().is_some_and(|&l| l != b'\n' && l != b' ') {
                        out.push(b' ');
                    }
                    out.extend_from_slice(&b[i..e]);
                    nl(&mut out, stack.len());
                } else {
                    // a line comment cannot be minified onto one line: drop it
                }
                i = e;
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                let e = s[i + 2..].find("*/").map(|p| i + 2 + p + 2).unwrap_or(b.len());
                if pretty {
                    out.extend_from_slice(&b[i..e]);
                }
                i = e;
            }
            _ => {
                // number, literal, or anything else: copy the run up to the next structural byte
                let mut e = i + 1;
                while e < b.len() && !matches!(b[e], b' ' | b'\t' | b'\r' | b'\n' | b',' | b':' | b'{' | b'}' | b'[' | b']' | b'"') {
                    e += 1;
                }
                out.extend_from_slice(&b[i..e]);
                i = e;
            }
        }
    }
    if let Some(open) = stack.last() {
        return Err(format!("Unclosed '{}'", *open as char));
    }
    // trim whitespace a trailing comment may have left
    while out.last().is_some_and(|&l| l == b' ' || l == b'\n') {
        out.pop();
    }
    String::from_utf8(out).map_err(|e| e.to_string())
}

/// Number of lines in `text` (an empty text has one).
pub fn line_count(text: &str) -> usize {
    text.as_bytes().iter().filter(|&&c| c == b'\n').count() + 1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(lang: Lang, s: &str) -> Vec<(&str, Tok)> {
        tokenize(lang, s)
            .into_iter()
            .filter(|t| t.2 != Tok::Plain)
            .map(|(a, b, t)| (&s[a..b], t))
            .collect()
    }

    fn covers(lang: Lang, s: &str) {
        let sp = tokenize(lang, s);
        let mut pos = 0;
        for (a, b, _) in &sp {
            assert_eq!(*a, pos, "gap in {s:?}");
            assert!(b > a);
            assert!(s.is_char_boundary(*a) && s.is_char_boundary(*b));
            pos = *b;
        }
        assert_eq!(pos, s.len());
    }

    #[test]
    fn json_basic() {
        let k = kinds(Lang::Json, r#"{"a": [1, -2.5e3, true, null], "b": "x"}"#);
        assert!(k.contains(&("\"a\"", Tok::Key)));
        assert!(k.contains(&("-2.5e3", Tok::Num)));
        assert!(k.contains(&("true", Tok::Kw)));
        assert!(k.contains(&("null", Tok::Kw)));
        assert!(k.contains(&("\"x\"", Tok::Str)));
        assert!(k.contains(&("\"b\"", Tok::Key)));
    }

    #[test]
    fn json_escapes_and_unterminated() {
        let k = kinds(Lang::Json, r#"{"q\"uote": "a\\", "k": "b"}"#);
        assert!(k.contains(&(r#""q\"uote""#, Tok::Key)));
        assert!(k.contains(&(r#""a\\""#, Tok::Str)));
        assert!(k.contains(&("\"k\"", Tok::Key)));
        // an unterminated string ends at the newline and is never a key
        let k = kinds(Lang::Json, "\"abc\n1");
        assert_eq!(k[0], ("\"abc", Tok::Str));
        assert_eq!(k[1], ("1", Tok::Num));
        covers(Lang::Json, "{\"é\": \"日本\"} // c\n/* x");
    }

    #[test]
    fn json_comments_and_literals_in_words() {
        let k = kinds(Lang::Json, "// hi\n{\"a\": truex} /* z */");
        assert_eq!(k[0], ("// hi", Tok::Comment));
        assert!(!k.iter().any(|t| t.0 == "truex"));
        assert!(k.contains(&("/* z */", Tok::Comment)));
    }

    #[test]
    fn js_tokens() {
        let src = "const x = foo(0x1F, 1_000, .5, 10n); // tail\n/* a\nb */ let s = 'it\\'s' + `t\n${x}`;";
        let k = kinds(Lang::Js, src);
        assert!(k.contains(&("const", Tok::Kw)));
        assert!(k.contains(&("foo", Tok::Func)));
        assert!(k.contains(&("0x1F", Tok::Num)));
        assert!(k.contains(&("1_000", Tok::Num)));
        assert!(k.contains(&((".5"), Tok::Num)));
        assert!(k.contains(&("10n", Tok::Num)));
        assert!(k.contains(&("// tail", Tok::Comment)));
        assert!(k.contains(&("/* a\nb */", Tok::Comment)));
        assert!(k.contains(&("'it\\'s'", Tok::Str)));
        assert!(k.contains(&("`t\n${x}`", Tok::Str)));
        covers(Lang::Js, src);
    }

    #[test]
    fn js_comment_markers_inside_strings() {
        let k = kinds(Lang::Js, r#"var u = "http://x"; // real"#);
        assert!(k.contains(&("\"http://x\"", Tok::Str)));
        assert!(k.contains(&("// real", Tok::Comment)));
        assert_eq!(k.iter().filter(|t| t.1 == Tok::Comment).count(), 1);
    }

    #[test]
    fn xml_tokens() {
        let src = "<?xml version=\"1.0\"?><a x='1' y=\"2\"><!-- c --><b/>t &amp; u<![CDATA[<z>]]></a>";
        let k = kinds(Lang::Xml, src);
        assert!(k.contains(&("<?xml", Tok::Tag)));
        assert!(k.contains(&("version", Tok::Attr)));
        assert!(k.contains(&("\"1.0\"", Tok::Str)));
        assert!(k.contains(&("<!-- c -->", Tok::Comment)));
        assert!(k.contains(&("&amp;", Tok::Kw)));
        assert!(k.contains(&("<![CDATA[<z>]]>", Tok::Str)));
        assert!(k.contains(&("</a>", Tok::Tag)));
        covers(Lang::Xml, src);
        covers(Lang::Html, "<p class=\"a\n b\">1 < 2 & 3</p><!-- open");
    }

    #[test]
    fn xml_lt_in_text_is_plain() {
        let k = kinds(Lang::Html, "a < b && c");
        assert!(k.is_empty());
    }

    #[test]
    fn graphql_tokens() {
        let src = "query Q($id: ID!, $n: Int = 5) @cached {\n  user(id: $id) { ...F name # c\n \"\"\"doc\n\"\"\" }\n}";
        let k = kinds(Lang::GraphQl, src);
        assert!(k.contains(&("query", Tok::Kw)));
        assert!(k.contains(&("Q", Tok::Type)));
        assert!(k.contains(&("$id", Tok::Attr)));
        assert!(k.contains(&("@cached", Tok::Func)));
        assert!(k.contains(&("id", Tok::Key)));
        assert!(k.contains(&("...", Tok::Punct)));
        assert!(k.contains(&("5", Tok::Num)));
        assert!(k.contains(&("# c", Tok::Comment)));
        assert!(k.contains(&("\"\"\"doc\n\"\"\"", Tok::Str)));
        covers(Lang::GraphQl, src);
    }

    #[test]
    fn graphql_string_escape() {
        let k = kinds(Lang::GraphQl, r#"{ a(s: "x\"y#z") }"#);
        assert!(k.contains(&(r#""x\"y#z""#, Tok::Str)));
        assert!(!k.iter().any(|t| t.1 == Tok::Comment));
    }

    #[test]
    fn var_scanner() {
        let s = "a {{x}} b {{ y.z }} {{}} {{ }} {{a{b}} {{{w}}} {{\nq}}";
        let names: Vec<&str> = scan_vars(s).iter().map(|v| v.name(s)).collect();
        assert_eq!(names, vec!["x", "y.z", "w"]);
        let v = scan_vars("{{ k }}")[0];
        assert_eq!((v.start, v.end, v.name_start, v.name_end), (0, 7, 3, 4));
        assert!(scan_vars("{{unclosed").is_empty());
        assert_eq!(scan_vars("{{$guid}}").len(), 1);
    }

    #[test]
    fn overlay_splits_tokens() {
        let s = r#"{"u": "http://{{host}}/x"}"#;
        let vars: Vec<_> = scan_vars(s).iter().map(|v| (v.start, v.end, true)).collect();
        let sp = overlay_vars(tokenize(Lang::Json, s), &vars);
        let k: Vec<_> = sp.iter().filter(|t| t.2 == Tok::VarOk).map(|t| &s[t.0..t.1]).collect();
        assert_eq!(k, vec!["{{host}}"]);
        // still contiguous
        let mut pos = 0;
        for (a, b, _) in &sp {
            assert_eq!(*a, pos);
            pos = *b;
        }
        assert_eq!(pos, s.len());
        // one var spanning several tokens
        let s2 = "{{a}}{{b}}";
        let v2: Vec<_> = scan_vars(s2).iter().map(|v| (v.start, v.end, false)).collect();
        let sp2 = overlay_vars(vec![(0, 3, Tok::Plain), (3, 10, Tok::Str)], &v2);
        assert_eq!(sp2, vec![(0, 3, Tok::VarBad), (3, 5, Tok::VarBad), (5, 10, Tok::VarBad)]);
    }

    #[test]
    fn autocomplete_query() {
        assert_eq!(var_query("url: {{ba", 9), Some((7, "ba")));
        assert_eq!(var_query("{{", 2), Some((2, "")));
        assert_eq!(var_query("{{a}} b", 7), None);
        assert_eq!(var_query("{{a b", 5), None);
        let names = vec!["baseUrl".to_string(), "token".to_string(), "api_base".to_string()];
        assert_eq!(var_matches(&names, "ba", 5), vec!["baseUrl", "api_base"]);
        assert_eq!(var_matches(&names, "", 2), vec!["baseUrl", "token"]);
    }

    #[test]
    fn bracket_matching() {
        let s = r#"{"a": ["]", {"b": 1}], "c": ")"}"#;
        let sp = tokenize(Lang::Json, s);
        let pairs = bracket_pairs(&brackets(s, &sp));
        let close = s.rfind('}').unwrap();
        assert_eq!(pairs.get(&0), Some(&close));
        let open_b = s.find("[").unwrap();
        let close_b = s.find("}]").unwrap() + 1; // the real closing bracket after the inner object
        assert_eq!(pairs.get(&open_b), Some(&close_b));
        // caret just after '{' or on it
        assert_eq!(match_at_caret(&pairs, 1), Some((0, close)));
        assert_eq!(match_at_caret(&pairs, 0), Some((0, close)));
        assert_eq!(match_at_caret(&pairs, 3), None);
        // unbalanced
        let u = bracket_pairs(&[(0, b'('), (1, b']')]);
        assert!(u.is_empty());
    }

    #[test]
    fn find_is_case_insensitive_and_nonoverlapping() {
        assert_eq!(find_all("Foo foo FOO", "foo", 10), vec![0, 4, 8]);
        assert_eq!(find_all("aaaa", "aa", 10), vec![0, 2]);
        assert_eq!(find_all("abc", "", 10), Vec::<usize>::new());
        assert_eq!(find_all("é e É", "é", 10), vec![0]);
        assert_eq!(find_all("xxxx", "x", 2).len(), 2);
    }

    #[test]
    fn beautify_basic() {
        let out = beautify_json(r#"{"a":[1,2,{"b":null}],"c":"x\"y","d":{},"e":[ ]}"#).unwrap();
        let want =
            "{\n  \"a\": [\n    1,\n    2,\n    {\n      \"b\": null\n    }\n  ],\n  \"c\": \"x\\\"y\",\n  \"d\": {},\n  \"e\": []\n}";
        assert_eq!(out, want);
        // idempotent
        assert_eq!(beautify_json(&out).unwrap(), out);
    }

    #[test]
    fn beautify_keeps_variables_numbers_and_unicode() {
        let out = beautify_json(r#"{"id":{{id}},"big":12345678901234567890,"n":"日本","x": 1.50e+2}"#).unwrap();
        assert!(out.contains("\"id\": {{id}},"));
        assert!(out.contains("12345678901234567890"));
        assert!(out.contains("\"日本\""));
        assert!(out.contains("1.50e+2"));
    }

    #[test]
    fn beautify_errors_and_minify() {
        assert!(beautify_json("{\"a\": 1").is_err());
        assert!(beautify_json("[1}").is_err());
        assert!(beautify_json("\"abc").is_err());
        assert_eq!(beautify_json("  ").unwrap(), "");
        assert_eq!(
            minify_json("{\n \"a\": [1, 2],\n \"b\": \"x y\"\n}").unwrap(),
            r#"{"a":[1,2],"b":"x y"}"#
        );
        // braces inside strings are not structure
        assert_eq!(beautify_json(r#"["}{"]"#).unwrap(), "[\n  \"}{\"\n]");
    }

    #[test]
    fn beautify_comments() {
        let out = beautify_json("{\"a\":1, // note\n\"b\":2}").unwrap();
        assert_eq!(out, "{\n  \"a\": 1,\n  // note\n  \"b\": 2\n}");
    }

    #[test]
    fn counts_lines() {
        assert_eq!(line_count(""), 1);
        assert_eq!(line_count("a\nb\n"), 3);
    }
}
